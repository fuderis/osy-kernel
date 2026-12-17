//! `CommandResult` (stdout, stderr, exit code) of a script run on the client, and `ScriptLang`
//! (shell or Python).

use serde::{Deserialize, Serialize};

/// Command execution results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i16,
    pub success: bool,
}

/// Language of a script that the client executes.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ScriptLang {
    /// A shell script (bash).
    #[default]
    Shell,
    /// Python 3 (the code is fed to the interpreter through stdin).
    Python,
}
