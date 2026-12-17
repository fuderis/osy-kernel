//! Common imports of the kernel (`use crate::prelude::*`): config, errors, logger, shared state
//! and the ecosystem crates.

#![allow(unused_imports)]

// Domain crates
pub use crate::{config::Config, error::Error};
pub use osy_event::event;
pub use osy_share::{Dialog, Event, Id, ScriptLang::*, SessionId};

// Basic primitives
pub use atoman::{
    DynError, Result, StdResult,
    config::ConfigExt,
    logger::{LogExt, Logger, Span, error, info, log, trace, warn},
    shared::{SharedMap, SharedSet},
    state::{State, StateGuard},
};
pub use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    time::Duration,
};
pub use tokio::sync::{Mutex, RwLock, mpsc::Sender};

// Ecosystem crates
pub use chrono::{DateTime, Local, Utc};
pub use macron::{Display, From, arc, async_recursion, async_trait, path, str};
pub use pearce::{Bytes, Client, Json, Paths, Query, Response, StreamExt};

// Serialization
pub use serde::{Deserialize, Serialize};
pub use serde_json::{self as json, Value as JsonValue, json};
