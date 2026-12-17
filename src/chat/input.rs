//! The input loop of the chat (CLI): reads the user's message, runs the slash commands
//! (`/notes`, `/rules`, `/facts`, `/prompt`, `/compact`, `/clone`...) against the kernel API
//! and returns the text of a query.

use crate::{
    prelude::*,
    user::{SessionNote, UserFact},
    utils,
};

use osy_share::{
    CompactQuery, CompactResult, FactProbe, ListQuery, NoteQuery, PromptData, RemoveQuery,
    RenameQuery, SearchQuery, SessionId, SetQuery,
};
use rigging::{Stylize, style::Align};

#[derive(Deserialize)]
struct CloneResponse {
    id: SessionId,
}

/// Renders CLI input widget.
pub async fn render_input(
    client: &Client,
    base_url: String,
    session_id: &State<SessionId>,
) -> Result<String> {
    loop {
        let cfg = Config::get();
        let brand_color = cfg.theme.brand_color();
        let alt_color = cfg.theme.alt_color();
        let base_url = base_url.clone();

        // capture multiline user input from interactive terminal widget
        let Some(user_query) = utils::input_widget()
            .placeholder("Enter instructions...".with(alt_color))
            .title(" Prompt ".bold().with(brand_color), Align::TopLeft)
            .title(
                format!(" {} ", cfg.llm.completions.model)
                    .bold()
                    .with(brand_color),
                Align::BottomLeft,
            )
            .title(
                " [Alt+Enter] Submit ".bold().with(alt_color),
                Align::BottomRight,
            )
            .use_buffer(0, Some(100))
            .max_height(utils::INPUT_MAX_HEIGHT)
            .multiline(true)
            .render()
            .await?
        else {
            continue;
        };

        let trimmed = user_query.trim();
        if trimmed.is_empty() {
            continue;
        }

        // evaluate and dispatch slash command instructions
        if trimmed.starts_with('/') {
            let args: Vec<&str> = trimmed.split_whitespace().collect();
            let raw_cmd = args[0].trim_start_matches('/').to_lowercase();

            let clean_args: Vec<&str> = args[1..].to_vec();

            // normalize command/sub-command and separate payload
            let (cmd, sub_cmd, payload) = match raw_cmd.as_str() {
                "remember" => ("facts".to_string(), "set".to_string(), clean_args.join(" ")),
                "forget" => (
                    "facts".to_string(),
                    "remove".to_string(),
                    clean_args.join(" "),
                ),
                "pin" => ("notes".to_string(), "pin".to_string(), clean_args.join(" ")),
                "unpin" => (
                    "notes".to_string(),
                    "unpin".to_string(),
                    clean_args.join(" "),
                ),
                _ => {
                    let sub = clean_args
                        .first()
                        .map(|s| s.to_lowercase())
                        .unwrap_or_default();
                    let p = if clean_args.len() > 1 {
                        clean_args[1..].join(" ")
                    } else {
                        String::new()
                    };
                    (raw_cmd, sub, p)
                }
            };

            // payload for single commands
            let top_payload = clean_args.join(" ");

            let sid = session_id.lock().await.clone();

            match cmd.as_str() {
                "exit" | "quit" => return Err("exit".into()),

                "help" => {
                    let cmds = [
                        ("help", "Show this help message."),
                        ("new", "Start a new clear session."),
                        (
                            "clear",
                            "Clear chat history and the session notes.",
                        ),
                        (
                            "compact [n]",
                            "Delete old messages and the session notes, keep the last n pairs (default: preserve_pairs).",
                        ),
                        ("clone", "Clone the current session."),
                        ("rename <name>", "Rename current session."),
                        ("remove", "Remove/delete current session."),
                        (
                            "prompt",
                            "Edit your custom prompt (sent with every request).",
                        ),
                        ("prompt show", "Show your custom prompt."),
                        ("prompt clear", "Clear your custom prompt."),
                        (
                            "rules",
                            "Edit the rules of this session (an extra prompt, this session only).",
                        ),
                        ("rules show", "Show the rules of this session."),
                        ("rules clear", "Clear the rules of this session."),
                        ("facts list [count]", "List stored facts."),
                        ("facts add <fact>", "Save a new fact (alias: /remember)."),
                        ("facts search <query>", "Search stored facts."),
                        (
                            "facts probe <query>",
                            "Search with scores (tune thresholds).",
                        ),
                        ("facts reindex", "Re-embed all facts (after model change)."),
                        ("facts remove <id>", "Remove fact by ID (alias: /forget)."),
                        ("facts clear", "Purge all facts."),
                        ("notes list", "Show the notes of this session."),
                        (
                            "notes pin <id>",
                            "Pin a note (it is never dropped automatically).",
                        ),
                        ("notes unpin <id>", "Unpin a note."),
                        ("notes remove <id>", "Remove a note (pinned too)."),
                        ("notes promote <id>", "Turn a note into a long-term fact."),
                        ("notes clear", "Clear the session notes."),
                        ("exit", "Exit the application."),
                    ];

                    let max_len = cmds.iter().map(|(c, _)| c.len()).max().unwrap_or(0) + 2;
                    let formatted_cmds: Vec<String> = cmds
                        .into_iter()
                        .map(|(c, desc)| {
                            format!(
                                "  {}{}{}",
                                "/".with(alt_color),
                                format!("{:<width$}", c, width = max_len).with(alt_color),
                                desc,
                            )
                        })
                        .collect();

                    let help_text = format!(
                        "{}\n{}",
                        "Available Commands:".bold().with(brand_color),
                        formatted_cmds
                            .join("\n")
                            .replace('<', "&lt;")
                            .replace('>', "&gt;")
                    );

                    render_msg(help_text).await?;
                    continue;
                }

                // memory facts
                "facts" | "fact" => match sub_cmd.as_str() {
                    "list" => {
                        let count = payload.parse::<usize>().ok().or(Some(20));
                        let endpoint = format!("{base_url}/users/{}/facts/list", sid.user_id);

                        let content =
                            match send_post(client, &endpoint, Some(&ListQuery { count })).await {
                                Ok(res) => match res.json::<Vec<UserFact>>().await {
                                    Ok(facts) if facts.is_empty() => {
                                        "No stored facts found.".to_string()
                                    }
                                    Ok(facts) => format!(
                                        "Stored facts:\n{}",
                                        facts
                                            .iter()
                                            .map(|f| format!("* [`{}`] {}", f.id, f.text))
                                            .collect::<Vec<_>>()
                                            .join("\n")
                                    ),
                                    Err(e) => format!("Failed to parse JSON response: {e}"),
                                },
                                Err(err) => err,
                            };

                        render_msg(content).await?;
                        continue;
                    }

                    "set" | "add" => {
                        if payload.is_empty() {
                            render_msg("Usage: /facts set <text>").await?;
                            continue;
                        }
                        let endpoint = format!("{base_url}/users/{}/facts/set", sid.user_id);
                        let query = SetQuery {
                            id: None,
                            text: payload.clone(),
                        };

                        let msg = match send_post(client, &endpoint, Some(&query)).await {
                            Ok(res) => match res.json::<UserFact>().await {
                                Ok(fact) => format!(
                                    "Saved to global memory: [{}] {}",
                                    fact.id,
                                    utils::truncate_str(&fact.text, 40)
                                ),
                                Err(_) => {
                                    format!(
                                        "Saved to global memory: {}",
                                        utils::truncate_str(&payload, 40)
                                    )
                                }
                            },
                            Err(err) => err,
                        };

                        render_msg(msg).await?;
                        continue;
                    }

                    "remove" | "delete" => {
                        let fact_id: u64 = match payload.trim().parse() {
                            Ok(id) => id,
                            Err(_) => {
                                render_msg("Usage: /facts remove <id> (numeric u64 ID required)")
                                    .await?;
                                continue;
                            }
                        };
                        let endpoint = format!("{base_url}/users/{}/facts/remove", sid.user_id);

                        let msg =
                            match send_post(client, &endpoint, Some(&RemoveQuery { id: fact_id }))
                                .await
                            {
                                Ok(_) => format!("Removed fact `{fact_id}`."),
                                Err(err) => err,
                            };

                        render_msg(msg).await?;
                        continue;
                    }

                    "search" | "find" => {
                        if payload.is_empty() {
                            render_msg("Usage: /facts search <query>").await?;
                            continue;
                        }
                        let endpoint = format!("{base_url}/users/{}/facts/search", sid.user_id);
                        let query = SearchQuery {
                            query: payload,
                            limit: None,
                        };

                        let content = match send_post(client, &endpoint, Some(&query)).await {
                            Ok(res) => {
                                let body = res.text().await.unwrap_or_default();
                                if let Ok(facts) = json::from_str::<Vec<UserFact>>(&body) {
                                    if facts.is_empty() {
                                        "No matching facts found.".to_string()
                                    } else {
                                        format!(
                                            "Found facts:\n{}",
                                            facts
                                                .iter()
                                                .map(|f| format!("* [`{}`]: {}", f.id, f.text))
                                                .collect::<Vec<_>>()
                                                .join("\n")
                                        )
                                    }
                                } else if let Ok(facts) = json::from_str::<Vec<String>>(&body) {
                                    if facts.is_empty() {
                                        "No matching facts found.".to_string()
                                    } else {
                                        format!(
                                            "Found facts:\n{}",
                                            facts
                                                .iter()
                                                .map(|f| format!("* [`{f}`]"))
                                                .collect::<Vec<_>>()
                                                .join("\n")
                                        )
                                    }
                                } else {
                                    format!("Failed to parse JSON response: {body}")
                                }
                            }
                            Err(err) => err,
                        };

                        render_msg(content).await?;
                        continue;
                    }

                    "probe" => {
                        if payload.is_empty() {
                            render_msg("Usage: /facts probe <query>").await?;
                            continue;
                        }
                        let endpoint = format!("{base_url}/users/{}/facts/probe", sid.user_id);
                        let query = SearchQuery {
                            query: payload,
                            limit: Some(10),
                        };

                        let content = match send_post(client, &endpoint, Some(&query)).await {
                            Ok(res) => match res.json::<Vec<FactProbe>>().await {
                                Ok(hits) if hits.is_empty() => "Nothing found.".to_string(),
                                Ok(hits) => format!(
                                    "Hits (no thresholds; sim = cosine, lex = word match):\n{}",
                                    hits.iter()
                                        .map(|h| format!(
                                            "* score {:.2} | sim {} | lex {:.2} | [`{}`] {}",
                                            h.score,
                                            h.similarity
                                                .map(|s| format!("{s:.2}"))
                                                .unwrap_or_else(|| "-".into()),
                                            h.lexical,
                                            h.id,
                                            h.text
                                        ))
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                ),
                                Err(e) => format!("Failed to parse JSON response: {e}"),
                            },
                            Err(err) => err,
                        };

                        render_msg(content).await?;
                        continue;
                    }

                    "reindex" => {
                        let endpoint = format!("{base_url}/users/{}/facts/reindex", sid.user_id);
                        let msg = match send_post::<()>(client, &endpoint, None).await {
                            Ok(res) => res.text().await.unwrap_or_default(),
                            Err(err) => err,
                        };

                        render_msg(msg).await?;
                        continue;
                    }

                    "clear" | "clean" => {
                        let endpoint = format!("{base_url}/users/{}/facts/clear", sid.user_id);
                        let msg = match send_post::<()>(client, &endpoint, None).await {
                            Ok(_) => "All global facts cleared.".to_string(),
                            Err(err) => err,
                        };

                        render_msg(msg).await?;
                        continue;
                    }

                    _ => {
                        render_msg(
                            "Unknown facts subcommand. Available: list, add, remove, search, probe, reindex, clear",
                        )
                        .await?;
                        continue;
                    }
                },

                // the notes of the session (written by the memory step; the user sees and edits everything)
                "notes" | "note" => {
                    let prefix = format!("{base_url}/sessions/{sid}/notes");
                    let list_url = format!("{prefix}/list");

                    let msg = match sub_cmd.as_str() {
                        "list" | "" => match send_post::<()>(client, &list_url, None).await {
                            Ok(res) => match res.json::<Vec<SessionNote>>().await {
                                Ok(notes) if notes.is_empty() => "No stored notes found.".to_string(),
                                Ok(notes) => {
                                    let mut out = String::from("Session notes:\n");
                                    for n in &notes {
                                        let pin = if n.pinned { "`[pinned]` " } else { "" };
                                        out.push_str(&format!("* [`{}`] {pin}{}\n", n.id, n.text));
                                    }
                                    out
                                }
                                Err(e) => format!("Failed to parse JSON response: {e}"),
                            },
                            Err(err) => err,
                        },

                        "pin" | "unpin" | "remove" | "delete" => {
                            let Ok(id) = payload.trim().parse::<u16>() else {
                                render_msg(format!("Usage: /notes {sub_cmd} <id>")).await?;
                                continue;
                            };

                            let action = match sub_cmd.as_str() {
                                "pin" => "pin",
                                "unpin" => "unpin",
                                _ => "remove",
                            };
                            let endpoint = format!("{prefix}/{action}");

                            match send_post(client, &endpoint, Some(&NoteQuery { id })).await {
                                Ok(res) => match action {
                                    "remove" => format!("Removed note `{id}`."),
                                    _ => res.text().await.unwrap_or_default(),
                                },
                                Err(err) => err,
                            }
                        }

                        // note -> long-term fact (and the note is removed)
                        "promote" => match payload.trim().parse::<u16>() {
                            Ok(note_id) => {
                                let notes = match send_post::<()>(client, &list_url, None).await {
                                    Ok(res) => res.json::<Vec<SessionNote>>().await.unwrap_or_default(),
                                    Err(err) => {
                                        render_msg(err).await?;
                                        continue;
                                    }
                                };

                                match notes.into_iter().find(|n| n.id == note_id) {
                                    None => format!("Note `{note_id}` not found."),
                                    Some(note) => {
                                        let fact_url =
                                            format!("{base_url}/users/{}/facts/set", sid.user_id);
                                        let query = SetQuery {
                                            id: None,
                                            text: note.text.clone(),
                                        };

                                        match send_post(client, &fact_url, Some(&query)).await {
                                            Ok(_) => {
                                                let _ = send_post(
                                                    client,
                                                    &format!("{prefix}/remove"),
                                                    Some(&NoteQuery { id: note_id }),
                                                )
                                                .await;
                                                format!(
                                                    "Note `{note_id}` saved as a fact: {}",
                                                    utils::truncate_str(&note.text, 40)
                                                )
                                            }
                                            Err(err) => err,
                                        }
                                    }
                                }
                            }
                            Err(_) => "Usage: /notes promote <id>".to_string(),
                        },

                        "clear" | "clean" => {
                            match send_post::<()>(client, &format!("{prefix}/clear"), None).await {
                                Ok(_) => "Session notes cleared.".to_string(),
                                Err(err) => err,
                            }
                        }

                        _ => "Unknown notes subcommand. Available: list, pin, unpin, remove, promote, clear"
                            .to_string(),
                    };

                    render_msg(msg).await?;
                    continue;
                }

                // the user's custom prompt: stored in the database, added to every request
                "prompt" => {
                    let get_url = format!("{base_url}/users/{}/prompt/get", sid.user_id);
                    let set_url = format!("{base_url}/users/{}/prompt/set", sid.user_id);

                    let current = async {
                        match send_post::<()>(client, &get_url, None).await {
                            Ok(res) => res
                                .json::<PromptData>()
                                .await
                                .map(|p| p.text)
                                .map_err(|e| format!("Failed to parse JSON response: {e}")),
                            Err(err) => Err(err),
                        }
                    };

                    let msg = match sub_cmd.as_str() {
                        "show" => match current.await {
                            Ok(text) if text.trim().is_empty() => {
                                "No custom prompt. Use /prompt to write one.".to_string()
                            }
                            Ok(text) => format!("Custom prompt:\n{text}"),
                            Err(err) => err,
                        },

                        "clear" | "clean" | "remove" => {
                            match send_post(client, &set_url, Some(&PromptData::default())).await {
                                Ok(_) => "Custom prompt removed.".to_string(),
                                Err(err) => err,
                            }
                        }

                        // the editor, pre-filled with the current prompt
                        "" | "edit" => {
                            let current = match current.await {
                                Ok(text) => text,
                                Err(err) => {
                                    render_msg(err).await?;
                                    continue;
                                }
                            };

                            let edited = utils::input_widget()
                                .title(" Custom prompt ".bold().with(brand_color), Align::TopLeft)
                                .title(
                                    " [Alt+Enter] Save | [Esc] Cancel "
                                        .bold()
                                        .with(alt_color),
                                    Align::BottomRight,
                                )
                                .max_height(utils::INPUT_MAX_HEIGHT)
                                .multiline(true)
                                .value(current)
                                .render()
                                .await?;

                            match edited {
                                None => "Cancelled: the prompt is unchanged.".to_string(),
                                Some(text) => {
                                    let query = PromptData { text };
                                    match send_post(client, &set_url, Some(&query)).await {
                                        Ok(_) if query.text.trim().is_empty() => {
                                            "Custom prompt removed.".to_string()
                                        }
                                        Ok(_) => "Custom prompt saved.".to_string(),
                                        Err(err) => err,
                                    }
                                }
                            }
                        }

                        _ => "Unknown prompt subcommand. Available: show, set, clear (or none to edit)"
                            .to_string(),
                    };

                    render_msg(msg).await?;
                    continue;
                }

                // the rules of this session: an extra prompt that works only inside the session (`/prompt` is the user's own, for all sessions)
                "rules" => {
                    let get_url = format!("{base_url}/sessions/{sid}/rules/get");
                    let set_url = format!("{base_url}/sessions/{sid}/rules/set");

                    let current = async {
                        match send_post::<()>(client, &get_url, None).await {
                            Ok(res) => res
                                .json::<PromptData>()
                                .await
                                .map(|p| p.text)
                                .map_err(|e| format!("Failed to parse JSON response: {e}")),
                            Err(err) => Err(err),
                        }
                    };

                    let msg = match sub_cmd.as_str() {
                        "show" => match current.await {
                            Ok(text) if text.trim().is_empty() => {
                                "No session rules. Use /rules to write them.".to_string()
                            }
                            Ok(text) => format!("Session rules:\n{text}"),
                            Err(err) => err,
                        },

                        "clear" | "clean" | "remove" => {
                            match send_post(client, &set_url, Some(&PromptData::default())).await {
                                Ok(_) => "Session rules removed.".to_string(),
                                Err(err) => err,
                            }
                        }

                        // the editor, pre-filled with the current prompt
                        "" | "edit" => {
                            let current = match current.await {
                                Ok(text) => text,
                                Err(err) => {
                                    render_msg(err).await?;
                                    continue;
                                }
                            };

                            let edited = utils::input_widget()
                                .title(" Session rules ".bold().with(brand_color), Align::TopLeft)
                                .title(
                                    " [Alt+Enter] Save | [Esc] Cancel "
                                        .bold()
                                        .with(alt_color),
                                    Align::BottomRight,
                                )
                                .max_height(utils::INPUT_MAX_HEIGHT)
                                .multiline(true)
                                .value(current)
                                .render()
                                .await?;

                            match edited {
                                None => "Cancelled: the rules are unchanged.".to_string(),
                                Some(text) => {
                                    let query = PromptData { text };
                                    match send_post(client, &set_url, Some(&query)).await {
                                        Ok(_) if query.text.trim().is_empty() => {
                                            "Session rules removed.".to_string()
                                        }
                                        Ok(_) => "Session rules saved.".to_string(),
                                        Err(err) => err,
                                    }
                                }
                            }
                        }

                        _ => "Unknown rules subcommand. Available: show, clear (or none to edit)"
                            .to_string(),
                    };

                    render_msg(msg).await?;
                    continue;
                }

                "new" => {
                    let new_sid = SessionId::new(sid.user_id);
                    *session_id.lock().await = new_sid.clone();

                    let endpoint = format!("{base_url}/sessions/{new_sid}/init");
                    let msg = match send_post(
                        client,
                        &endpoint,
                        Some(&utils::session_info(new_sid.clone())),
                    )
                    .await
                    {
                        Ok(_) => format!("Started new session: `{new_sid}`."),
                        Err(err) => err,
                    };

                    render_msg(msg).await?;
                    continue;
                }

                "clone" | "duplicate" => {
                    let old_sid = session_id.lock().await.clone();
                    let endpoint = format!("{base_url}/sessions/{old_sid}/clone");

                    let msg = match send_post::<()>(client, &endpoint, None).await {
                        Ok(res) => match res.json::<CloneResponse>().await {
                            Ok(payload) => {
                                let new_sid = payload.id;
                                *session_id.lock().await = new_sid.clone();

                                let _ = send_post::<()>(
                                    client,
                                    &format!("{base_url}/sessions/{old_sid}/finish"),
                                    None,
                                )
                                .await;

                                format!("Cloned current context into new session: `{new_sid}`.")
                            }
                            Err(e) => format!("Failed to parse clone response JSON: {e}"),
                        },
                        Err(err) => err,
                    };

                    render_msg(msg).await?;
                    continue;
                }

                "rename" => {
                    if top_payload.is_empty() {
                        render_msg("Usage: /rename <new_name>").await?;
                        continue;
                    }

                    let endpoint = format!("{base_url}/sessions/{sid}/rename");
                    let query = RenameQuery {
                        name: top_payload.clone(),
                    };

                    let msg = match send_post(client, &endpoint, Some(&query)).await {
                        Ok(_) => format!("Session renamed to `{top_payload}`."),
                        Err(err) => err,
                    };

                    render_msg(msg).await?;
                    continue;
                }

                "remove" | "delete" => {
                    let endpoint = format!("{base_url}/sessions/{sid}/remove");

                    let msg = match send_post::<()>(client, &endpoint, None).await {
                        Ok(_) => format!("Session `{sid}` removed successfully."),
                        Err(err) => err,
                    };

                    render_msg(msg).await?;
                    return Err("exit".into());
                }

                "clear" | "clean" => {
                    let endpoint = format!("{base_url}/sessions/{sid}/clear");

                    let msg = match send_post::<()>(client, &endpoint, None).await {
                        Ok(_) => "History and session notes cleared.".to_string(),
                        Err(err) => err,
                    };

                    render_msg(msg).await?;
                    continue;
                }

                // deletes old messages and the session notes, the last pairs stay
                "compact" => {
                    let keep = match clean_args.first() {
                        None => None,
                        Some(arg) => match arg.parse::<usize>() {
                            Ok(n) => Some(n),
                            Err(_) => {
                                render_msg("Usage: /compact [pairs]").await?;
                                continue;
                            }
                        },
                    };
                    let endpoint = format!("{base_url}/sessions/{sid}/compact");

                    let msg = match send_post(client, &endpoint, Some(&CompactQuery { keep })).await
                    {
                        Ok(res) => match res.json::<CompactResult>().await {
                            Ok(r) => format!(
                                "Compacted: {} old pair(s) deleted, the last {} kept, session notes cleared.",
                                r.removed, r.kept
                            ),
                            Err(e) => format!("Failed to parse JSON response: {e}"),
                        },
                        Err(err) => err,
                    };

                    render_msg(msg).await?;
                    continue;
                }

                cmd => {
                    render_msg(format!(
                        "Unknown command `{cmd}`. Print `/help` to see available commands list."
                    ))
                    .await?;
                    continue;
                }
            }
        }

        return Ok(trimmed.to_string());
    }
}

/// Renders a message in the interactive text widget.
async fn render_msg(msg: impl Into<String>) -> Result<()> {
    let msg = msg.into();
    utils::text_widget("")
        .handler(move |mut ctx| async move {
            *ctx.state = msg;
            ctx.finish();
        })
        .render()
        .await?;

    Ok(())
}

/// Generic helper to perform POST requests and handle HTTP/network errors consistently.
async fn send_post<T: serde::Serialize>(
    client: &Client,
    url: &str,
    json: Option<&T>,
) -> StdResult<pearce::ClientResponse, String> {
    let mut req = client.post(url);
    if let Some(body) = json {
        req = req.json(body);
    }
    match req.send().await {
        Ok(res) => {
            let status = res.status();
            if status.is_success() {
                Ok(res)
            } else {
                let err_body = res.text().await.unwrap_or_default();
                if err_body.trim().is_empty() {
                    Err(format!("Server returned status code: {status}"))
                } else {
                    Err(format!("Error [{status}]: {err_body}"))
                }
            }
        }
        Err(e) => Err(format!("Network/Transport error: {e}")),
    }
}
