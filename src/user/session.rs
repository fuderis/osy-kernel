//! `Session`: the state of one chat session (Sled): message pairs, notes, rules, dialog map,
//! label and the dialog map filter.

use super::{
    filter::{self, MapFilter},
    note::NotesOutcome,
    *,
};
use crate::prelude::*;

use anylm::{
    IntoSchema, Schema,
    api::{Message, Messages},
    completions::{Chunk, Completions},
};
use cistern::Storage;
use osy_share::{
    CompactResult, SESSION_RULES_MAX_CHARS, SessionId, SessionInfo, SessionMetadata,
};

pub type SharedSession = Arc<Mutex<Session>>;
pub type MessagePair = (Message, Message);

/// Session table key.
#[derive(Clone, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Key {
    /// Session metadata.
    Metadata,
    /// Original message pair (`User -> Assistant`) at turn index.
    Message(usize),
    /// The notes of the session (see `SessionNotes`).
    Notes,
    /// The user's rules of the session (`/rules`).
    Rules,
    /// Turns hidden from the dialog map (see `MapFilter`).
    MapFilter,
}

/// After how many exchanges the session gets an automatic label.
const LABEL_AFTER_PAIRS: usize = 2;
/// Longest automatic label (characters).
const LABEL_MAX_CHARS: usize = 60;

/// User session manager.
pub struct Session {
    /// Unique session identifier.
    pub id: SessionId,
    /// Session info and properties.
    pub info: SessionInfo,
    /// Key-Value storage for session metadata and history.
    pub kv_db: Arc<Storage>,
    /// User identifier.
    pub user_id: u64,
    /// Session metadata cached in-memory.
    pub metadata: SessionMetadata,
    /// Rendered dialog map lines (lazy cache: `(max_chars, lines)`, one line per turn pair).
    dialog_lines: Option<(usize, Vec<String>)>,
    /// An automatic label was already requested in this activation (a failed one is not retried).
    label_attempted: bool,
    /// Turns hidden from the dialog map by the automatic filter.
    map_filter: MapFilter,
    /// A filter run is in progress (the session lock is not held during the model call).
    filter_running: bool,
    /// Changes when the turn numbering changes (`clear`, `compact`): a running filter drops its result.
    filter_epoch: u32,
}

/// Input of one filter run (collected under the session lock, used without it).
struct FilterJob {
    epoch: u32,
    pairs_count: usize,
    /// `(index, rendered line)` of the turns the model judges.
    candidates: Vec<(usize, String)>,
}

impl Session {
    /// Returns active session from memory (two map lookups, no I/O).
    pub fn get(sid: &SessionId) -> Option<SharedSession> {
        UserState::get(sid.user_id as u64)?.session(sid)
    }

    /// Returns active session or `UnknownSessionId` error.
    pub fn require(sid: &SessionId) -> Result<SharedSession> {
        Self::get(sid).ok_or_else(|| Error::UnknownSessionId(*sid).into())
    }

    /// Returns active session or initializes it.
    pub async fn get_or_init(sid: SessionId, info: SessionInfo) -> Result<SharedSession> {
        match Self::get(&sid) {
            Some(session) => Ok(session),
            None => Self::init(sid, info).await,
        }
    }

    /// Reads user session from database and returns original history pairs flattened.
    #[log(sid = %sid)]
    pub async fn read(sid: SessionId) -> Result<(SharedSession, Arc<Mutex<Messages>>)> {
        info!("[Session] Reading user session `{sid}`...");

        let session = Self::require(&sid)?;
        let db_messages = session.lock().await.read_messages().await?;
        let messages = Arc::new(Mutex::new(Messages::from(db_messages)));

        Ok((session, messages))
    }

