//! Secrets that must not reach the language model, scoped per user.
//!
//! When the model asks the user for a secret (`ask_user` with `secret = true`), the value is
//! stored in [`UserState`] and the model receives only a placeholder such as
//! `{{secret:3f9a1c2b7d10}}`. The kernel substitutes the real value into tool arguments right
//! before the call, and masks it again if a tool echoes it back.

use std::time::Instant;

use atoman::dashmap::DashMap;

use crate::prelude::*;

/// Placeholders kept per user at the same time (the oldest is dropped).
const MAX_SECRETS: usize = 16;
/// Lifetime of a stored secret.
const SECRET_TTL: Duration = Duration::from_secs(30 * 60);
/// Values shorter than this are not masked in tool output (too many false matches).
pub(super) const MIN_MASK_LEN: usize = 4;

pub(crate) const PREFIX: &str = "{{secret:";
const SUFFIX: &str = "}}";

#[derive(Clone)]
pub struct SecretEntry {
    pub(crate) value: String,
    pub(crate) created: Instant,
}

pub(crate) fn placeholder(handle: &str) -> String {
    format!("{PREFIX}{handle}{SUFFIX}")
}

pub(crate) fn purge(map: &DashMap<String, SecretEntry>) {
    map.retain(|_, e| e.created.elapsed() < SECRET_TTL);

    while map.len() > MAX_SECRETS {
        let oldest = map
            .iter()
            .min_by_key(|entry| entry.value().created)
            .map(|entry| entry.key().clone());
        match oldest {
            Some(key) => {
                map.remove(&key);
            }
            None => break,
        }
    }
}
