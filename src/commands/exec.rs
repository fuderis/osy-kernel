//! Direct tool calls without an LLM: `osy <skill>.<tool> key=value` (or JSON), and the aliases
//! of the `[aliases]` section of `config.toml`.

use crate::{chat, prelude::*, utils};

use osy_share::ToolQuery;
use serde_json::{Map, Value as JsonValue};

/// API: Handling specific skill tool.
///
/// A tool is always called inside a session. A direct call from the CLI works in its own private
/// ephemeral session of the user `0` (the same user as in `osy chat -u 0`, so placeholders of
/// secrets typed there can be used). The session is purged when the call is finished.
pub async fn handle_tool_call(skill_name: &str, tool_name: &str, payload: &[String]) -> Result<()> {
    let json_payload = parse_payload(&payload)?;

    let port = Config::get().server.port;
    let base_url = format!("http://127.0.0.1:{port}");
    let client = Client::tcp();

    // opening the session on the server
    let sid = SessionId::new(0);
    let init = client
        .post(&format!("{base_url}/sessions/{sid}/init"))
        .json(&utils::session_info(sid))
        .send()
        .await?;
    if !init.status().is_success() {
        return Err(format!(
            "Failed to open a session for the tool call: {}",
            init.status()
        )
        .into());
    }

    // rendering response
    let result = chat::render_response(
        format!("{base_url}/sessions/{sid}/skills/{skill_name}/call/{tool_name}"),
        ToolQuery {
            current_path: std::env::current_dir()
                .map_err(|e| {
                    warn!("Failed to get current_dir: {e}");
                    e
                })
                .ok(),
            payload: json_payload,
        },
    )
    .await;

    // closing the session (an ephemeral one is erased), whatever the result of the call was
    if let Err(e) = client
        .post(&format!("{base_url}/sessions/{sid}/finish"))
        .send()
        .await
    {
        warn!("Failed to finish the session `{sid}`: {e}");
    }

    result
}

/// API: Handling specific tool alias.
pub async fn handle_tool_alias(alias_name: String, payload: Vec<String>) -> Result<()> {
    let Some(alias) = Config::get().aliases.get(&alias_name).map(|v| v.clone()) else {
        return Err(Error::Custom(format!("Unknown alias name `{alias_name}`.")).into());
    };

    handle_tool_call(
        &alias.skill,
        &alias.tool,
        &vec![alias.payload, payload]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
    )
    .await
}

/// Builds a JSON payload from raw CLI arguments.
///
/// - If the arguments form a JSON object/array, it is parsed as JSON.
///   (Joined with a space, so unquoted JSON that the shell split into
///   several arguments still works.)
/// - Otherwise every argument must be a separate `key=value` pair.
///   Values are taken as-is, so spaces inside an argument are preserved.
fn parse_payload(payload: &[String]) -> Result<JsonValue> {
    if payload.is_empty() {
        return Ok(JsonValue::Object(Map::new()));
    }

    let first = payload[0].trim_start();
    if first.starts_with('{') || first.starts_with('[') {
        let joined = payload.join(" ");
        let joined = joined.trim();

        return Ok(serde_json::from_str::<JsonValue>(joined)
            .unwrap_or_else(|_| JsonValue::String(joined.to_string())));
    }

    parse_cli_kv(payload)
}

/// Parses CLI key-value arguments: one `key=value` per argument.
fn parse_cli_kv(args: &[String]) -> Result<JsonValue> {
    let mut map = Map::new();

    for arg in args {
        let Some((key, val)) = arg.split_once('=') else {
            return Err(format!("Expected `key=value`, got: {arg}").into());
        };

        let key = key.trim();
        if key.is_empty() {
            return Err(format!("Empty key in argument: {arg}").into());
        }

        map.insert(key.to_string(), parse_primitive_value(val));
    }

    Ok(JsonValue::Object(map))
}

fn parse_primitive_value(val: &str) -> JsonValue {
    match val {
        "true" => JsonValue::Bool(true),
        "false" => JsonValue::Bool(false),
        "null" => JsonValue::Null,
        _ => {
            if let Ok(num) = val.parse::<i64>() {
                JsonValue::Number(num.into())
            } else if let Ok(num) = val.parse::<f64>() {
                serde_json::Number::from_f64(num)
                    .map(JsonValue::Number)
                    .unwrap_or_else(|| JsonValue::String(val.to_string()))
            } else {
                JsonValue::String(val.to_string())
            }
        }
    }
}