    /// Initializes user session (or returns the already active one).
    #[log(sid = %sid)]
    pub async fn init(sid: SessionId, info: SessionInfo) -> Result<SharedSession> {
        info!("[Session] Initializing session `{sid}`...");

        let uid = sid.user_id as u64;

        loop {
            let user = UserState::get_or_init(uid).await?;

            // concurrent initializations of the same user are serialized
            let _init_guard = user.init_lock.lock().await;
            if let Some(existing) = user.session(&sid) {
                return Ok(existing);
            }

            let user_base = path!("$share$/users/{uid}");
            let session_dir = user_base.join("sessions").join(sid.to_string());
            let kv_db = Arc::new(Storage::connect(session_dir).await?);

            let table_name = str!(sid);
            let table = kv_db.open_table(&table_name).await?;

            let metadata = match table.read(Key::Metadata).await? {
                Some(meta) => meta,
                None => {
                    let new_meta = SessionMetadata {
                        session_id: sid,
                        ..Default::default()
                    };
                    table.write(Key::Metadata, new_meta.clone()).await?;
                    table.flush().await?;
                    new_meta
                }
            };

            let map_filter = table
                .read::<_, MapFilter>(Key::MapFilter)
                .await?
                .unwrap_or_default();

            let this = Arc::new(Mutex::new(Self {
                id: sid,
                info: info.clone(),
                kv_db,
                user_id: uid,
                metadata,
                dialog_lines: None,
                label_attempted: false,
                map_filter,
                filter_running: false,
                filter_epoch: 0,
            }));

            user.sessions.insert(sid, this.clone());

            // the user state could have been evicted while we were initializing: retry on a fresh one
            if !user.is_live() {
                user.sessions.remove(&sid);
                continue;
            }

            user.update_metadata(|meta| {
                if !meta.sessions.contains(&sid) {
                    meta.sessions.push(sid);
                }
                meta.last_session = Some(sid);
            })
            .await?;

            info!("[Session] Session initialized successfully.");
            return Ok(this);
        }
    }

    /// Flushes unsaved session changes to database.
    async fn flush(&self) -> Result<()> {
        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;
        table.flush().await?;
        Ok(())
    }

    /// Finishes user session, flushes and cleans up memory.
    /// If session belongs to temporary user (uid == 0), completely purges it from disk.
    #[log(sid = %sid)]
    pub async fn finish(sid: &SessionId) -> Result<()> {
        info!("[Session] Initiating session completion `{sid}`...");

        let uid = sid.user_id as u64;

        // if this is a private user (uid == 0), erase it completely
        if uid == 0 {
            info!("[Session] Ephemeral user detected (uid=0). Purging session files.");
            return Self::remove(sid).await;
        }

        let Some(user) = UserState::get(uid) else {
            return Ok(());
        };

        // remove session from memory and flush unsaved changes to database
        let flushed = match user.sessions.remove(sid) {
            Some((_, session)) => session.lock().await.flush().await,
            None => Ok(()),
        };

        // if no more active sessions - clean up user's state from memory
        drop(user);
        UserState::evict_if_idle(uid);

        flushed?;
        info!("[Session] Session finished successfully.");

        Ok(())
    }

    /// Completely removes user session from memory AND disk.
    #[log(sid = %sid)]
    pub async fn remove(sid: &SessionId) -> Result<()> {
        info!("[Session] Initiating full session removal `{sid}`...");

        let uid = sid.user_id as u64;

        // delete session from user state and clear its ID from metadata
        let removed_session = match UserState::get_or_init(uid).await {
            Ok(user) => {
                let removed = user.sessions.remove(sid).map(|(_, s)| s);

                let res = user
                    .update_metadata(|meta| {
                        meta.sessions.retain(|s| s != sid);
                        if meta.last_session == Some(*sid) {
                            meta.last_session = meta.sessions.last().copied();
                        }
                    })
                    .await;
                if let Err(e) = res {
                    warn!("[Session] Failed to update user metadata: {e}");
                }

                removed
            }
            Err(_) => None,
        };

        // flush session tables and release the lock before deleting files
        if let Some(session) = removed_session {
            session.lock().await.flush().await.ok();
        }

        // delete ONLY folder of this particular session
        let session_dir = path!("$share$/users/{uid}/sessions/{sid}");
        if tokio::fs::metadata(&session_dir).await.is_ok() {
            if let Err(e) = tokio::fs::remove_dir_all(&session_dir).await {
                error!("[Session] Failed to remove session directory `{session_dir:?}`: {e}");
            }
        }

        // free user state from RAM if no active sessions in memory
        UserState::evict_if_idle(uid);

        info!("[Session] Session `{sid}` removed completely.");

        Ok(())
    }
}

