//! Prompt helpers: the session's local time, the CLI's `SessionInfo` and the base system prompt
//! (OS, working directory, time).

use crate::{prelude::*, utils};

use chrono::{FixedOffset, Local};
use osy_share::SessionInfo;

/// Returns session local date time
pub fn now_local(timezone_m: i16) -> DateTime<FixedOffset> {
    let offset_seconds = (timezone_m as i32) * 60;
    let tz =
        FixedOffset::east_opt(offset_seconds).unwrap_or_else(|| FixedOffset::east_opt(0).unwrap());

    let utc_now = Utc::now();
    utc_now.with_timezone(&tz)
}

// Returns local session info (for CLI chat).
pub fn session_info(sid: SessionId) -> SessionInfo {
    let tz_minutes = (Local::now().offset().local_minus_utc() / 60) as i16;
    SessionInfo {
        id: sid,
        system_info: Some(utils::system_info()),
        current_path: std::env::current_dir().ok(),
        timezone: tz_minutes,
    }
}

/// Generates the base system prompt
pub fn system_prompt(info: &SessionInfo, cfg: &Config) -> String {
    let now_utc = Utc::now();
    let now_local = now_local(info.timezone);

    cfg.llm
        .system_prompt()
        .replace(
            "{SYSTEM_INFO}",
            &info
                .system_info
                .as_ref()
                .map(|s| s.as_str())
                .unwrap_or("Unknown OS"),
        )
        .replace(
            "{CURRENT_DIR}",
            &info
                .current_path
                .as_ref()
                .map(|path| path.to_string_lossy())
                .unwrap_or("Unknown".into()),
        )
        .replace(
            "{DATETIME_GLOBAL}",
            &now_utc.format("%A, %B %d, %Y, %I:%M %p UTC").to_string(),
        )
        .replace(
            "{DATETIME_LOCAL}",
            &now_local.format("%A, %B %d, %Y, %I:%M %p %Z").to_string(),
        )
}
