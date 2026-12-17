//! Secret-looking arguments of tool calls never go to the logs or to the client.

use crate::prelude::*;

/// True for argument names that usually hold secrets.
fn is_sensitive_key(key: &str) -> bool {
    const MARKERS: &[&str] = &[
        "password",
        "passwd",
        "secret",
        "token",
        "api_key",
        "apikey",
        "authorization",
        "credential",
        "private_key",
    ];
    let key = key.to_lowercase();
    MARKERS.iter().any(|m| key.contains(m))
}

fn redact_secret_value(value: &mut JsonValue) {
    match value {
        JsonValue::Object(map) => {
            for (key, val) in map.iter_mut() {
                if is_sensitive_key(key) {
                    *val = JsonValue::String("***".into());
                } else {
                    redact_secret_value(val);
                }
            }
        }
        JsonValue::Array(items) => items.iter_mut().for_each(redact_secret_value),
        _ => {}
    }
}

/// Hides secret-looking arguments of a tool call before the text goes to logs or to the client.
/// Text that is not JSON is returned as is.
pub fn redact_secret_args(raw: &str) -> String {
    match serde_json::from_str::<JsonValue>(raw) {
        Ok(mut value) => {
            redact_secret_value(&mut value);
            value.to_string()
        }
        Err(_) => raw.to_owned(),
    }
}