impl Session {
    /// Reads session metadata.
    #[log(sid = %self.id)]
    pub async fn read_metadata(&self) -> Result<Option<SessionMetadata>> {
        info!("[Session] Reading session metadata...");
        Ok(Some(self.metadata.clone()))
    }

    /// Reads original `(User, Assistant)` message pair by index.
    #[log(sid = %self.id, index = index)]
    pub async fn read_pair(&self, index: usize) -> Result<Option<MessagePair>> {
        if index >= self.metadata.pairs_count {
            return Ok(None);
        }

        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        table
            .read::<_, MessagePair>(Key::Message(index))
            .await
            .map_err(Into::into)
    }

    /// Reads the last `(User, Assistant)` message pair if at least one exists.
    pub async fn read_last_pair(&self) -> Result<Option<MessagePair>> {
        match self.metadata.pairs_count.checked_sub(1) {
            Some(last_idx) => self.read_pair(last_idx).await,
            None => Ok(None),
        }
    }

    /// Reads the last `n` `(User, Assistant)` message pairs in chronological order.
    #[log(sid = %self.id, n = n)]
    pub async fn read_last_pairs(&self, n: usize) -> Result<Vec<MessagePair>> {
        if n == 0 || self.metadata.pairs_count == 0 {
            return Ok(Vec::new());
        }

        let start = self.metadata.pairs_count.saturating_sub(n);
        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        let mut pairs = Vec::with_capacity(self.metadata.pairs_count - start);
        for i in start..self.metadata.pairs_count {
            if let Some(pair) = table.read::<_, MessagePair>(Key::Message(i)).await? {
                pairs.push(pair);
            }
        }

        Ok(pairs)
    }

    /// Reads all original session messages flattened in chronological order (`0..pairs_count`).
    #[log(sid = %self.id)]
    pub async fn read_messages(&self) -> Result<Vec<Message>> {
        info!("[Session] Reading session messages...");

        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        let count = self.metadata.pairs_count;
        let mut messages = Vec::with_capacity(count * 2);

        for i in 0..count {
            if let Some((user_msg, assistant_msg)) =
                table.read::<_, MessagePair>(Key::Message(i)).await?
            {
                messages.push(user_msg);
                messages.push(assistant_msg);
            }
        }

        Ok(messages)
    }

