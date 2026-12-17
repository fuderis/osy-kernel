//! The session menu of `osy chat`: lists the user's sessions and returns the chosen one
//! (or none for a new session).

use crate::{prelude::*, utils};

use anylm::api::{Message, Messages, Role, Visibility};
use osy_share::{ListQuery, SessionId, SessionMetadata};
use rigging::{Stylize, style::Align, widgets::Confirm};

/// Interactive session selection from the list.
pub async fn select_session(
    client: &Client,
    base_url: &str,
    uid: u64,
) -> Result<Option<SessionId>> {
    let sessions_url = format!("{base_url}/users/{uid}/sessions");
    let sessions_query = ListQuery { count: None };

    let response = client
        .post(&sessions_url)
        .json(&sessions_query)
        .send()
        .await?;

    if let Ok(sessions) = response.json::<Vec<SessionMetadata>>().await {
        if !sessions.is_empty() {
            let mut items = Vec::with_capacity(sessions.len() + 1);
            items.push("New session".to_string());

            for s in &sessions {
                let label = if let Some(t) = &s.title {
                    format!("[{}] {t}", s.session_id)
                } else {
                    s.session_id.to_string()
                };
                items.push(label);
            }

            if let Some(selected_idx) = utils::select_widget("Select a session to connect:", items)
                .render()
                .await?
            {
                if selected_idx == 0 {
                    return Ok(Some(SessionId::new(uid)));
                }
                if let Some(selected) = sessions.get(selected_idx - 1) {
                    return Ok(Some(selected.session_id));
                }
            }

            // if user canceled (Esc / None) - take most recent session
            return Ok(sessions.first().map(|s| s.session_id));
        }
    }

    Ok(None)
}

/// Initializes user session.
pub async fn init_session(
    client: &Client,
    base_url: &str,
    sid: SessionId,
    ask_history: bool,
) -> Result<()> {
    // initialize session on backend and retrieve history payload
    let init_res = client
        .post(&format!("{base_url}/sessions/{sid}/init"))
        .json(&utils::session_info(sid))
        .send()
        .await;

    if let Ok(res) = init_res {
        if let Ok(history) = res.json::<Messages>().await {
            // filter messages: retain only public non-tool messages
            let valid_messages: Vec<&Message> = history
                .messages
                .iter()
                .filter(|msg| msg.visibility == Visibility::Public && !msg.role.is_tool())
                .collect();

            // load active UI color theme configurations
            let cfg = Config::get();
            let brand_color = cfg.theme.brand_color();
            let alt_color = cfg.theme.alt_color();

            // display information message
            let msg_count = valid_messages.len();
            let info_text = format!(
                "Session {} initialized with {} message(s).",
                sid.to_string().with(brand_color),
                msg_count.to_string().with(brand_color)
            );

            utils::text_widget("")
                .handler(move |mut ctx| async move {
                    *ctx.state = info_text;
                    ctx.finish();
                })
                .render()
                .await?;

            let show_history = if ask_history && msg_count > 0 {
                utils::confirm_widget("Show conversation history?")
                    .default(Confirm::Yes)
                    .render()
                    .await?
                    .map(|r| !matches!(r, Confirm::No))
                    .unwrap_or(false)
            } else {
                false
            };

            if show_history {
                for msg in valid_messages {
                    let is_user = msg.role == Role::User;
                    let border_c = if is_user { alt_color } else { brand_color };
                    let msg_text = msg.extract_texts().concat();
                    let timestamp = if let Some(dt) = msg.timestamp {
                        format!(" {} ", dt.format("%a %I:%M %p").to_string())
                            .with(brand_color)
                            .to_string()
                    } else {
                        str!(" -:- ")
                    };

                    utils::text_widget("")
                        .title(timestamp, Align::TopLeft)
                        .border_color(border_c)
                        .margin_bottom(if is_user { 0 } else { 1 })
                        .handler(move |mut ctx| async move {
                            *ctx.state = msg_text;
                            ctx.finish();
                        })
                        .render()
                        .await?;
                }
            }
        }
    }

    Ok(())
}
