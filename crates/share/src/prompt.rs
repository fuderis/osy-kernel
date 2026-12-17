//! `PromptData` and the length limits of the custom prompt (`/prompt`) and the session rules (`/rules`).

use serde::{Deserialize, Serialize};

/// Maximum length of the user's custom prompt (in characters): it is sent with every request.
pub const USER_PROMPT_MAX_CHARS: usize = 4000;

/// Maximum length of the session rules (in characters): they are sent with every request of the session.
pub const SESSION_RULES_MAX_CHARS: usize = 2000;

/// A prompt text edited by the user: the custom prompt (`/prompt`, all sessions of the user)
/// or the rules of one session (`/rules`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PromptData {
    /// The prompt text (empty = no prompt).
    #[serde(default)]
    pub text: String,
}