    /// Builds a compact dialog map: up to `max_turns` turns excluding the latest `preserve`
    /// pairs, each side truncated to `max_chars`.
    ///
    /// Lines are cached in memory (the database is read once per session activation, then the cache
    /// is extended by `write_messages`).
    #[log(sid = %self.id, max_chars, exclude_pairs)]
    pub async fn dialog_map(
        &mut self,
        max_chars: usize,
        max_turns: usize,
        exclude_pairs: usize,
    ) -> Result<String> {
        let count = self.metadata.pairs_count;
        let available_end = count.saturating_sub(exclude_pairs);
        if available_end == 0 {
            return Ok(String::new());
        }

        let fresh = matches!(
            &self.dialog_lines,
            Some((chars, lines)) if *chars == max_chars && lines.len() == count
        );

        if !fresh {
            let table_name = str!(self.id);
            let table = self.kv_db.open_table(&table_name).await?;

            let mut lines = Vec::with_capacity(count);
            for i in 0..count {
                lines.push(match table.read::<_, MessagePair>(Key::Message(i)).await? {
                    Some(pair) => dialog_line(i, &pair, max_chars),
                    None => String::new(),
                });
            }
            self.dialog_lines = Some((max_chars, lines));
        }

        let lines = self
            .dialog_lines
            .as_ref()
            .map(|(_, l)| l.as_slice())
            .unwrap_or(&[]);

        // turns that the automatic filter hid are not in the map (but `read_history` has them)
        let visible: Vec<usize> = (0..available_end)
            .filter(|i| !self.map_filter.is_hidden(*i))
            .collect();
        let start = visible.len().saturating_sub(max_turns.max(1));
        let shown = &visible[start..];
        let hidden = self.map_filter.hidden_before(available_end);

        let mut out = String::from("Dialog map ([ID] User -> Assistant):\n");
        if start > 0 {
            out.push_str(&format!("({start} older turns omitted)\n"));
        }
        if hidden > 0 {
            out.push_str(&format!("({hidden} turns left out as not useful)\n"));
        }
        for index in shown {
            if let Some(line) = lines.get(*index).filter(|l| !l.is_empty()) {
                out.push_str(line);
                out.push('\n');
            }
        }
        out.push_str(
            "Use `read_history` with turn ID to inspect full original messages if needed \
             (turns left out of the map can be read too).",
        );

        Ok(out)
    }

    /// Writes a new original `(User, Assistant)` turn pair and returns its index.
    #[log(sid = %self.id)]
    pub async fn write_messages(&mut self, pair: MessagePair) -> Result<usize> {
        info!("[Session] Writing new session turn pair...");

        let index = self.metadata.pairs_count;
        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        // keep the dialog map cache in sync (rendered before `pair` is moved)
        let new_line = self
            .dialog_lines
            .as_ref()
            .map(|(chars, _)| dialog_line(index, &pair, *chars));

        table.write(Key::Message(index), pair).await?;

        let synced = match (self.dialog_lines.as_mut(), new_line) {
            (Some((_, lines)), Some(line)) if lines.len() == index => {
                lines.push(line);
                true
            }
            _ => false,
        };
        if !synced {
            self.dialog_lines = None;
        }

        self.metadata.pairs_count += 1;
        table.write(Key::Metadata, self.metadata.clone()).await?;
        table.flush().await?;

        Ok(index)
    }

    /// Clears session messages and resets metadata counters. The session notes are deleted too
    /// (they describe the history that is gone); the rules of the session stay.
    #[log(sid = %self.id)]
    pub async fn clear(&mut self) -> Result<()> {
        info!("[Session] Clearing message history...");

        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        for i in 0..self.metadata.pairs_count {
            table.remove(Key::Message(i)).await?;
        }

        self.metadata = SessionMetadata {
            session_id: self.id,
            ..Default::default()
        };
        self.dialog_lines = None;
        // the session starts over: it may get a new label
        self.label_attempted = false;
        self.map_filter = MapFilter::default();
        self.filter_epoch = self.filter_epoch.wrapping_add(1);

        table.write(Key::Metadata, self.metadata.clone()).await?;
        table.write(Key::MapFilter, self.map_filter.clone()).await?;
        table.flush().await?;

        self.clear_notes().await?;

        info!("[Session] Message history and notes have been cleared.");

        Ok(())
    }

