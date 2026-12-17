//! What happened during one turn: the skills and commands that were used. The orchestrator fills
//! it while it works; the memory step reads it afterwards.

use std::sync::{Arc, Mutex};

/// What kind of action it was.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActionKind {
    /// A task given to a skill (`use_skill`).
    Skill,
    /// Code run on the user's machine (`run_command`).
    Command,
}

/// One action of the turn.
#[derive(Clone, Debug)]
pub struct Action {
    pub kind: ActionKind,
    /// The skill name, or `shell` / `python`.
    pub name: String,
    /// The task text or the code.
    pub input: String,
    /// The result as the model saw it.
    pub output: String,
    pub failed: bool,
}

/// The actions of one turn (cheap to clone: all clones share the list, like `Usage`).
#[derive(Clone, Debug, Default)]
pub struct Trace(Arc<Mutex<Vec<Action>>>);

impl Trace {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a skill task.
    pub fn skill(&self, name: &str, input: &str, output: &str, failed: bool) {
        self.push(ActionKind::Skill, name, input, output, failed);
    }

    /// Records a command (`kind` is `shell` or `python`).
    pub fn command(&self, kind: &str, input: &str, output: &str, failed: bool) {
        self.push(ActionKind::Command, kind, input, output, failed);
    }

    /// The recorded actions in the order they happened.
    pub fn actions(&self) -> Vec<Action> {
        self.0.lock().map(|list| list.clone()).unwrap_or_default()
    }

    /// Was any action taken?
    pub fn is_empty(&self) -> bool {
        self.0.lock().map(|list| list.is_empty()).unwrap_or(true)
    }

    /// Was any action of this kind taken?
    pub fn has(&self, kind: ActionKind) -> bool {
        self.0
            .lock()
            .map(|list| list.iter().any(|a| a.kind == kind))
            .unwrap_or(false)
    }

    fn push(&self, kind: ActionKind, name: &str, input: &str, output: &str, failed: bool) {
        if let Ok(mut list) = self.0.lock() {
            list.push(Action {
                kind,
                name: name.to_owned(),
                input: input.to_owned(),
                output: output.to_owned(),
                failed,
            });
        }
    }
}
