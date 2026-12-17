//! `use_skill`: hands a task to a specialised skill and records the result in the context of the
//! orchestrator. The skill itself (its prompt, its tools, its LLM loop) is run by
//! `handlers::run_skill`.

use crate::{
    handlers,
    prelude::*,
    user::{UserState, session::SharedSession},
    utils::{self, Usage},
};

use anylm::{Content, Message, Messages, Schema};
use osy_share::Event;

/// Arguments of the `use_skill` tool.
#[derive(Deserialize, Schema)]
pub struct UseSkill {
    #[schema(skip)]
    #[serde(default)]
    pub tool_call_id: String,

    /// A declared skill.
    pub skill: String,
    /// The task with all parameters and input the skill needs.
    pub query: String,
    /// "direct" (default): the skill's answer goes to the user as is (saves a model call); "llm": it comes back to you to combine or explain.
    #[serde(default)]
    pub finalize: Option<String>,
}

/// Result of one skill task.
pub struct SkillOutcome {
    /// The skill that was used.
    pub skill: String,
    /// The task that was given to it.
    pub query: String,
    /// The skill's answer (or the error text if it failed).
    pub text: String,
    /// The skill failed: the orchestrator must see the error, a direct answer is not possible.
    pub failed: bool,
    /// The orchestrator allowed to show the answer as is.
    pub direct: bool,
}

impl UseSkill {
    /// Name of the tool as the model sees it.
    pub const NAME: &'static str = "use_skill";
    const DESCRIPTION: &'static str =
        "Delegates a task to a declared skill. Prefer it to `run_command` whenever a skill fits.";

    /// Schema of the tool.
    pub fn tool() -> anylm::Tool {
        anylm::Tool::typed::<Self>(Self::NAME, Self::DESCRIPTION)
    }

    /// True if the skill's answer may be shown to the user without another model round.
    pub fn is_direct(&self) -> bool {
        !self
            .finalize
            .as_deref()
            .is_some_and(|f| f.trim().eq_ignore_ascii_case("llm"))
    }
}

/// Handles one `use_skill` call (the skill is isolated: it sees only the task text).
///
/// A failed skill does not abort the user's query: the error is written into the tool result,
/// so the orchestrator can retry with other parameters or honestly report the failure.
/// Successfully finished sibling tasks are never re-run because of it.
#[log(skill = %task.skill)]
pub async fn handle_skill(
    tx: Sender<Bytes>,
    session: SharedSession,
    messages: Arc<Mutex<Messages>>,
    current_path: Option<PathBuf>,
    task: UseSkill,
    usage: Usage,
) -> Result<SkillOutcome> {
    let skill_name = task.skill.clone();
    let direct = task.is_direct();
    let user_id = session.lock().await.user_id;

    let (skill_response, failed) = match handlers::run_skill(
        tx.clone(),
        session,
        &task.skill,
        Message::user(vec![task.query.clone().into()]),
        current_path,
        false,
        usage,
    )
    .await
    {
        // a tool could have echoed a secret: the model must never see it
        Ok(text) => (mask_user_secrets(user_id, &text), false),
        // the client has gone: nothing to heal
        Err(e) if tx.is_closed() => return Err(e),
        Err(e) => {
            warn!("Skill `{skill_name}` failed: {e}");
            tx.send(Event::Thinking(format!("Skill `{skill_name}` failed: {e}")).into())
                .await
                .ok();
            let hint = if utils::is_retryable(&e.to_string()) {
                "You may retry once with corrected parameters. If it fails again, tell the user what went wrong."
            } else {
                "This error will not go away by retrying. Tell the user what went wrong."
            };
            (format!("Skill `{skill_name}` failed: {e}\n{hint}"), true)
        }
    };

    // recording result of skill execution in the parent message context
    let for_model = if failed {
        skill_response.clone()
    } else {
        format!("Skill `{skill_name}` response:\n{skill_response}")
    };
    messages
        .lock()
        .await
        .push_content(Some(&task.tool_call_id), Content::text(for_model));

    Ok(SkillOutcome {
        skill: skill_name,
        query: task.query,
        text: skill_response,
        failed,
        direct,
    })
}

/// Replaces the real values of the user's secrets in `text` with their placeholders.
fn mask_user_secrets(user_id: u64, text: &str) -> String {
    match UserState::get(user_id) {
        Some(user) => user.mask_secrets(text),
        None => text.to_owned(),
    }
}