    /// Deletes old messages: only the last `keep` pairs stay (renumbered from 0).
    ///
    /// The title and the rules stay; the session notes are deleted (they describe the removed turns).
    /// The kept pairs are written first and the count is updated before the tail is removed, so an
    /// interruption never loses the pairs that must survive.
    #[log(sid = %self.id, keep = keep)]
    pub async fn compact(&mut self, keep: usize) -> Result<CompactResult> {
        let count = self.metadata.pairs_count;
        let keep = keep.min(count);
        info!("[Session] Compacting: {count} pairs -> last {keep}...");

        let mut removed = 0;
        let mut kept = count;

        if count > keep {
            let pairs = self.read_last_pairs(keep).await?;

            let table_name = str!(self.id);
            let table = self.kv_db.open_table(&table_name).await?;

            for (i, pair) in pairs.iter().enumerate() {
                table.write(Key::Message(i), pair.clone()).await?;
            }

            kept = pairs.len();
            removed = count - kept;
            self.metadata.pairs_count = kept;
            self.dialog_lines = None;
            // the turns are renumbered: the hidden ones move with them
            self.map_filter.shift(removed);
            self.filter_epoch = self.filter_epoch.wrapping_add(1);
            table.write(Key::Metadata, self.metadata.clone()).await?;
            table.write(Key::MapFilter, self.map_filter.clone()).await?;

            for i in kept..count {
                table.remove(Key::Message(i)).await?;
            }
            table.flush().await?;
        }

        self.clear_notes().await?;

        info!("[Session] Compacted: {removed} pair(s) removed, {kept} kept.");

        Ok(CompactResult { removed, kept })
    }
}

impl Session {
    /// Changes when the turn numbering changes (`clear`, `compact`): background jobs that started
    /// before it must drop their results.
    pub fn epoch(&self) -> u32 {
        self.filter_epoch
    }

    /// Returns state of the session's owner.
    async fn user(&self) -> Result<Arc<UserState>> {
        UserState::get_or_init(self.user_id).await
    }

    /// The user's custom prompt (empty = none): it is read on every request.
    pub async fn user_prompt(&self) -> Result<String> {
        self.user().await?.load_prompt().await
    }
}

impl Session {
    /// Loads the notes of the session (empty if there are none).
    pub async fn load_notes(&self) -> Result<SessionNotes> {
        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        Ok(table
            .read::<_, SessionNotes>(Key::Notes)
            .await?
            .unwrap_or_default())
    }

    /// Applies the recorder's batch (pinned notes cannot be dropped by it).
    pub async fn apply_notes(&self, add: Vec<String>, drop: &[u64]) -> Result<NotesOutcome> {
        let mut notes = self.load_notes().await?;
        let outcome = notes.apply(add, drop);

        self.save_notes(notes).await?;
        Ok(outcome)
    }

    /// Removes one note by ID, pinned or not (the user's `/notes remove`). `false` = no such note.
    pub async fn remove_note(&self, id: u16) -> Result<bool> {
        let mut notes = self.load_notes().await?;
        if !notes.remove(id) {
            return Ok(false);
        }
        self.save_notes(notes).await?;
        Ok(true)
    }

    /// Removes all notes, pinned ones included (IDs are still not reused).
    pub async fn clear_notes(&self) -> Result<()> {
        let mut notes = self.load_notes().await?;
        notes.clear();
        self.save_notes(notes).await
    }

    /// Pins or unpins a note (the user's `/notes pin|unpin`): the recorder cannot drop a pinned
    /// note. `false` = no such note.
    pub async fn pin_note(&self, id: u16, pinned: bool) -> Result<bool> {
        let mut notes = self.load_notes().await?;
        if !notes.set_pinned(id, pinned) {
            return Ok(false);
        }
        self.save_notes(notes).await?;
        Ok(true)
    }

    /// The block of the session notes for the prompt (empty string if there are none).
    pub async fn notes_prompt(&self) -> Result<String> {
        Ok(self.load_notes().await?.prompt_block())
    }

    async fn save_notes(&self, notes: SessionNotes) -> Result<()> {
        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        table.write(Key::Notes, notes).await?;
        table.flush().await?;
        Ok(())
    }
}

impl Session {
    /// The rules of the session (`/rules`, empty string = none).
    pub async fn load_rules(&self) -> Result<String> {
        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        Ok(table
            .read::<_, String>(Key::Rules)
            .await?
            .unwrap_or_default())
    }

