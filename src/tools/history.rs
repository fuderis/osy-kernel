//! `read_history`: the full original text of one turn from the dialog map.
//!
//! Only the orchestrator has this tool.

use crate::{prelude::*, user::Session};

use anylm::Schema;
use osy_share::SessionId;

/// Name of the tool as the model sees it.
pub const NAME: &str = "read_history";
/// Description of the tool as the model sees it.
pub const DESCRIPTION: &str = "Reads the full original message pair of a past turn: when the dialog map lacks the exact wording or parameters.";

#[derive(Deserialize, Schema)]
pub struct ReadHistoryAction {
    /// Turn index from the dialog map.
    pub index: usize,
}

/// `read_history`: reads a specific original `(User, Assistant)` pair by index from the session history.
pub async fn handle_read_history(
    tx: &Sender<Bytes>,
    sid: SessionId,
    action: ReadHistoryAction,
) -> String {
    let index = action.index;
    event!(Thinking("Reading history turn #{index}")).ok();

    match read(sid, index).await {
        Ok(text) => text,
        Err(e) => format!("Failed to read history: {e}"),
    }
}

async fn read(sid: SessionId, index: usize) -> Result<String> {
    let Some(session_arc) = Session::get(&sid) else {
        return Err(Error::UnknownSessionId(sid).into());
    };

    let pair = {
        let session_guard = session_arc.lock().await;
        if index >= session_guard.metadata.pairs_count {
            return Ok(format!(
                "Turn index {index} is out of range (total pairs: {}).",
                session_guard.metadata.pairs_count
            ));
        }

        session_guard.read_pair(index).await?
    };

    let Some((user_msg, assistant_msg)) = pair else {
        return Ok(format!("No messages found for turn index {index}."));
    };

    let user_text = user_msg.extract_texts().join("\n");
    let assistant_text = assistant_msg.extract_texts().join("\n");

    info!("Read history pair at index {index} for session `{sid}`");

    Ok(format!(
        "History — Turn #{index} (Session `{sid}`):\n\
         User:\n{user_text}\n\n\
         Assistant:\n{assistant_text}"
    ))
}
