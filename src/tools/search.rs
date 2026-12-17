//! `web_search`: a stub. The tool and its schema are final, so the model already learns to use it;
//! [`handle_web_search`] is the only place to replace when a real search backend appears.

use crate::{prelude::*, utils};

use anylm::Schema;

/// Name of the tool as the model sees it.
pub const NAME: &str = "web_search";
/// Description of the tool as the model sees it.
pub const DESCRIPTION: &str = "Searches the web (news, prices, versions, documentation).";

#[derive(Deserialize, Schema)]
pub struct WebSearchAction {
    /// A short search query (2-8 words). Keep names, versions and numbers.
    pub query: String,
}

/// `web_search`. **Stub**: finds nothing and says so, so the model does not retry.
pub async fn handle_web_search(tx: &Sender<Bytes>, action: WebSearchAction) -> String {
    let query = action.query.trim();
    if query.is_empty() {
        return "Tool error: `query` must not be empty.".to_owned();
    }

    event!(Thinking("Searching the web: {}", utils::preview(query, 60))).ok();

    format!(
        "web_search: 0 results for \"{query}\" (the search backend is not connected yet). \
         Do not retry: answer from your own knowledge and tell the user that web search is not available."
    )
}