    /// Saves the rules of the session (empty text removes them).
    pub async fn save_rules(&self, text: &str) -> Result<()> {
        let text = text.trim();
        if text.chars().count() > SESSION_RULES_MAX_CHARS {
            return Err(Error::Custom(format!(
                "The rules are too long: at most {SESSION_RULES_MAX_CHARS} characters (they are sent with every request)."
            ))
            .into());
        }

        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        table.write(Key::Rules, text.to_owned()).await?;
        table.flush().await?;
        Ok(())
    }

    /// The block of the session rules for the prompt (empty string if there are none).
    pub async fn rules_prompt(&self) -> Result<String> {
        let rules = self.load_rules().await?;
        let rules = rules.trim();
        if rules.is_empty() {
            return Ok(String::new());
        }

        Ok(format!(
            "SESSION RULES (the user's instructions for THIS session only, follow them):\n{rules}"
        ))
    }
}

impl Session {
    /// Starts a background label generation if the session needs one (see [`Session::label`]).
    pub fn spawn_labeling(shared: &SharedSession) {
        let shared = shared.clone();
        tokio::spawn(async move {
            if let Err(e) = Session::label(shared).await {
                warn!("[Label] Failed to label the session: {e}");
            }
        });
    }

    /// Gives an untitled session a short label once it has `LABEL_AFTER_PAIRS` exchanges.
    ///
    /// One cheap LLM call without tools; the session lock is NOT held during it. A title that the
    /// user set (or that appeared meanwhile) is never overwritten. A failed attempt is not repeated
    /// until the session is activated again.
    pub async fn label(shared: SharedSession) -> Result<()> {
        let Some(lines) = Self::start_labeling(&shared).await? else {
            return Ok(());
        };

        let label = Self::generate_label(&lines).await?;

        let mut guard = shared.lock().await;
        if guard.metadata.title.is_some() || guard.metadata.pairs_count < LABEL_AFTER_PAIRS {
            // renamed by the user or cleared while we were working
            return Ok(());
        }
        guard.store_title(label).await
    }

    /// Decides whether a label is needed and collects the first exchanges.
    async fn start_labeling(shared: &SharedSession) -> Result<Option<Vec<String>>> {
        let mut guard = shared.lock().await;

        if guard.label_attempted
            || guard.metadata.title.is_some()
            || guard.metadata.pairs_count < LABEL_AFTER_PAIRS
        {
            return Ok(None);
        }
        guard.label_attempted = true;

        let mut lines = Vec::with_capacity(LABEL_AFTER_PAIRS);
        for index in 0..LABEL_AFTER_PAIRS {
            if let Some(pair) = guard.read_pair(index).await? {
                lines.push(dialog_line(index, &pair, 300));
            }
        }

        Ok((!lines.is_empty()).then_some(lines))
    }

    /// One LLM call: a short label from the first exchanges.
    async fn generate_label(lines: &[String]) -> Result<String> {
        let cfg = Config::get();

        #[derive(Deserialize, Schema)]
        struct LabelResponse {
            /// The session label text.
            label: String,
        }

        let prompt = format!(
            "First messages ([index] user -> assistant):\n{}",
            lines.join("\n")
        );
        let mut messages = Messages::new()
            .message(Message::system(vec![
                cfg.llm.label_prompt().to_owned().into(),
            ]))
            .message(Message::user(vec![prompt.into()]));

        let mut stream = Completions::try_from(cfg.llm.label_options())?
            .schema(LabelResponse::schema())
            .send(&mut messages)
            .await?;

        let mut text = String::new();
        while let Some(chunk) = stream.next().await {
            if let Chunk::Text(part) = chunk? {
                text.push_str(&part);
            }
        }

        let response: LabelResponse = serde_json::from_str(&text).map_err(|_| {
            Error::Custom("The model did not return a valid session label answer.".into())
        })?;

        Ok(utils::truncate_str(response.label.trim(), LABEL_MAX_CHARS))
    }

