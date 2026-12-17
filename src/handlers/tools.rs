//! One agent tool call over IPC. `handle_tool_call` serves direct calls; `handle_tool` restarts a
//! dead agent (one retry), relays dialogs, substitutes secret placeholders and collects the result.

use crate::{
    Manager,
    prelude::*,
    user::{Session, UserState, session::SharedSession},
    utils,
};

use anylm::api::{ToolCall, ToolCallFunction};
use osy_share::{Event, ToolQuery};
use pearce::Callback;

/// API: Handles skill tool call.
pub async fn handle_tool_call(
    paths: Paths<(SessionId, String, String)>,
    query: Json<ToolQuery<JsonValue>>,
) -> Response {
    let (sid, skill_name, tool_name) = paths.0;
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query.0;

    Response::ok().stream(
        async move |tx| {
            // a tool is always called in the context of an active session
            let session = match Session::require(&sid) {
                Ok(session) => session,
                Err(e) => {
                    error!("[handle_tool_call{{sid={sid}}}] {e}");
                    tx.send(Event::Error(e.to_string()).into()).await.ok();
                    return;
                }
            };

            let Some(agent) = Manager::get_by_skill(&skill_name).await else {
                let err_msg = format!("Agent for skill `{skill_name}` not found.");
                error!("[handle_tool_call] {err_msg}");
                let _ = tx.send(Event::Error(err_msg).into()).await;
                return;
            };

            let sock_path = agent.metadata.sock_path.to_string_lossy().to_string();
            let agent_name = agent.metadata.name.clone();

            let tool_call = ToolCall {
                id: "".into(),
                kind: "".into(),
                func: ToolCallFunction {
                    name: tool_name,
                    json_str: payload.to_string(),
                },
            };

            let client = Client::ipc(&sock_path);

            match handle_tool(
                client,
                sock_path,
                agent_name,
                skill_name,
                tool_call,
                current_path,
                session,
                tx.clone(),
            )
            .await
            {
                Ok((_, result_text)) => {
                    tx.send(Event::Answer(result_text).into()).await.ok();
                    tx.send(Event::Finish.into()).await.ok();
                }
                Err(e) => {
                    error!("[handle_tool_call] Execution failed: {e}");
                    tx.send(Event::Error(e.to_string()).into()).await.ok();
                }
            }
        },
        1024,
    )
}

/// Performs a single call to the agent's tool via IPC (in the context of the `session`).
///
/// The session gives the call its identity (`sid` goes into the agent's request path) and its owner:
/// placeholders of the owner's secrets are replaced by the real values on the way to the agent,
/// and the result is masked back on the way to the model.
#[log()]
pub async fn handle_tool(
    client: Client,
    sock_path: String,
    agent_name: String,
    skill_name: String,
    tool_call: ToolCall,
    current_path: Option<PathBuf>,
    session: SharedSession,
    tx: Sender<Bytes>,
) -> Result<(String, String)> {
    // the session lock is held only to read the identity, never across the IPC call
    let user = UserState::get(session.lock().await.user_id);

    let func = tool_call.func;
    let tool_call_id = tool_call.id;
    // a call made by the model (not a direct CLI call): its errors must reach the model
    let by_model = !tool_call_id.is_empty();
    // secret-looking arguments never go to the logs or to the client
    let log_json = utils::redact_secret_args(&func.json_str).replace('\n', " ");

    let msg = format!(
        "Calling `{agent_name} agent -> {skill_name}.{}` tool: {log_json}",
        func.name
    );
    info!("{msg}");
    tx.send(Event::Thinking(msg).into()).await.ok();

    let request_path = format!("/skills/{skill_name}/call/{}", func.name);
    let payload = match func.parse_args::<JsonValue>() {
        // placeholders of secrets entered by the user are replaced by the real values only here,
        // on the way to the agent: the model never sees them
        Ok(mut payload) => {
            if let Some(user) = &user {
                user.resolve_secret_json(&mut payload);
            }
            payload
        }
        // invalid arguments are the model's mistake: tell it instead of aborting the whole skill
        Err(e) if by_model => {
            return Ok((
                tool_call_id,
                format!(
                    "Tool error: the arguments are not valid JSON ({e}). Call the tool again with valid JSON arguments."
                ),
            ));
        }
        Err(e) => return Err(e.into()),
    };
    let request_body = ToolQuery {
        current_path,
        payload,
    };
    let mut response = client
        .post(&request_path)
        .json(&request_body)
        .stream::<Event>(1024)
        .await;

    // error checking and auto-recovery of the agent if necessary
    if let Err(e) = &response {
        warn!("Agent `{agent_name}` didn't respond for tool call: {e}");
        tx.send(
            Event::Thinking(format!(
                "Agent `{agent_name}` didn't respond for tool call."
            ))
            .into(),
        )
        .await?;

        if let Some(agent) = Manager::get_agent(&agent_name).await {
            if agent.ensure().await.is_ok() {
                response = Client::ipc(&sock_path)
                    .post(&request_path)
                    .json(&request_body)
                    .stream::<Event>(1024)
                    .await;
            }
        } else {
            error!("Agent `{agent_name}` is unavailable for now.");
            return Err(
                Error::Custom(format!("Agent `{agent_name}` is unavailable for now.")).into(),
            );
        }
    }

    let mut stream = match response {
        Ok(res) => res,
        Err(e) => {
            return Err(Error::Custom(format!(
                "Agent `{agent_name}` crashed and failed to recover: {e}"
            ))
            .into());
        }
    };

    let mut full_text = str!();
    let mut errors: Vec<String> = vec![];

    while let Some(event) = tokio::select! {
        _ = tx.closed() => return Err(Error::ConnectionClosed.into()),
        res = stream.recv() => res,
    } {
        match event? {
            Event::Answer(text) => full_text.push_str(&text),
            Event::Finish => {}
            Event::Dialog(d_event) => {
                let d_event_id = d_event.get_id().to_string();
                let mut callback = Callback::register(&d_event_id);
                tx.send(Event::Dialog(d_event).into()).await?;

                let response = tokio::select! {
                    _ = tx.closed() => return Err(Error::ConnectionClosed.into()),
                    res = callback.recv::<JsonValue>(crate::tools::DIALOG_TIMEOUT) => res?,
                };

                if let Some(value) = response {
                    let client = Client::ipc(&sock_path);
                    let _ = client
                        .post(&format!("/callback/{d_event_id}"))
                        .json(&value)
                        .send()
                        .await
                        .map_err(|e| {
                            Error::Custom(format!(
                                "Failed to send callback to `{agent_name}` agent: {e}"
                            ))
                        })?;
                }
            }
            // the model must see the agent's errors to fix the call; the user gets a status line
            Event::Error(err) if by_model => {
                let _ = tx
                    .send(Event::Thinking(format!("Tool error: {err}")).into())
                    .await;
                errors.push(err);
            }
            event => {
                let _ = tx.send(event.into()).await;
            }
        }
    }

    if !errors.is_empty() {
        if !full_text.trim().is_empty() {
            full_text.push('\n');
        }
        full_text.push_str(&format!(
            "Tool error: {}\nCheck the arguments and call the tool again, or report that it cannot be done.",
            errors.join("; ")
        ));
    } else if by_model && full_text.trim().is_empty() {
        // an empty tool result confuses some providers and the model alike
        full_text = "Tool finished without output.".into();
    }

    // a tool could echo a secret back: hide it from the model
    let full_text = match &user {
        Some(user) => user.mask_secrets(&full_text),
        None => full_text,
    };
    Ok((tool_call_id, full_text))
}
