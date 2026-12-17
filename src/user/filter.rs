//! Automatic filtering of the dialog map (see docs/implementation.md).
//!
//! Every `context.map_filter_every` requests a cheap background LLM call looks at the older turns
//! of the session and decides which of them are still worth a line in the dialog map. The rest is
//! **hidden from the map only**: the original messages stay in the database and `read_history`
//! still returns them. The filter writes no notes: what was done is recorded by the memory step
//! after the turn (see `memory`).

use anylm::Schema;
use serde::{Deserialize, Serialize};

/// Turns the filter looks at in one run (the most recent visible ones outside the preserved window).
pub const MAX_CANDIDATES: usize = 60;
/// Fewer candidates are not worth a model call.
pub const MIN_CANDIDATES: usize = 4;
/// The most recent candidates are never hidden: the model may need them for the next request.
pub const ALWAYS_KEEP_LAST: usize = 2;

/// Which turns are hidden from the dialog map (stored in the session table).
#[derive(Debug, Clone, Default, Serialize, Deserialize, Eq, PartialEq)]
pub struct MapFilter {
    /// Hidden turn indices, sorted and unique.
    #[serde(default)]
    pub hidden: Vec<usize>,
    /// Number of turn pairs at the last filter run (the next run is due `every` turns later).
    #[serde(default)]
    pub checked_at: usize,
}

impl MapFilter {
    pub fn is_hidden(&self, index: usize) -> bool {
        self.hidden.binary_search(&index).is_ok()
    }

    /// Hides turns (the list stays sorted and unique).
    pub fn hide(&mut self, indices: impl IntoIterator<Item = usize>) {
        self.hidden.extend(indices);
        self.hidden.sort_unstable();
        self.hidden.dedup();
    }

    /// The first `removed` turns were deleted (`/compact`): the rest is renumbered from 0.
    pub fn shift(&mut self, removed: usize) {
        self.hidden = self
            .hidden
            .iter()
            .filter(|i| **i >= removed)
            .map(|i| i - removed)
            .collect();
        self.checked_at = self.checked_at.saturating_sub(removed);
    }

    /// Is a run due? `every == 0` turns the filter off.
    pub fn due(&self, pairs_count: usize, every: usize) -> bool {
        every > 0 && pairs_count >= self.checked_at.saturating_add(every)
    }

    /// How many of the first `end` turns are hidden.
    pub fn hidden_before(&self, end: usize) -> usize {
        self.hidden.partition_point(|i| *i < end)
    }
}

#[derive(Debug, Clone, Default, Deserialize, Eq, PartialEq, Schema)]
pub struct Verdict {
    /// Turns that stay in the map.
    pub keep: Vec<usize>,
}

/// Candidates that are not kept (the last `ALWAYS_KEEP_LAST` are always kept).
pub fn to_hide(candidates: &[usize], keep: &[usize]) -> Vec<usize> {
    let protected = candidates.len().saturating_sub(ALWAYS_KEEP_LAST);
    candidates
        .iter()
        .take(protected)
        .filter(|i| !keep.contains(i))
        .copied()
        .collect()
}

/// The user message of the filter call.
pub fn build_request(lines: &[(usize, String)]) -> String {
    let map: Vec<&str> = lines.iter().map(|(_, line)| line.as_str()).collect();
    format!("DIALOG MAP ([ID] user -> assistant):\n{}", map.join("\n"))
}
