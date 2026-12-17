//! The protocol between the kernel (or an agent) and the client.
//!
//! * [`Event`]: items of the SSE stream (`Thinking`, `Answer`, `Error`, `Dialog`, `Usage`, `Finish`);
//! * [`Dialog`]: an interactive request (`Script`, `Confirm`, `Input`, `Select`) with builders and
//!   `dispatch`, which registers a callback and waits for the client's answer.

use crate::{Id, ScriptLang};

use atoman::Result;
use pearce::{Bytes, Callback};
use rigging::widgets::Confirm;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::sync::mpsc;

/// Interactive request sent from the kernel (or an agent) to the user's client.
///
/// Every dialog carries an `id`: the sender registers a `Callback` for it and waits until
/// the client posts the answer to `/callback/{id}`.
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub enum Dialog {
    /// A script that is executed on the client machine (bash or Python 3).
    Script {
        id: String,
        code: String,
        /// `true` (default): the client decides by itself whether to ask: scripts that are
        /// provably read-only run silently (`execution.script_confirm = "auto"`), everything else
        /// and every dangerous script is shown to the user first. `false`: the sender has already
        /// obtained an explicit confirmation, the client runs the script without asking.
        /// The model's own `run_command` always sends `true`.
        #[serde(default = "default_true")]
        needs_confirm: bool,
        /// Language of `code` (bash by default; older senders do not know the field).
        #[serde(default)]
        lang: ScriptLang,
    },
    /// A yes/no question.
    Confirm {
        id: String,
        prompt: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<Confirm>,
    },
    /// Text input: a single line, several lines or a secret (hidden characters).
    #[serde(alias = "Prompt")]
    Input {
        id: String,
        prompt: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        /// Pre-filled value (ignored for secrets).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<String>,
        #[serde(default)]
        multiline: bool,
        /// Hide the typed characters (passwords, tokens, API keys).
        #[serde(default)]
        secret: bool,
    },
    /// Choose one item from a list.
    Select {
        id: String,
        prompt: String,
        items: Vec<String>,
    },
}

/// Options of the [`Dialog::Input`] dialog.
#[derive(Debug, Clone, Default)]
pub struct InputOptions {
    pub placeholder: Option<String>,
    pub default: Option<String>,
    pub multiline: bool,
    pub secret: bool,
}

impl Dialog {
    /// Returns dialog event ID.
    pub fn get_id(&self) -> &str {
        match self {
            Self::Confirm { id, .. } => id,
            Self::Input { id, .. } => id,
            Self::Select { id, .. } => id,
            Self::Script { id, .. } => id,
        }
    }

    /// Universal method for sending any dialogue and waiting for the result.
    pub async fn dispatch<T>(self, tx: &mpsc::Sender<Bytes>, timeout: Duration) -> Result<Option<T>>
    where
        T: serde::de::DeserializeOwned + Send + 'static,
    {
        let id = self.get_id().to_string();
        let mut callback = Callback::register(&id);
        tx.send(Event::Dialog(self).into()).await?;

        use atoman::error::Error;

        let output = tokio::select! {
            _ = tx.closed() => return Err(Error::Custom(format!("Channel is already closed.")).into()),
            res = callback.recv::<T>(timeout) => {
                res.map_err(|e| Error::Custom(format!("Dialog action failed: {e}")))?
            }
        };

        Ok(output)
    }

    /// Builds a code execution dialog in the given language.
    /// Expected response type on `dispatch`: `Option<CommandResult>`.
    pub fn script(lang: ScriptLang, code: impl Into<String>) -> Self {
        Self::Script {
            id: Id::new().to_string(),
            code: code.into(),
            needs_confirm: true,
            lang,
        }
    }

    /// Builds a code execution dialog in the given language (without confirmation).
    /// Expected response type on `dispatch`: `Option<CommandResult>`.
    pub fn silent_script(lang: ScriptLang, code: impl Into<String>) -> Self {
        Self::Script {
            id: Id::new().to_string(),
            code: code.into(),
            needs_confirm: false,
            lang,
        }
    }

    /// Builds a confirmation dialog [y/n].
    /// Expected response type on `dispatch`: `Option<Confirm>`.
    pub fn confirm(prompt: impl Into<String>, default: Option<Confirm>) -> Self {
        Self::Confirm {
            id: Id::new().to_string(),
            prompt: prompt.into(),
            default,
        }
    }

    /// Builds a text input dialog (single line, multiline or secret).
    /// Expected response type on `dispatch`: `Option<String>`.
    pub fn input(prompt: impl Into<String>, options: InputOptions) -> Self {
        let InputOptions {
            placeholder,
            default,
            multiline,
            secret,
        } = options;
        Self::Input {
            id: Id::new().to_string(),
            prompt: prompt.into(),
            placeholder,
            // a secret is never pre-filled
            default: if secret { None } else { default },
            // hidden input is always a single line
            multiline: multiline && !secret,
            secret,
        }
    }

    /// Builds a single-line input prompt dialog.
    /// Expected response type on `dispatch`: `Option<String>`.
    pub fn prompt(
        prompt: impl Into<String>,
        placeholder: Option<String>,
        default: Option<String>,
    ) -> Self {
        let options = InputOptions {
            placeholder,
            default,
            ..Default::default()
        };
        Self::input(prompt, options)
    }

    /// Builds a multiline input prompt dialog.
    /// Expected response type on `dispatch`: `Option<String>`.
    pub fn multiline_prompt(
        prompt: impl Into<String>,
        placeholder: Option<String>,
        default: Option<String>,
    ) -> Self {
        let options = InputOptions {
            placeholder,
            default,
            multiline: true,
            ..Default::default()
        };
        Self::input(prompt, options)
    }

    /// Builds a secret input prompt dialog (passwords, tokens, etc.).
    /// Expected response type on `dispatch`: `Option<String>`.
    pub fn secret(prompt: impl Into<String>, placeholder: Option<String>) -> Self {
        let options = InputOptions {
            placeholder,
            secret: true,
            ..Default::default()
        };
        Self::input(prompt, options)
    }

    /// Builds a selection list dialog.
    /// Expected response type on `dispatch`: `Option<Option<usize>>`.
    pub fn select(prompt: impl Into<String>, items: Vec<String>) -> Self {
        Self::Select {
            id: Id::new().to_string(),
            prompt: prompt.into(),
            items,
        }
    }
}

/// Assistant stream event
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(tag = "type", content = "content", rename_all = "snake_case")]
pub enum Event {
    Thinking(String),
    Answer(String),
    Error(String),
    Dialog(Dialog),
    /// Token usage of the finished query (sent right before `Finish`).
    Usage {
        /// Tokens sent to the model (all requests of the query).
        prompt_tokens: u64,
        /// Tokens received from the model.
        completion_tokens: u64,
        /// `true` if the numbers were counted locally by the kernel (with the `anylm` tokenizer),
        /// `false` if they come from the provider.
        estimated: bool,
    },
    Finish,
}

impl From<Dialog> for Event {
    fn from(dialog: Dialog) -> Self {
        Event::Dialog(dialog)
    }
}

impl From<Dialog> for Bytes {
    fn from(dialog: Dialog) -> Self {
        Event::from(dialog).into()
    }
}

impl From<Event> for String {
    fn from(event: Event) -> Self {
        serde_json::to_string(&event).expect("Event serialization should not fail")
    }
}

impl From<Event> for Bytes {
    fn from(event: Event) -> Self {
        String::from(event).into()
    }
}

fn default_true() -> bool {
    true
}
