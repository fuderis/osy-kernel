//! Pruning of the working context: what the model has already used must stop costing tokens.
//!
//! # The problem
//!
//! A turn is a chain of rounds: the model calls tools, gets results, calls more tools... Every
//! round re-sends the **whole** chain, so a result that was read once is paid for again in every
//! later round: with `n` rounds the prompts add up to O(n²). A file that was read in round 1 (a few
//! thousand tokens) rides along through rounds 2, 3, 4... although the model has long used it.
//!
//! # The algorithm (observation masking)
//!
//! A *round* is an assistant message with tool calls and the tool messages that answer them.
//! Rounds are counted from the end:
//!
//! 1. the last `keep_rounds` rounds stay **verbatim**: the model has to see fresh results;
//! 2. in older rounds a tool result longer than `masked_result_chars` is replaced with a stub
//!    (size and first line), a long string argument of a call is cut, long free text is clipped.
//!    Short results stay: they are cheap and often are the decision itself ("Fact saved");
//! 3. the internal control messages of finished rounds ("the tools have finished, write the final
//!    answer") are dropped: the next one is added anyway, they only pile up.
//!
//! The structure is never touched: every tool call keeps its tool message (providers require
//! the pairs), arguments stay valid JSON, the order is the same. The stub says what was dropped
//! and that the call can be repeated, so nothing is lost silently, and the calls themselves stay
//! visible as a compact record of what has been done (the model does not repeat them).
//!
//! The function works on a **copy** of the messages (the orchestrator) or in place (a skill's own
//! loop) and is idempotent: compacting a compacted context changes nothing.

use anylm::api::{Content, Message, Role, Visibility};

/// What to keep and what to cut (`[context]` in the config).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Policy {
    /// Rounds that stay verbatim (the newest ones).
    pub keep_rounds: usize,
    /// A result of an old round longer than this is replaced with a stub.
    pub masked_result_chars: usize,
    /// A string argument of an old call longer than this is cut.
    pub masked_arg_chars: usize,
    /// Free text of an old assistant message is clipped to this length.
    pub masked_text_chars: usize,
}

impl From<&crate::config::ContextOptions> for Policy {
    fn from(c: &crate::config::ContextOptions) -> Self {
        Self {
            keep_rounds: c.keep_rounds,
            masked_result_chars: c.masked_result_chars,
            masked_arg_chars: c.masked_arg_chars,
            masked_text_chars: 400,
        }
    }
}

/// What a pass has done.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Stats {
    pub rounds_masked: usize,
    pub messages_dropped: usize,
    pub tokens_saved: usize,
}

/// One round: the assistant message and the indices of its tool messages.
struct Round {
    assistant: usize,
    results: Vec<usize>,
}

fn find_rounds(messages: &[Message]) -> Vec<Round> {
    let mut rounds = vec![];
    for (i, m) in messages.iter().enumerate() {
        if m.role != Role::Assistant || m.tool_calls.is_empty() {
            continue;
        }
        let ids: Vec<&str> = m.tool_calls.iter().map(|c| c.id.as_str()).collect();
        // the results follow the call (other messages may sit between them, e.g. a retry hint)
        let results = messages[i + 1..]
            .iter()
            .enumerate()
            .take_while(|(_, r)| r.role != Role::Assistant)
            .filter(|(_, r)| r.role == Role::Tool && ids.contains(&r.tool_call_id.as_str()))
            .map(|(k, _)| i + 1 + k)
            .collect();
        rounds.push(Round {
            assistant: i,
            results,
        });
    }
    rounds
}

/// Compacts the messages (see the module docs). The token counters of changed messages are updated.
pub fn compact(messages: &mut Vec<Message>, policy: &Policy) -> Stats {
    let rounds = find_rounds(messages);
    let mut stats = Stats::default();
    if rounds.len() <= policy.keep_rounds {
        return stats;
    }
    let old = rounds.len() - policy.keep_rounds;

    for round in &rounds[..old] {
        let before: usize = std::iter::once(round.assistant)
            .chain(round.results.iter().copied())
            .map(|i| messages[i].tokens_count)
            .sum();

        let m = &mut messages[round.assistant];
        for call in &mut m.tool_calls {
            call.func.json_str = clip_args(&call.func.json_str, policy.masked_arg_chars);
        }
        for part in &mut m.content {
            if let Content::Text { text } = part {
                *text = clip_text(text, policy.masked_text_chars);
            }
        }
        m.count_tokens();

        for &i in &round.results {
            let m = &mut messages[i];
            let text = result_text(m);
            if text.chars().count() > policy.masked_result_chars && !text.starts_with(STUB_START) {
                m.content = vec![Content::text(stub(&text))];
            }
            m.count_tokens();
        }

        let after: usize = std::iter::once(round.assistant)
            .chain(round.results.iter().copied())
            .map(|i| messages[i].tokens_count)
            .sum();
        if after < before {
            stats.rounds_masked += 1;
            stats.tokens_saved += before - after;
        }
    }

    // control messages of finished rounds: everything before the newest round's call
    let newest = rounds[rounds.len() - 1].assistant;
    let mut index = 0;
    messages.retain(|m| {
        let drop = index < newest && m.role == Role::User && m.visibility == Visibility::Internal;
        index += 1;
        if drop {
            stats.messages_dropped += 1;
            stats.tokens_saved += m.tokens_count;
        }
        !drop
    });

    stats
}

pub fn result_text(m: &Message) -> String {
    m.content
        .iter()
        .filter_map(|c| match c {
            Content::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Start of a stub: a stub is never masked again (it may be longer than the limit).
const STUB_START: &str = "[output omitted: ";
/// End of a clipped text: a clipped text is never clipped again.
const CLIP_END: &str = " chars omitted]";

/// The stub of a dropped result: the size and the first line tell what it was.
pub fn stub(text: &str) -> String {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    format!(
        "[output omitted: {} chars, {} lines; first line: \"{}\"; it was used in the next step, \
         call the tool again if you need it]",
        text.chars().count(),
        text.lines().count(),
        clip_chars(first.trim(), 100)
    )
}

fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let head: String = text.chars().take(max).collect();
        format!("{head}...")
    }
}

pub fn clip_text(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max || text.ends_with(CLIP_END) {
        return text.to_owned();
    }
    let head: String = text.chars().take(max).collect();
    format!("{head} [... {}{CLIP_END}", total - max)
}

/// Cuts long strings inside the JSON arguments of a call; the result is valid JSON again.
/// Arguments that are not JSON stay as they are.
pub fn clip_args(json_str: &str, max: usize) -> String {
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return json_str.to_owned();
    };
    if !clip_value(&mut value, max) {
        return json_str.to_owned();
    }
    serde_json::to_string(&value).unwrap_or_else(|_| json_str.to_owned())
}

fn clip_value(value: &mut serde_json::Value, max: usize) -> bool {
    use serde_json::Value;
    match value {
        Value::String(s) if s.chars().count() > max => {
            *s = clip_text(s, max);
            true
        }
        Value::Array(items) => items.iter_mut().fold(false, |c, v| clip_value(v, max) | c),
        Value::Object(map) => map.values_mut().fold(false, |c, v| clip_value(v, max) | c),
        _ => false,
    }
}
