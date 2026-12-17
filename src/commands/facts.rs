//! `osy facts eval`: measures the quality of fact retrieval on your own data.
//!
//! Input is a JSONL file, one case per line:
//!
//! ```json
//! {"query": "what is my video card", "expect": ["RTX 4070"]}
//! {"query": "weather tomorrow", "expect": []}
//! ```
//!
//! `expect` holds substrings (case-insensitive) of facts that must be found; an empty list marks a
//! "nothing relevant" query where any injected fact is noise. Queries go through the real search
//! with the thresholds from `config.toml`, exactly as the auto-RAG does.

use crate::{prelude::*, user::UserFact};

use osy_share::{FactProbe, SearchQuery};

#[derive(Debug, Deserialize)]
struct Case {
    query: String,
    #[serde(default)]
    expect: Vec<String>,
}

/// Score of one query.
#[derive(Debug, Default, PartialEq)]
pub struct CaseScore {
    /// Share of expected substrings that were found (`None` for "nothing relevant" cases).
    pub recall: Option<f64>,
    /// Reciprocal rank of the first relevant fact (0 if none; `None` for "nothing relevant" cases).
    pub reciprocal_rank: Option<f64>,
    /// Number of injected facts.
    pub injected: usize,
    /// Something was injected that nobody expected.
    pub noisy: bool,
}

/// Aggregated metrics.
#[derive(Debug, Default, PartialEq)]
pub struct Metrics {
    pub cases: usize,
    pub recall: f64,
    pub mrr: f64,
    pub avg_injected: f64,
    pub noise_rate: f64,
}

fn matches(fact: &str, expected: &str) -> bool {
    fact.to_lowercase()
        .contains(&expected.trim().to_lowercase())
}

/// Scores the facts that the search returned (in rank order) against the expectations.
pub fn score_case(expect: &[String], facts: &[String]) -> CaseScore {
    let injected = facts.len();

    if expect.is_empty() {
        return CaseScore {
            injected,
            noisy: injected > 0,
            ..Default::default()
        };
    }

    let found = expect
        .iter()
        .filter(|e| facts.iter().any(|f| matches(f, e)))
        .count();

    let first_hit = facts
        .iter()
        .position(|f| expect.iter().any(|e| matches(f, e)));
    let noisy = facts.iter().any(|f| !expect.iter().any(|e| matches(f, e)));

    CaseScore {
        recall: Some(found as f64 / expect.len() as f64),
        reciprocal_rank: Some(first_hit.map(|i| 1.0 / (i as f64 + 1.0)).unwrap_or(0.0)),
        injected,
        noisy,
    }
}

pub fn aggregate(scores: &[CaseScore]) -> Metrics {
    let n = scores.len().max(1) as f64;
    let mean = |values: Vec<f64>| {
        if values.is_empty() {
            0.0
        } else {
            values.iter().sum::<f64>() / values.len() as f64
        }
    };

    Metrics {
        cases: scores.len(),
        recall: mean(scores.iter().filter_map(|s| s.recall).collect()),
        mrr: mean(scores.iter().filter_map(|s| s.reciprocal_rank).collect()),
        avg_injected: scores.iter().map(|s| s.injected as f64).sum::<f64>() / n,
        noise_rate: scores.iter().filter(|s| s.noisy).count() as f64 / n,
    }
}

/// API: Runs the evaluation and prints the report.
pub async fn handle_facts_eval(file: String, uid: u64, debug: bool) -> Result<()> {
    let text = tokio::fs::read_to_string(&file)
        .await
        .map_err(|e| Error::Custom(format!("Cannot read `{file}`: {e}")))?;

    let mut cases = vec![];
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let case: Case = json::from_str(line)
            .map_err(|e| Error::Custom(format!("{file}:{}: invalid case: {e}", n + 1)))?;
        cases.push(case);
    }
    if cases.is_empty() {
        return Err(Error::Custom(format!("`{file}` has no cases.")).into());
    }

    let port = Config::get().server.port;
    let base_url = format!("http://127.0.0.1:{port}/users/{uid}/facts");
    let client = Client::tcp();

    let mut scores = Vec::with_capacity(cases.len());
    for case in &cases {
        let body = SearchQuery {
            query: case.query.clone(),
            limit: None,
        };

        let found: Vec<UserFact> = client
            .post(&format!("{base_url}/search"))
            .json(&body)
            .send()
            .await
            .map_err(|e| Error::Custom(format!("Search request failed: {e}")))?
            .json::<Vec<UserFact>>()
            .await
            .map_err(|e| Error::Custom(format!("Unexpected search response: {e}")))?;

        let texts: Vec<String> = found.into_iter().map(|f| f.text).collect();
        let score = score_case(&case.expect, &texts);

        let verdict = match (&score.recall, score.noisy) {
            (Some(r), _) if *r >= 1.0 && !score.noisy => "ok",
            (Some(r), _) if *r >= 1.0 => "ok+noise",
            (Some(_), _) => "MISS",
            (None, false) => "ok",
            (None, true) => "NOISE",
        };
        println!(
            "[{verdict:>8}] {} (injected {})",
            case.query, score.injected
        );

        if debug {
            // raw scores without thresholds: shows where to put `fact_similarity`
            let probe_body = SearchQuery {
                query: case.query.clone(),
                limit: Some(5),
            };
            if let Ok(res) = client
                .post(&format!("{base_url}/probe"))
                .json(&probe_body)
                .send()
                .await
            {
                if let Ok(hits) = res.json::<Vec<FactProbe>>().await {
                    for h in hits {
                        println!(
                            "           score {:.2} | sim {} | lex {:.2} | {}",
                            h.score,
                            h.similarity
                                .map(|s| format!("{s:.2}"))
                                .unwrap_or_else(|| "-".into()),
                            h.lexical,
                            h.text
                        );
                    }
                }
            }
        }

        scores.push(score);
    }

    let m = aggregate(&scores);
    println!();
    println!("Cases:                 {}", m.cases);
    println!("Recall (positive):     {:.2}", m.recall);
    println!("MRR (positive):        {:.2}", m.mrr);
    println!("Avg injected facts:    {:.2}", m.avg_injected);
    println!("Queries with noise:    {:.0}%", m.noise_rate * 100.0);

    Ok(())
}
