//! Kernel API for sessions: metadata, init and finish, rename, clear, compact, remove, clone,
//! session notes and session rules.

use crate::{prelude::*, user::Session};

use osy_share::{CompactQuery, NoteQuery, PromptData, RenameQuery, SessionId, SessionInfo};

/// Returns the active session or early-returns an error response.
macro_rules! session {
    ($sid:expr) => {
        match Session::require(&$sid) {
            Ok(session) => session,
            Err(e) => {
                error!("{e}");
                return Response::error().text(e.to_string());
            }
        }
    };
}

/// API: Returns session metadata by ID.
#[log(sid = %sid)]
pub async fn handle_session_metadata(Paths(sid): Paths<SessionId>) -> Response {
    info!("Fetching metadata for session `{sid}`...");

    let session_shared = session!(sid);

    info!("Waiting for session lock...");
    let metadata = {
        let session = session_shared.lock().await;
        session.metadata.clone()
    };

    Response::ok().json(&metadata)
}

/// API: Initializes user session and returns its messages.
#[log(sid = %sid)]
pub async fn handle_session_init(
    Paths(sid): Paths<SessionId>,
    query: Json<SessionInfo>,
) -> Response {
    let session_info = query.0;
    info!("Handling session init/get...");

    // get active session, or initialize a new one
    let session_shared = match Session::get_or_init(sid, session_info).await {
        Ok(s) => s,
        Err(e) => {
            error!("Failed to init session {sid}: {e}");
            return Response::error().text(e.to_string());
        }
    };

    info!("Waiting for session lock...");
    let read_result = {
        let session = session_shared.lock().await;
        let res = session.read_messages().await;
        info!("Messages read. Releasing session lock...");
        res
    };

    match read_result {
        Ok(messages) => Response::ok().json(&messages),
        Err(e) => {
            error!("Failed to read messages for session {sid}: {e}");
            Response::error().text(e.to_string())
        }
    }
}

/// API: Finishes user session and flushes DB to prevent lock contention.
#[log(sid = %sid)]
pub async fn handle_session_finish(Paths(sid): Paths<SessionId>) -> Response {
    match Session::finish(&sid).await {
        Ok(_) => Response::ok().text("Session finished successfully"),
        Err(e) => {
            error!("Failed to finish session {sid}: {e}");
            Response::error().text(e.to_string())
        }
    }
}

/// API: Renames active user session.
#[log(sid = %sid)]
pub async fn handle_session_rename(
    Paths(sid): Paths<SessionId>,
    query: Json<RenameQuery>,
) -> Response {
    let RenameQuery { name } = query.0;
    info!("Renaming session `{sid}` to `{name}`...");

    let session_shared = session!(sid);

    info!("Waiting for session lock...");
    let rename_res = {
        let mut session = session_shared.lock().await;
        info!("Acquired session lock. Renaming session...");
        let res = session.rename(name).await;
        info!("Rename operation completed. Releasing session lock...");
        res
    };

    match rename_res {
        Ok(_) => {
            info!("Session `{sid}` renamed successfully.");
            Response::ok().text("Session renamed successfully")
        }
        Err(e) => {
            error!("Failed to rename session `{sid}`: {e}");
            Response::error().text(e.to_string())
        }
    }
}

/// API: Clears the session message history and the session notes.
#[log(sid = %sid)]
pub async fn handle_session_clear(Paths(sid): Paths<SessionId>) -> Response {
    if let Some(session_shared) = Session::get(&sid) {
        info!("Waiting for session lock...");
        let res = session_shared.lock().await.clear().await;

        if let Err(e) = res {
            error!("Failed to clear session {sid}: {e}");
            return Response::error().text(e.to_string());
        }
    } else {
        warn!("Attempted to clear non-existent session {sid}.");
    }

    Response::ok()
}

/// API: Deletes old messages and the session notes: only the last `keep` pairs stay.
#[log(sid = %sid)]
pub async fn handle_session_compact(
    Paths(sid): Paths<SessionId>,
    query: Json<CompactQuery>,
) -> Response {
    let CompactQuery { keep } = query.0;
    let keep = keep.unwrap_or(Config::get().execution.preserve_pairs);

    let session_shared = session!(sid);

    info!("Waiting for session lock...");
    let res = session_shared.lock().await.compact(keep).await;

    match res {
        Ok(result) => Response::ok().json(&result),
        Err(e) => {
            error!("Failed to compact session {sid}: {e}");
            Response::error().text(e.to_string())
        }
    }
}

/// API: Completely removes user session from memory and disk.
#[log(sid = %sid)]
pub async fn handle_session_remove(Paths(sid): Paths<SessionId>) -> Response {
    info!("Initiating full removal for session `{sid}`...");

    match Session::remove(&sid).await {
        Ok(_) => {
            info!("Session `{sid}` removed successfully.");
            Response::ok().text("Session removed successfully")
        }
        Err(e) => {
            error!("Failed to remove session `{sid}`: {e}");
            Response::error().text(e.to_string())
        }
    }
}

