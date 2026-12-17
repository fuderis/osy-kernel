//! The tools of the orchestrator (`tools_list`). They are available ONLY to the orchestrator: a
//! skill's model works with nothing but the tools of its own agent.
//!
//! * `use_skill`: hands a task to a specialised skill (an agent with its own prompt and tools);
//! * `run_command`: shell or Python on the user's machine (the fallback when no skill fits, or when
//!   the user asked for the shell directly);
//! * `ask_user`: a dialog with the user (confirm, input, select, secret);
//! * `read_history`: the original messages of one turn of the dialog map;
//! * `web_search`: a stub that finds nothing until a search backend is connected.
//!
//! Everything else (files, media, servers...) is a skill. A skill is not a tool of this module: it is
//! an agent reached over IPC and run by the skill loop (`handlers::skills`).

pub mod command;
pub mod dialog;
pub mod history;
pub mod search;
pub mod skill;

pub use command::{CommandAction, CommandKind, handle_command};
pub use dialog::{AskUserAction, handle_ask_user};
pub use history::{ReadHistoryAction, handle_read_history};
pub use search::{WebSearchAction, handle_web_search};
pub use skill::{SkillOutcome, UseSkill, handle_skill};

use crate::{memory::Trace, prelude::*, user::UserState};

use anylm::Tool;
use osy_share::SessionId;

/// How long the user has to answer a dialog (a question, a retry offer, an agent's dialog).
pub const DIALOG_TIMEOUT: Duration = Duration::from_secs(300);

/// The schemas of every tool of the orchestrator (see `Manager::get_tools`).
pub fn tools_list() -> Vec<Tool> {
    vec![
        UseSkill::tool(),
        Tool::typed::<CommandAction>(command::NAME, command::DESCRIPTION),
        Tool::typed::<AskUserAction>(dialog::NAME, dialog::DESCRIPTION),
        Tool::typed::<ReadHistoryAction>(history::NAME, history::DESCRIPTION),
        Tool::typed::<WebSearchAction>(search::NAME, search::DESCRIPTION),
    ]
}

/// Is it a tool that [`run_tool`] runs (`use_skill` is run by the skill loop instead)?
pub fn is_direct_tool(name: &str) -> bool {
    matches!(
        name,
        command::NAME | dialog::NAME | history::NAME | search::NAME
    )
}

/// Must the tool wait for the answer to an `ask_user` of the same step? Only commands: something
/// planned together with a confirmation must not run before the answer is known.
pub fn is_gated(name: &str) -> bool {
    name == command::NAME
}

/// Runs a direct tool by its name with the raw JSON arguments of the model.
///
/// Statuses and dialogs go to the client through `tx`; the returned text is the result for the model
/// (a secret that a tool echoed is masked). Commands are recorded in `trace` for the memory step.
/// Never fails: bad arguments and unknown names become text that lets the model fix the call.
pub async fn run_tool(
    tx: &Sender<Bytes>,
    sid: SessionId,
    name: &str,
    args: &str,
    trace: &Trace,
) -> String {
    let args = if args.trim().is_empty() { "{}" } else { args };
    let user = UserState::get(sid.user_id);

    let text = match name {
        command::NAME => match parse_args::<CommandAction>(name, args) {
            Ok(action) => {
                let (kind, code) = (action.kind.as_str(), action.code.clone());
                let text = handle_command(tx, action).await;
                trace.command(kind, &code, &text, !command::succeeded(&text));
                text
            }
            Err(text) => text,
        },
        dialog::NAME => match parse_args::<AskUserAction>(name, args) {
            Ok(action) => handle_ask_user(tx, user.clone(), action).await,
            Err(text) => text,
        },
        history::NAME => match parse_args::<ReadHistoryAction>(name, args) {
            Ok(action) => handle_read_history(tx, sid, action).await,
            Err(text) => text,
        },
        search::NAME => match parse_args::<WebSearchAction>(name, args) {
            Ok(action) => handle_web_search(tx, action).await,
            Err(text) => text,
        },
        _ => format!(
            "Unknown tool `{name}`. Available tools: {}.",
            tools_list()
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };

    // a tool could have echoed a secret: the model must never see it
    match user {
        Some(user) => user.mask_secrets(&text),
        None => text,
    }
}

/// Parses the arguments of a tool call; an error is the text for the model.
fn parse_args<T: serde::de::DeserializeOwned>(name: &str, args: &str) -> StdResult<T, String> {
    let value = serde_json::from_str::<JsonValue>(args).map_err(|e| {
        format!(
            "Tool error: the arguments are not valid JSON ({e}). Call the tool again with valid JSON arguments."
        )
    })?;

    serde_json::from_value(value).map_err(|e| {
        format!("Tool error: {e}. Check the arguments of `{name}` and call it again.")
    })
}
