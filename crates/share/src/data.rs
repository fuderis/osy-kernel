//! `StatusData`: the body of the kernel's `/status` and `/refresh` answers.

use crate::AgentMeta;
use serde::{Deserialize, Serialize};

/// Server status data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusData {
    pub agents_list: Vec<AgentMeta>,
}
