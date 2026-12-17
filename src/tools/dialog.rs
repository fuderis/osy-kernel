//! `ask_user`: lets the orchestrator talk to the user directly through an interactive dialog
//! (confirmation before risky actions, missing data, a choice from a list, secrets).
//!
//! Only the orchestrator has this tool: a skill's model works with the tools of its own agent.

use super::DIALOG_TIMEOUT;
use crate::{prelude::*, user::UserState};

use anylm::Schema;
use osy_share::{Dialog, InputOptions};
use rigging::widgets::Confirm;

/// Name of the tool as the model sees it.
pub const NAME: &str = "ask_user";
/// Description of the tool as the model sees it.
pub const DESCRIPTION: &str = "Asks the user and waits for the answer (confirm, input, select, etc.)";

/// Maximum number of options of a `select` dialog.
const MAX_OPTIONS: usize = 12;

const NO_ANSWER: &str =
    "The user did not answer in time. Do not assume an answer; ask again only if it is essential.";

#[derive(Deserialize, Schema)]
pub struct AskUserAction {
    /// Dialog kind.
    #[schema(variants("confirm", "input", "select"))]
    pub kind: String,
    /// The question (short, in the user's language).
    pub prompt: String,
    /// select: 2-12 short options.
    #[serde(default)]
    pub options: Vec<String>,
    /// input: hide the typing (passwords, tokens).
    #[serde(default)]
    pub secret: bool,
    /// input: allow several lines.
    #[serde(default)]
    pub multiline: bool,
    /// input: hint in the empty field.
    #[serde(default)]
    pub placeholder: Option<String>,
    /// input: prefilled value; confirm: "yes" preselects yes.
    #[serde(default)]
    pub default: Option<String>,
}

/// `ask_user`: shows the dialog and returns the answer as text for the model.
///
/// `user` is the session's owner: secrets typed by the user are kept in his state and the model
/// gets only a placeholder. Never fails: problems become the result so the model can react.
pub async fn handle_ask_user(
    tx: &Sender<Bytes>,
    user: Option<Arc<UserState>>,
    action: AskUserAction,
) -> String {
    let AskUserAction {
        kind,
        prompt,
        options,
        secret,
        multiline,
        placeholder,
        default,
    } = action;

    let prompt = prompt.trim().to_owned();
    if prompt.is_empty() {
        return "Tool error: `prompt` must not be empty.".into();
    }

    let kind = kind.trim().to_lowercase();
    let kind = match kind.as_str() {
        "confirm" | "yes_no" => "confirm",
        "input" | "text" | "prompt" => "input",
        "secret" | "password" => "secret",
        "select" | "choice" => "select",
        other => {
            return format!(
                "Tool error: unknown kind `{other}`. Use \"confirm\", \"input\" or \"select\"."
            );
        }
    };

    // validate before the user is bothered
    let options: Vec<String> = options
        .into_iter()
        .map(|o| o.trim().to_owned())
        .filter(|o| !o.is_empty())
        .collect();
    if kind == "select" && !(2..=MAX_OPTIONS).contains(&options.len()) {
        return format!(
            "Tool error: kind=\"select\" needs 2-{MAX_OPTIONS} non-empty `options`, got {}.",
            options.len()
        );
    }

    match kind {
        "confirm" => {
            let preselect = default
                .as_deref()
                .map(|d| matches!(d.trim().to_lowercase().as_str(), "yes" | "y" | "true"))
                .unwrap_or(false)
                .then_some(Confirm::Yes);

            match event!(Dialog::confirm(prompt, preselect), DIALOG_TIMEOUT) {
                Ok(Some(Confirm::Yes)) | Ok(Some(Confirm::Always)) => {
                    "The user answered: YES.".into()
                }
                Ok(Some(_)) => "The user answered: NO. Do not perform the action.".into(),
                Ok(None) => NO_ANSWER.into(),
                Err(e) => dialog_failed(e),
            }
        }

        "input" | "secret" => {
            let secret = secret || kind == "secret";
            let dialog_options = InputOptions {
                placeholder,
                default,
                multiline,
                secret,
            };

            match event!(Dialog::input(prompt, dialog_options), DIALOG_TIMEOUT, String) {
                Ok(Some(value)) if secret && !value.is_empty() => {
                    // the value is kept in the state of THIS user; the model gets a placeholder
                    let Some(user) = user else {
                        return "Tool error: secrets are not available in this context. \
                                Ask the user to run the command themselves."
                            .into();
                    };
                    let placeholder = user.store_secret(value);
                    format!(
                        "The user entered the secret. Use {placeholder} wherever the value is needed \
                         (tool arguments, skill queries): the kernel substitutes it. You cannot see the value."
                    )
                }
                Ok(Some(value)) if !secret && !value.trim().is_empty() => {
                    format!("The user's input:\n{value}")
                }
                Ok(Some(_)) => "The user left the input empty.".into(),
                Ok(None) => NO_ANSWER.into(),
                Err(e) => dialog_failed(e),
            }
        }

        _ => {
            // "select"
            match event!(
                Dialog::select(prompt, options.clone()),
                DIALOG_TIMEOUT,
                Option<usize>
            ) {
                Ok(Some(Some(index))) => match options.get(index) {
                    Some(item) => format!("The user selected: {item}"),
                    None => "The user's selection is out of range; ask again.".into(),
                },
                Ok(Some(None)) => "The user cancelled the selection.".into(),
                Ok(None) => NO_ANSWER.into(),
                Err(e) => dialog_failed(e),
            }
        }
    }
}

/// Text for the model when the dialog itself failed.
fn dialog_failed(e: impl std::fmt::Display) -> String {
    format!("The dialog failed: {e}. The user could not be asked; do not assume an answer.")
}
