//! `run_command`: shell and Python on the user's machine.
//!
//! * `shell`: a bash script;
//! * `python`: Python 3 code (exact calculations, data processing).
//!
//! Files are not handled here: file work belongs to a skill.
//!
//! Confirmation is NOT a parameter of the tool: the model must not be able to switch it off. The
//! client decides by itself (see `guard`): provably safe code runs right away, everything else
//! (and everything dangerous, always) waits for the user's "yes".

use crate::{prelude::*, utils};

use anylm::Schema;
use osy_share::{CommandResult, Dialog, ScriptLang};

/// Name of the tool as the model sees it.
pub const NAME: &str = "run_command";
/// Description of the tool as the model sees it.
pub const DESCRIPTION: &str = "Runs code on the USER's machine: `shell` or `python` (exact calculations). Use it only if no skill fits the task or the user asked for the shell.";

/// How long the user may take to confirm the script or to type the sudo password.
const USER_WAIT: Duration = Duration::from_secs(300);
/// How many characters of one output stream the model gets (the head and the tail are kept).
const MODEL_STREAM_CHARS: usize = 6000;

/// What the `code` of the command is.
#[derive(Debug, Clone, Copy, Deserialize, Schema, Eq, PartialEq)]
#[schema(rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum CommandKind {
    /// Shell script (bash).
    #[serde(alias = "sh", alias = "bash", alias = "zsh")]
    Shell,
    /// Python 3 code.
    #[serde(alias = "py", alias = "python3")]
    Python,
}

impl CommandKind {
    /// The name of the kind (for logs and the memory trace).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Python => "python",
        }
    }
}

#[derive(Deserialize, Schema)]
pub struct CommandAction {
    /// What `code` is.
    pub kind: CommandKind,
    /// The shell script or the Python code.
    pub code: String,
}

/// `run_command`: runs the command on the client and formats the result for the model.
///
/// Never fails: errors and declines become descriptive text so the model can react.
pub async fn handle_command(tx: &Sender<Bytes>, action: CommandAction) -> String {
    let CommandAction { kind, code } = action;

    if code.trim().is_empty() {
        return "Tool error: `code` must not be empty.".to_owned();
    }

    let lang = match kind {
        CommandKind::Shell => ScriptLang::Shell,
        CommandKind::Python => ScriptLang::Python,
    };
    let what = match kind {
        CommandKind::Shell => "script",
        CommandKind::Python => "python",
    };
    event!(Thinking("Running {what}: {}", utils::preview(&code, 80))).ok();

    // the client waits for the user AND runs the code: both limits are added up
    let wait = USER_WAIT + Duration::from_secs(Config::get().execution.script_timeout_secs);

    // `needs_confirm = true`: the client classifies the code and asks when it is not provably
    // safe (the model has no way to turn this off)
    match event!(Dialog::script(lang, code), wait) {
        Ok(Some(output)) => format_result(&output),
        Ok(None) => {
            "The user did not respond or the code timed out. Do not assume an outcome.".into()
        }
        Err(e) => format!("Execution failed: {e}. Do not assume the command succeeded."),
    }
}

/// Did the command run and exit with code 0 (judged by the text of its result)?
pub fn succeeded(result: &str) -> bool {
    result.starts_with("exit_code: 0")
}

/// Formats the result of a command for the model.
pub fn format_result(output: &CommandResult) -> String {
    // never started, declined, timed out...: the reason is in `stderr`
    if !output.success && output.exit_code < 0 && output.stdout.trim().is_empty() {
        return format!("The command did not complete: {}", output.stderr.trim());
    }

    let mut parts = vec![format!("exit_code: {}", output.exit_code)];

    if !output.stdout.trim().is_empty() {
        parts.push(format!(
            "stdout:\n{}",
            clip(output.stdout.trim_end(), MODEL_STREAM_CHARS)
        ));
    }
    if !output.stderr.trim().is_empty() {
        parts.push(format!(
            "stderr:\n{}",
            clip(output.stderr.trim_end(), MODEL_STREAM_CHARS)
        ));
    }
    if output.success && output.stdout.trim().is_empty() && output.stderr.trim().is_empty() {
        parts.push("(no output)".into());
    }

    parts.join("\n")
}

/// Keeps the first quarter and the last three quarters of an overlong text (the result of a
/// command is usually at the end) and marks the cut.
pub fn clip(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_owned();
    }

    let head_len = max_chars / 4;
    let tail_len = max_chars - head_len;
    let head: String = text.chars().take(head_len).collect();
    let tail: String = text.chars().skip(total - tail_len).collect();
    format!(
        "{head}\n[... {} characters omitted ...]\n{tail}",
        total - max_chars
    )
}
