//! Script safety check (runs in the CLI process, right before a script is executed).
//!
//! The model never decides whether the user is asked: the client classifies the script itself.
//!
//! * [`Risk::Safe`]: provably read-only (shell) or only computing (Python). Runs without a question
//!   (unless `execution.script_confirm = "always"`).
//! * [`Risk::Review`]: anything the check cannot prove harmless. Always asks.
//! * [`Risk::Dangerous`]: known destructive patterns (`rm -rf`, disk tools, `git reset --hard`,
//!   piping into a shell, root privileges...). Always asks, with a warning.
//!
//! Every list (read-only commands, dangerous commands and texts, secrets, pure Python modules...)
//! is in one file, `$config$/guard.toml`, see [`GuardRules`].

pub mod python;
pub mod shell;

use crate::config::{GuardRules, ScriptConfirm};
use osy_share::ScriptLang;

/// How risky a script is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Risk {
    Safe,
    Review,
    Dangerous,
}

/// Result of the check.
#[derive(Clone, Debug)]
pub struct Assessment {
    pub risk: Risk,
    /// Why the script is not safe (empty for [`Risk::Safe`]).
    pub reason: String,
}

impl Assessment {
    pub fn safe() -> Self {
        Self {
            risk: Risk::Safe,
            reason: String::new(),
        }
    }

    pub fn review(reason: impl Into<String>) -> Self {
        Self {
            risk: Risk::Review,
            reason: reason.into(),
        }
    }

    pub fn dangerous(reason: impl Into<String>) -> Self {
        Self {
            risk: Risk::Dangerous,
            reason: reason.into(),
        }
    }

    /// The warning for the confirmation dialog (only for dangerous scripts).
    pub fn warning(&self) -> Option<&str> {
        (self.risk == Risk::Dangerous).then_some(self.reason.as_str())
    }
}

/// Classifies a script with the rules from `$config$/guard.toml`.
pub fn assess(lang: ScriptLang, code: &str) -> Assessment {
    assess_with(lang, code, &GuardRules::get())
}

/// Classifies a script with explicit rules.
pub fn assess_with(lang: ScriptLang, code: &str, rules: &GuardRules) -> Assessment {
    match lang {
        ScriptLang::Shell => shell::assess(code, rules),
        ScriptLang::Python => python::assess(code, rules),
    }
}

/// Must the user confirm the script? Anything that is not provably safe is confirmed in
/// every mode; `Always` additionally confirms the safe scripts.
pub fn needs_confirmation(mode: ScriptConfirm, assessment: &Assessment) -> bool {
    assessment.risk != Risk::Safe || mode == ScriptConfirm::Always
}

/// Does a shell script invoke `sudo` anywhere?
pub fn uses_sudo(code: &str) -> bool {
    shell::uses_sudo(code, &GuardRules::get())
}
