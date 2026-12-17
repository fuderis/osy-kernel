//! Helper methods module.

pub mod text;
pub use text::*;

pub mod info;
pub use info::*;

pub mod context;
pub use context::*;

pub mod prompt;
pub use prompt::*;

pub mod cli;
pub use cli::*;

pub mod usage;
pub use usage::*;

pub mod errors;
pub use errors::*;

pub mod compact;

pub mod redact;
pub use redact::redact_secret_args;

/// Pause before retrying a failed LLM request (0.4s, 0.8s, 1.6s... up to 6.4s).
///
/// Used only for transport errors (rate limits, 5xx, broken streams):
/// retrying instantly would burn all attempts within a second.
pub async fn backoff(attempt: usize) {
    let shift = attempt.saturating_sub(1).min(4) as u32;
    tokio::time::sleep(std::time::Duration::from_millis(400u64 << shift)).await;
}
