# Memory and context budget

The model has **no memory tools**: it cannot write or search anything itself. Facts are retrieved for it automatically;
writing is the job of the memory step. `read_history` only reads past turns.

## Layers

| Layer | Written by | Scope | In context | Storage |
|---|---|---|---|---|
| **Facts** (RAG) | memory step, or user (`/facts add`, `/remember`) | user, all sessions | hybrid search by the user's words, once per request | LanceDB `context` |
| **Notes** | memory step; user pins/removes | one session | always, ≤ 24 lines | Sled `sessions/{sid}`, key `notes` |
| **Rules** (`/rules`) | user | one session | always | Sled `sessions/{sid}`, key `rules` |
| **Custom prompt** (`/prompt`) | user | user, all sessions | always | Sled `userdata`, key `user_prompt` |
| **Dialog map** | kernel | session | one truncated line per turn | computed from history + hidden set |
| **History** | kernel | session | last pair only | Sled `sessions/{sid}` |

## Memory step (`memory/`)

Runs once after a turn, in the background (`tokio::spawn`), **only if work was done**:

- a skill was used, or
- a command was run **and** `memory.after_commands = true` (off by default).

Plain conversation never starts it: no call, no tokens (`memory::is_due`).

The call gets a compact picture of the turn: the request, each action (skill or command, task, result, ok/FAILED, each cut to
`memory.action_chars`), the final answer and the current notes with IDs. It returns JSON (`MemoryRecord`):

- `facts`: lasting things about the user. Saved with a similarity guard: duplicates and near duplicates are skipped; nothing is replaced or deleted.
- `notes`: state of this session (what was done, paths, decisions, open tasks).
- `drop_notes`: IDs of outdated notes. A pinned note is never dropped.

The code clamps the answer: at most `max_facts` facts and `max_notes` notes per turn, 300 characters each.
If the session was cleared or compacted while the call ran (`Session::epoch`), notes are not written.
Failures are logged only. The step's tokens are not part of the turn's `Usage`.

## Facts (RAG)

`UserFact { id, text, tags, created_at }` plus a vector.

**Write** (`save_fact`): the embedding is made from the original text plus tags (`text\ntag1, tag2`); no translation, no LLM rewrite.
Up to 5 neighbours above `dedup_similarity` (0.92, never below 0.85) are checked. An exact duplicate (case and whitespace insensitive) changes nothing.
With the similarity guard on and neighbours present, nothing is written. The user's `/facts add` skips the similarity check.

**Read** (`search_facts`): `utils::fact_query` (no markdown or code, ≤ 300 chars) → embedding → `cistern` hybrid search:
cosine ≥ `fact_similarity` and within `fact_margin` of the best hit, plus exact word matches (names, versions, models), fused by RRF, limited by `search_limit`.
The `USER FACTS` block (no IDs) is capped by `facts_max_chars`, built **once per request** and reused by control rounds.
Replies like "ok" and "thanks" skip the search.

**Calibration:** `/facts probe <query>` shows scores; `osy facts eval cases.jsonl` measures recall, MRR and noise;
`/facts reindex` re-embeds everything after a model change.

## Notes and rules

- **Notes** (`user/note.rs`): up to 24 notes × 300 characters in one JSON key; IDs are never reused.
  `/notes pin <id>` protects a note from the memory step; `/notes promote <id>` turns it into a fact.
  `/clear` and `/compact` delete notes (they describe history that is gone). Copied on `/clone`. Skills never see them.
- **Rules** (`/rules`): extra prompt for this session only, ≤ 2000 characters, read on every iteration (a change applies to the next message).
  Survive `/clear` and `/compact`; copied on `/clone`.
- **Custom prompt** (`/prompt`): ≤ 4000 characters, per user, same placement. Skills get neither rules nor prompt.

## Dialog map, compaction, label

- **Map:** the last `dialog_map_turns` (20) turns as `[i] user -> assistant`, each side cut to `dialog_map_chars` (140).
  There is no automatic text summarizing: the map and the notes carry the context.
- **Map filter:** every `map_filter_every` (5) requests one background call (`user/filter.rs`) picks older turns still worth a line.
  The rest are hidden from the map only (messages stay stored; the map says "N turns left out"). The session lock is not held during the call.
  A failed run waits for the next period. Writes no notes.
- **`/compact [n]`:** deletes old messages for good, keeps the last `n` pairs (default `preserve_pairs`), renumbers them, deletes notes.
  Order: write kept pairs, update the count, remove the tail.
- **`/clear`:** removes all pairs, resets metadata and the filter, deletes notes.
- **Label:** after the 2nd exchange an untitled session gets a 2–6 word title from one small background call. `/rename` is never overwritten.

## Context budget

The fixed part of every request is small and **guarded by a test**
(`tests/tools.rs::the_fixed_cost_of_a_request_stays_small`):

| Part | Limit (tokens) |
|---|---|
| Schemas of all orchestrator tools | ≤ 1000 |
| Assist prompt | ≤ 330 |
| Skill prompt | ≤ 100 |
| Control prompt | ≤ 80 |
| Memory prompt | ≤ 220 |

Skill schemas are never in the orchestrator's context. Raise a limit only on purpose.

**Pruning of finished rounds** (`utils/compact.rs`, observation masking). Rounds are counted from the end.

- The newest `keep_rounds` (1) stay verbatim.
- In older rounds a result longer than `masked_result_chars` (240) becomes a stub (size, lines, first line, "call the tool again if you need it").
- A string argument longer than `masked_arg_chars` (160) is cut; free text is clipped; internal control messages are dropped.
- Call/result pairs, their order and argument JSON are never broken.

The cost of a turn grows linearly with its rounds instead of quadratically.

**Other savings:**

- Planning rules in the prompts: call independent tools in one step, never repeat a call with a known result, stop when you can answer.
- Direct finalize removes the call that would only reword one skill's answer.
- The dialog map replaces transcripts; facts load only when relevant; empty notes/rules cost nothing; no memory step for plain chat.
- `execution.max_tokens_per_turn` caps a turn (`0` = unlimited).

Settings: `context.keep_rounds`, `masked_result_chars`, `masked_arg_chars`, `dialog_map_turns`, `dialog_map_chars`, `map_filter_every`.