/// Clones user session and returns a new ID.
#[log(sid = %sid)]
pub async fn handle_session_clone(Paths(sid): Paths<SessionId>) -> Response {
    if let Some(session_shared) = Session::get(&sid) {
        info!("Waiting for session lock...");
        let clone_res = {
            let session = session_shared.lock().await;
            let res = session.duplicate().await;
            info!("Duplicate complete. Releasing lock...");
            res
        };

        match clone_res {
            Ok(new_sid) => Response::ok().json(&json!({ "id": new_sid })),
            Err(e) => {
                let msg = format!("Failed to clone session: {e}");
                error!("{msg}");
                Response::error().text(msg)
            }
        }
    } else {
        let msg = format!("Session `{sid}` is not defined");
        error!("{msg}");
        Response::error().text(msg)
    }
}

// --- SESSION NOTES HANDLERS (the state of the session, visible and editable by the user) ---

/// API: Lists the notes of the session.
#[log(sid = %sid)]
pub async fn handle_session_notes_list(Paths(sid): Paths<SessionId>) -> Response {
    let session_shared = session!(sid);

    let notes_res = {
        let session = session_shared.lock().await;
        session.load_notes().await
    };

    match notes_res {
        Ok(notes) => Response::ok().json(&notes.items),
        Err(e) => {
            error!("Failed to list notes for session {sid}: {e}");
            Response::error().text(e.to_string())
        }
    }
}

/// API: Removes one note by ID. The user may remove pinned notes.
#[log(sid = %sid)]
pub async fn handle_session_notes_remove(
    Paths(sid): Paths<SessionId>,
    query: Json<NoteQuery>,
) -> Response {
    let NoteQuery { id } = query.0;
    let session_shared = session!(sid);

    let remove_res = {
        let session = session_shared.lock().await;
        session.remove_note(id).await
    };

    match remove_res {
        Ok(true) => Response::ok().text("Note removed successfully"),
        Ok(false) => Response::error().text(format!("Note `{id}` not found")),
        Err(e) => {
            error!("Failed to remove note {id} for session {sid}: {e}");
            Response::error().text(e.to_string())
        }
    }
}

/// API: Pins a note: the memory step cannot drop it.
#[log(sid = %sid)]
pub async fn handle_session_notes_pin(
    Paths(sid): Paths<SessionId>,
    query: Json<NoteQuery>,
) -> Response {
    set_note_pin(sid, query.0.id, true).await
}

/// API: Unpins a note.
#[log(sid = %sid)]
pub async fn handle_session_notes_unpin(
    Paths(sid): Paths<SessionId>,
    query: Json<NoteQuery>,
) -> Response {
    set_note_pin(sid, query.0.id, false).await
}

/// API: Removes all notes of the session.
#[log(sid = %sid)]
pub async fn handle_session_notes_clear(Paths(sid): Paths<SessionId>) -> Response {
    let session_shared = session!(sid);

    let clear_res = {
        let session = session_shared.lock().await;
        session.clear_notes().await
    };

    match clear_res {
        Ok(_) => Response::ok().text("Notes cleared successfully"),
        Err(e) => {
            error!("Failed to clear notes for session {sid}: {e}");
            Response::error().text(e.to_string())
        }
    }
}

// --- SESSION RULES HANDLERS (`/rules`: an extra prompt that works inside one session) ---

/// API: Returns the rules of the session (empty text = none).
#[log(sid = %sid)]
pub async fn handle_session_rules_get(Paths(sid): Paths<SessionId>) -> Response {
    let session_shared = session!(sid);

    let res = {
        let session = session_shared.lock().await;
        session.load_rules().await
    };

    match res {
        Ok(text) => Response::ok().json(&PromptData { text }),
        Err(e) => {
            error!("Failed to load rules for session {sid}: {e}");
            Response::error().text(e.to_string())
        }
    }
}

/// API: Saves the rules of the session (empty text removes them). They are added to every request.
#[log(sid = %sid)]
pub async fn handle_session_rules_set(
    Paths(sid): Paths<SessionId>,
    query: Json<PromptData>,
) -> Response {
    let PromptData { text } = query.0;
    let session_shared = session!(sid);

    let res = {
        let session = session_shared.lock().await;
        session.save_rules(&text).await
    };

    match res {
        Ok(_) if text.trim().is_empty() => Response::ok().text("Session rules removed"),
        Ok(_) => Response::ok().text("Session rules saved"),
        Err(e) => {
            error!("Failed to save rules for session {sid}: {e}");
            Response::error().text(e.to_string())
        }
    }
}

/// Pins or unpins a note and builds the response.
async fn set_note_pin(sid: SessionId, id: u16, pinned: bool) -> Response {
    let session_shared = session!(sid);

    let res = {
        let session = session_shared.lock().await;
        session.pin_note(id, pinned).await
    };

    match res {
        Ok(true) if pinned => Response::ok().text(format!("Note `{id}` pinned: it cannot be dropped automatically.")),
        Ok(true) => Response::ok().text(format!("Note `{id}` unpinned.")),
        Ok(false) => Response::error().text(format!("Note `{id}` not found")),
        Err(e) => Response::error().text(e.to_string()),
    }
}
