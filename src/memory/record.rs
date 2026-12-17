//! The memory step itself: one model call after the turn, then the facts and notes it returns are
//! stored (see the module docs of `memory`).

use super::trace::{Action, ActionKind, Trace};
use crate::{
    config::MemoryOptions,
    prelude::*,
    user::{SessionNotes, UserState, session::SharedSession},
    utils,
};

use anylm::{
    IntoSchema, Schema,
    api::{Message, Messages},
    completions::{Chunk, Completions},
};

/// Longest fact the memory step may store (characters).
const FACT_MAX_CHARS: usize = 300;
/// How much of the user's request and of the answer the memory step gets to see (characters).
const TURN_CHARS: usize = 600;

#[derive(Debug, Default, Deserialize, Schema)]
pub struct MemoryRecord {
    /// Lasting facts about the user (empty: nothing to remember).
    #[serde(default)]
    pub facts: Vec<String>,
    /// Short lines about this session (empty: nothing to note).
    #[serde(default)]
    pub notes: Vec<String>,
    /// IDs of session notes that are outdated.
    #[serde(default)]
    pub drop_notes: Vec<u64>,
}

/// What was stored.
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub struct Recorded {
    pub facts: usize,
    pub notes: usize,
    pub dropped: usize,
}

/// Is the memory step due after this turn? Only if work was done: a skill was used (or a command,
/// with `memory.after_commands`).
pub fn is_due(trace: &Trace, options: &MemoryOptions) -> bool {
    options.enabled
        && (trace.has(ActionKind::Skill)
            || (options.after_commands && trace.has(ActionKind::Command)))
}

/// Starts the memory step in the background (errors are only logged: the answer is already given).
pub fn spawn_record(session: SharedSession, request: String, answer: String, trace: Trace) {
    let options = Config::get().memory.clone();
    if !is_due(&trace, &options) {
        return;
    }

    tokio::spawn(async move {
        match record(&session, &request, &answer, &trace).await {
            Ok(done) => info!(
                "[Memory] {} fact(s), {} note(s) written, {} note(s) dropped.",
                done.facts, done.notes, done.dropped
            ),
            Err(e) => warn!("[Memory] The memory step failed: {e}"),
        }
    });
}

/// Runs the memory step for a finished turn and stores the result.
///
/// The session lock is NOT held during the model call. If the session was cleared or compacted
/// meanwhile, the notes are not written (they would describe turns that are gone).
pub async fn record(
    session: &SharedSession,
    request: &str,
    answer: &str,
    trace: &Trace,
) -> Result<Recorded> {
    let cfg = Config::get();

    let (epoch, user_id, notes) = {
        let guard = session.lock().await;
        (guard.epoch(), guard.user_id, guard.load_notes().await?)
    };

    let text = build_request(request, answer, &trace.actions(), &notes, &cfg.memory);
    let record = limit(ask(&text).await?, &cfg.memory);

    let mut done = Recorded::default();

    // lasting facts: never replace or delete anything, near-duplicates are skipped
    if !record.facts.is_empty() {
        let user = UserState::get_or_init(user_id).await?;
        for fact in record.facts {
            match user.save_fact(fact, Vec::new(), None, true).await {
                Ok(crate::user::SaveFact::Saved(_)) => done.facts += 1,
                Ok(_) => {}
                Err(e) => warn!("[Memory] Failed to save a fact: {e}"),
            }
        }
    }

    if !record.notes.is_empty() || !record.drop_notes.is_empty() {
        let guard = session.lock().await;
        if guard.epoch() == epoch {
            let outcome = guard.apply_notes(record.notes, &record.drop_notes).await?;
            done.notes = outcome.added;
            done.dropped = outcome.dropped;
        }
    }

    Ok(done)
}

/// Builds the text for the memory model: the turn in short.
pub fn build_request(
    request: &str,
    answer: &str,
    actions: &[Action],
    notes: &SessionNotes,
    options: &MemoryOptions,
) -> String {
    let mut out = format!(
        "USER REQUEST:\n{}\n\nACTIONS:\n",
        utils::preview(request, TURN_CHARS)
    );

    for (i, action) in actions.iter().enumerate() {
        let what = match action.kind {
            ActionKind::Skill => "skill",
            ActionKind::Command => "command",
        };
        let status = if action.failed { "FAILED" } else { "ok" };
        out.push_str(&format!(
            "{}. {what} `{}` ({status})\n   task: {}\n   result: {}\n",
            i + 1,
            action.name,
            utils::preview(&action.input, options.action_chars),
            utils::preview(&action.output, options.action_chars),
        ));
    }

    out.push_str(&format!(
        "\nASSISTANT ANSWER:\n{}\n",
        utils::preview(answer, TURN_CHARS)
    ));

    let numbered = notes.numbered();
    out.push_str("\nSESSION NOTES:\n");
    out.push_str(if numbered.is_empty() {
        "(none)"
    } else {
        &numbered
    });

    out
}

/// Cuts the answer of the model to the configured limits (it is never trusted to count).
pub fn limit(mut record: MemoryRecord, options: &MemoryOptions) -> MemoryRecord {
    let clean = |items: Vec<String>, max: usize, chars: usize| -> Vec<String> {
        items
            .into_iter()
            .map(|t| t.trim().chars().take(chars).collect::<String>())
            .filter(|t| !t.is_empty())
            .take(max)
            .collect()
    };

    record.facts = clean(record.facts, options.max_facts, FACT_MAX_CHARS);
    record.notes = clean(
        record.notes,
        options.max_notes,
        crate::user::note::NOTE_MAX_CHARS,
    );
    record
}

/// One model call: the decision of what to keep.
async fn ask(text: &str) -> Result<MemoryRecord> {
    let cfg = Config::get();

    let mut messages = Messages::new()
        .message(Message::system(vec![
            cfg.llm.memory_prompt().to_owned().into(),
        ]))
        .message(Message::user(vec![text.to_owned().into()]));

    let mut stream = Completions::try_from(cfg.llm.memory_options())?
        .schema(MemoryRecord::schema())
        .send(&mut messages)
        .await?;

    let mut answer = String::new();
    while let Some(chunk) = stream.next().await {
        if let Chunk::Text(part) = chunk? {
            answer.push_str(&part);
        }
    }

    serde_json::from_str(&answer)
        .map_err(|_| Error::Custom("The model did not return a valid memory answer.".into()).into())
}
