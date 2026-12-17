//! Session notes: the state of ONE session (what was done, paths, decisions, unfinished tasks).
//!
//! The kernel writes them itself after a turn in which skills or commands were used (see
//! `memory`); the model has no tool for it. The user sees and edits them with `/notes`.
//! They live and die with the session: `/clear` and `/compact` delete them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Maximum number of notes per session (pinned ones included).
pub const NOTES_MAX: usize = 24;
/// Maximum length of one note (in characters).
pub const NOTE_MAX_CHARS: usize = 300;

/// One note: a line of the session state.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SessionNote {
    /// Short ID (cheap in the prompt, never reused within one notebook).
    pub id: u16,
    pub text: String,
    pub created_at: DateTime<Utc>,
    /// Pinned by the user: the kernel never drops such a note (only the user can).
    #[serde(default)]
    pub pinned: bool,
}

/// The notebook of one session (stored under a single key, see `Session`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SessionNotes {
    /// Counter of the next ID: IDs are not reused.
    pub next_id: u16,
    pub items: Vec<SessionNote>,
}

/// Result of [`SessionNotes::apply`].
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub struct NotesOutcome {
    pub added: usize,
    pub dropped: usize,
    /// An attempt to drop pinned notes: they were kept.
    pub pinned_kept: usize,
    /// The notebook is full: some of the new notes were not stored.
    pub full: bool,
}

/// Result of adding one note.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Push {
    /// The note was stored under this ID.
    Added(u16),
    /// The note is empty or already exists: nothing was changed.
    Skipped,
    /// The notebook is full.
    Full,
}

impl SessionNotes {
    /// The recorder's batch: drops notes by ID (pinned ones are kept), then adds new ones
    /// (empty and duplicate notes are skipped).
    ///
    /// Overflow is not an error: the notes that do not fit are lost, the next turn may drop
    /// outdated ones first.
    pub fn apply(&mut self, add: Vec<String>, drop: &[u64]) -> NotesOutcome {
        let mut outcome = NotesOutcome::default();

        let before = self.items.len();
        let mut pinned_kept = 0;
        self.items.retain(|n| {
            if !drop.contains(&(n.id as u64)) {
                return true;
            }
            if n.pinned {
                pinned_kept += 1;
                return true;
            }
            false
        });
        outcome.dropped = before - self.items.len();
        outcome.pinned_kept = pinned_kept;

        for text in add {
            match self.push(&text, false) {
                Push::Added(_) => outcome.added += 1,
                Push::Skipped => {}
                Push::Full => {
                    outcome.full = true;
                    break;
                }
            }
        }

        outcome
    }

    /// Adds a note (`NOTES_MAX`).
    pub fn push(&mut self, text: &str, pinned: bool) -> Push {
        let text = clean(text);
        if text.is_empty() || self.items.iter().any(|n| n.text == text) {
            return Push::Skipped;
        }
        if self.items.len() >= NOTES_MAX {
            return Push::Full;
        }

        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        self.items.push(SessionNote {
            id,
            text,
            created_at: Utc::now(),
            pinned,
        });
        Push::Added(id)
    }

    /// Removes a note by ID, pinned or not (the user's command). `false` = no such note.
    pub fn remove(&mut self, id: u16) -> bool {
        let before = self.items.len();
        self.items.retain(|n| n.id != id);
        self.items.len() != before
    }

    /// Pins or unpins a note. `false` = no such note.
    pub fn set_pinned(&mut self, id: u16, pinned: bool) -> bool {
        match self.items.iter_mut().find(|n| n.id == id) {
            Some(note) => {
                note.pinned = pinned;
                true
            }
            None => false,
        }
    }

    /// Removes all notes (IDs are still not reused).
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// The block of the system prompt (empty if there are no notes: zero tokens).
    pub fn prompt_block(&self) -> String {
        if self.items.is_empty() {
            return String::new();
        }

        let mut out = String::from("SESSION NOTES (state of this session, kept by the system):\n");
        for note in &self.items {
            out.push_str(&format!("  * {}\n", note.text));
        }
        out
    }

    /// The notes with their IDs, for the recorder that decides which ones are outdated.
    pub fn numbered(&self) -> String {
        self.items
            .iter()
            .map(|n| {
                let pin = if n.pinned { " (pinned)" } else { "" };
                format!("[{}]{pin} {}", n.id, n.text)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Trims a note and cuts it by characters.
///
/// Not `strip_markdown`: it would eat `_`, `*` and backticks in paths.
fn clean(text: &str) -> String {
    text.trim().chars().take(NOTE_MAX_CHARS).collect()
}