    /// Stores the title in metadata.
    async fn store_title(&mut self, title: String) -> Result<()> {
        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        info!("[Label] Session label: `{title}`");
        self.metadata.title = Some(title);

        table.write(Key::Metadata, self.metadata.clone()).await?;
        table.flush().await?;
        Ok(())
    }
}

impl Session {
    /// Starts a background filtering of the dialog map if it is due (see [`Session::filter_map`]).
    pub fn spawn_map_filter(shared: &SharedSession) {
        let shared = shared.clone();
        tokio::spawn(async move {
            if let Err(e) = Session::filter_map(shared).await {
                warn!("[MapFilter] Failed to filter the dialog map: {e}");
            }
        });
    }

    /// Every `context.map_filter_every` requests: one cheap LLM call over the older turns.
    ///
    /// It hides turns that are no longer useful from the dialog map (the messages themselves
    /// stay in the database, `read_history` still reads them). It writes no notes.
    /// The session lock is NOT held during the model call. A failed run is not repeated until the
    /// next `map_filter_every` requests.
    pub async fn filter_map(shared: SharedSession) -> Result<()> {
        let Some(job) = Self::start_filtering(&shared).await? else {
            return Ok(());
        };

        let verdict = Self::ask_filter(&job).await;

        let mut guard = shared.lock().await;
        guard.filter_running = false;
        guard.finish_filtering(job, verdict?).await
    }

    /// Decides whether a run is due and collects the turns to judge.
    async fn start_filtering(shared: &SharedSession) -> Result<Option<FilterJob>> {
        let cfg = Config::get();
        let every = cfg.context.map_filter_every;
        let preserve = cfg.execution.preserve_pairs;

        let mut guard = shared.lock().await;
        let count = guard.metadata.pairs_count;
        if guard.filter_running || !guard.map_filter.due(count, every) {
            return Ok(None);
        }

        // the latest turns (the preserved window) are in the context in full anyway
        let window_end = count.saturating_sub(preserve);
        let mut indices: Vec<usize> = (0..window_end)
            .filter(|i| !guard.map_filter.is_hidden(*i))
            .collect();
        if indices.len() > filter::MAX_CANDIDATES {
            indices.drain(..indices.len() - filter::MAX_CANDIDATES);
        }

        // too little to judge: the next run is due in `every` turns
        guard.map_filter.checked_at = count;
        if indices.len() < filter::MIN_CANDIDATES {
            return Ok(None);
        }

        let mut candidates = Vec::with_capacity(indices.len());
        for index in indices {
            if let Some(pair) = guard.read_pair(index).await? {
                candidates.push((index, dialog_line(index, &pair, 300)));
            }
        }
        if candidates.len() < filter::MIN_CANDIDATES {
            return Ok(None);
        }

        guard.filter_running = true;

        Ok(Some(FilterJob {
            epoch: guard.filter_epoch,
            pairs_count: count,
            candidates,
        }))
    }

    /// One LLM call: which turns stay in the map.
    async fn ask_filter(job: &FilterJob) -> Result<filter::Verdict> {
        let cfg = Config::get();

        let mut messages = Messages::new()
            .message(Message::system(vec![
                cfg.llm.filter_prompt().to_owned().into(),
            ]))
            .message(Message::user(vec![
                filter::build_request(&job.candidates).into(),
            ]));

        let mut stream = Completions::try_from(cfg.llm.filter_options())?
            .schema(filter::Verdict::schema())
            .send(&mut messages)
            .await?;

        let mut text = String::new();
        while let Some(chunk) = stream.next().await {
            if let Chunk::Text(part) = chunk? {
                text.push_str(&part);
            }
        }

        let verdict = serde_json::from_str(&text).map_err(|_| {
            Error::Custom("The model did not return a valid dialog map filter answer.".into())
        })?;

        Ok(verdict)
    }

