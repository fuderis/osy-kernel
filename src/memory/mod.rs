//! The memory step: what the kernel writes down after a turn.
//!
//! The model has no memory tools. Instead, after a turn in which skills (or, if configured,
//! commands) did real work, ONE cheap model call looks at the finished turn and decides what is
//! worth keeping:
//!
//! * **facts**: lasting things about the user, written to the long-term memory (RAG);
//! * **notes**: the state of this session (what was done, paths, decisions, unfinished tasks);
//! * **drop_notes**: notes that became outdated.
//!
//! Plain conversation never reaches it: when no action was taken the call is not even made.
//! It runs in the background after the answer is delivered, so it costs the user no waiting.

pub mod record;
pub mod trace;

pub use record::{MemoryRecord, Recorded, build_request, is_due, limit, record, spawn_record};
pub use trace::{Action, ActionKind, Trace};