    /// Applies the verdict: hides the turns.
    async fn finish_filtering(&mut self, job: FilterJob, verdict: filter::Verdict) -> Result<()> {
        // the session was cleared or compacted meanwhile: the numbers do not match anymore
        if self.filter_epoch != job.epoch {
            return Ok(());
        }

        let ids: Vec<usize> = job.candidates.iter().map(|(i, _)| *i).collect();
        let hide = filter::to_hide(&ids, &verdict.keep);
        let hidden_now = hide.len();

        self.map_filter.hide(hide);
        self.map_filter.checked_at = job.pairs_count;

        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;
        table.write(Key::MapFilter, self.map_filter.clone()).await?;
        table.flush().await?;

        info!("[MapFilter] {hidden_now} turn(s) left out of the dialog map.");
        Ok(())
    }
}

impl Session {
    /// Renames the session by updating its title in metadata.
    #[log(sid = %self.id)]
    pub async fn rename(&mut self, title: impl Into<String>) -> Result<()> {
        let new_title = title.into();
        info!("[Session] Renaming session to `{new_title}`...");

        let table_name = str!(self.id);
        let table = self.kv_db.open_table(&table_name).await?;

        self.metadata.title = Some(new_title);

        table.write(Key::Metadata, self.metadata.clone()).await?;
        table.flush().await?;

        info!("[Session] Session renamed successfully.");

        Ok(())
    }

    /// Duplicates session with all message pairs, notes and rules.
    #[log(sid = %self.id)]
    pub async fn duplicate(&self) -> Result<SessionId> {
        info!("[Session] Cloning session...");

        let new_id = SessionId::new(self.id.user_id);

        let user_base = path!("$share$/users/{}", new_id.user_id);
        let new_session_dir = user_base.join("sessions").join(new_id.to_string());
        let new_kv_db = Arc::new(Storage::connect(new_session_dir).await?);

        let src_table_name = str!(self.id);
        let dst_table_name = str!(new_id);

        let src_table = self.kv_db.open_table(&src_table_name).await?;
        let dst_table = new_kv_db.open_table(&dst_table_name).await?;

        let mut new_meta = self.metadata.clone();
        new_meta.session_id = new_id;

        for i in 0..new_meta.pairs_count {
            let msg_key = Key::Message(i);
            if let Some(pair) = src_table.read::<_, MessagePair>(msg_key.clone()).await? {
                dst_table.write(msg_key, pair).await?;
            }
        }

        dst_table.write(Key::Metadata, new_meta.clone()).await?;

        // the notes and the rules belong to the conversation: copy them too
        if let Some(notes) = src_table.read::<_, SessionNotes>(Key::Notes).await? {
            dst_table.write(Key::Notes, notes).await?;
        }
        if let Some(rules) = src_table.read::<_, String>(Key::Rules).await? {
            dst_table.write(Key::Rules, rules).await?;
        }
        // and the choice of the turns that are left out of the map
        dst_table
            .write(Key::MapFilter, self.map_filter.clone())
            .await?;
        dst_table.flush().await?;

        let new_session = Arc::new(Mutex::new(Self {
            id: new_id,
            info: self.info.clone(),
            kv_db: new_kv_db,
            user_id: self.user_id,
            metadata: new_meta,
            dialog_lines: None,
            label_attempted: false,
            map_filter: self.map_filter.clone(),
            filter_running: false,
            filter_epoch: 0,
        }));

        let user = self.user().await?;
        user.sessions.insert(new_id, new_session);
        user.update_metadata(|meta| {
            if !meta.sessions.contains(&new_id) {
                meta.sessions.push(new_id);
            }
            meta.last_session = Some(new_id);
        })
        .await?;

        info!("[Session] Session cloned to `{new_id}`.");

        Ok(new_id)
    }
}

/// Renders one dialog map line.
fn dialog_line(index: usize, pair: &MessagePair, max_chars: usize) -> String {
    let u = utils::truncate_inline(&pair.0.extract_texts().join(" "), max_chars);
    let a = utils::truncate_inline(&pair.1.extract_texts().join(" "), max_chars);
    format!("[{index}] {u} -> {a}")
}
