# Architecture

## Idea

Many tools make a model unreliable: given ten ways to read a file, it picks one at random. Osy removes the choice.
The orchestrator has five small tools; everything else is a **skill**, an agent with its own prompt and its own tools.

| Tool | Purpose |
|---|---|
| `use_skill` | Hands a task to a skill. The skill's tools never enter the orchestrator's context. |
| `run_command` | Runs `shell` or `python` on the user's machine. Fallback when no skill fits. |
| `ask_user` | Dialog with the user: confirm, input, select, secret. |
| `read_history` | Original messages of one past turn (the dialog map holds only short lines). |
| `web_search` | Stub: returns 0 results until a search backend is connected. The schema is final. |

Routing: **skills first**; no fitting skill → `run_command`; "use the shell" → `run_command`.

The **kernel owns** execution, memory and context. A skill receives only a task text and returns a short result.

Two goals: few tokens (no tool traces in history, no skill schemas in the orchestrator, no work for plain chat)
and few errors (one way to do each thing).

## Topology

Star: agents talk only to the kernel, never to each other.

```mermaid
flowchart LR
    CLI["osy CLI<br/>(TUI)"] -- "HTTP + SSE<br/>127.0.0.1:7878" --> K
    subgraph K["Kernel (osy serve)"]
        H["handlers"] --> Q["handle_query<br/>(orchestrator)"]
        Q --> S["run_skill<br/>(skill loop)"]
        Q --> T["run_command · ask_user<br/>read_history · web_search"]
        Q -. "after a turn with skills" .-> R["memory step"]
        M["Manager<br/>(agent processes)"]
    end
    S -- "Unix socket / SSE" --> A["osy-* agents"]
    Q -.-> LLM[("LLM provider")]
    S -.-> LLM
```

- CLI ↔ kernel: TCP on localhost; the answer is an SSE stream of `Event`.
- Scripts run **in the CLI process**, never on the server.
- Kernel ↔ agents: Unix socket `$cache/osy-{name}/socket.sock`.
- Unix only (Linux, macOS).

## Repository layout

| Path | Role |
|---|---|
| `src/` | Library `osy` (`lib.rs`) and the binary (`main.rs`: command table, server routes) |
| `crates/share` | Protocol and DTOs: `Event`, `Dialog`, `Skill`, `AgentMeta`, queries, `SessionId`, `Id` |
| `crates/skill` | `#[derive(Skill)]` for agents |
| `crates/event` | `event!` macro: send events and dialogs from handlers |
| `crates/agent` | Agent template, embedded into the binary (`osy agent new`) |
| `tests/` | Integration tests (`cargo test`); `src/` has no inline tests |
| `agents/` | Agents built from source (git-ignored, created by `make prepare`) |

Ecosystem crates (external): `rigging` (TUI/CLI), `anylm` (LLM and embeddings client), `cistern` (Sled + LanceDB),
`pearce` (Axum, Unix sockets, SSE, callbacks), `atoman` (state, config, logger), `macron` (macros).

### Kernel modules (`src/`)

| Module | Contents |
|---|---|
| `handlers/` | `query.rs`: orchestrator loop. `skills.rs`: skill loop. `tools.rs`: one agent call over IPC. `sessions.rs`, `users.rs`: sessions, notes, rules, facts, prompt. `health.rs` |
| `tools/` | Orchestrator tools: `skill.rs`, `command.rs`, `dialog.rs`, `history.rs`, `search.rs`; `tools_list()` |
| `memory/` | Memory step: `trace.rs` (what a turn did), `record.rs` (the model call that writes facts and notes) |
| `guard/` | Script classifier: `shell.rs`, `python.rs`, `mod.rs` (`assess`, `Risk`) |
| `config/` | `mod.rs`: `config.toml` and default prompts. `guard.rs`: `GuardRules` and the built-in defaults |
| `user/` | `UserState`, `Session` (history, notes, rules, dialog map), `note.rs`, `fact.rs`, `filter.rs`, `secret.rs` |
| `chat/` | CLI side: `input.rs` (slash commands), `response.rs` (event stream, dialogs), `script.rs` (execution, sudo) |
| `manager/` | Agent processes, skill list for the prompt, cached tool schemas |
| `commands/` | CLI commands: chat, server, agent, status, trace, `facts eval`, direct tool call |
| `utils/` | Embeddings, token accounting, context pruning (`compact.rs`), prompts, redaction, TUI widgets |

## Storage

```
$config$/config.toml        settings
$config$/guard.toml         script guard rules
$share$/users/{uid}/
├── userdata/               Sled: user metadata, custom prompt
├── context/                LanceDB: facts (vector + text)
└── sessions/{sid}/         Sled: metadata, message pairs, notes, rules, map filter
```

- `uid = 0` is ephemeral: its session is erased on `finish`.
- History stores only pairs *(user message, final answer)*; tool calls are not stored.
- Notes and rules belong to one session.

## Kernel HTTP API

| Group | Routes |
|---|---|
| Health | `GET /ping`, `/status`, `/refresh`, `/options` |
| Users | `POST /users/{uid}/sessions`; `facts/{list,set,remove,clear,search,probe,reindex}`; `prompt/{get,set}` |
| Sessions | `POST /sessions/{sid}/{metadata,init,finish,rename,clear,compact,remove,clone}`; `notes/{list,pin,unpin,remove,clear}`; `rules/{get,set}` |
| Queries | `POST /sessions/{sid}/query` (orchestrator); `/sessions/{sid}/skills/{skill}/query` (one skill); `/sessions/{sid}/skills/{skill}/call/{tool}` (direct tool call) |
| Callback | `/callback/{id}`: answers to a `Dialog` |

## Event protocol

SSE stream of JSON `Event`:

| Event | Purpose |
|---|---|
| `Thinking(String)` | Status line for the user |
| `Answer(String)` | Answer tokens |
| `Error(String)` | Error (not always fatal) |
| `Dialog(Dialog)` | Question to the user: `Script`, `Confirm`, `Input` (line, multiline, secret), `Select` |
| `Usage { .. }` | Tokens of the finished query, right before `Finish` (the memory step is not counted) |
| `Finish` | End of stream |

A dialog carries an `id`. The sender registers a callback and waits until the client posts the answer to `/callback/{id}`.

## What each participant sees

| | Orchestrator | Skill |
|---|---|---|
| History | last pair + dialog map | none |
| `/prompt`, `/rules`, notes, facts | yes | no |
| Skill list | yes | no |
| Tools | the five above | only the tools of its own agent |
| Input | the user's message | the task text written by the orchestrator |

## Agent lifecycle (`manager/`)

1. `Manager::init` scans the directory of the `osy` binary for `osy-*` executables.
2. For each: `osy-x metadata` → `AgentMeta`; start `osy-x serve`; wait for `/ping` (50 tries, 100 ms).
3. The agent dies with the kernel: `PR_SET_PDEATHSIG` on Linux, exit on stdin close on macOS.
4. `osy refresh`: dead agents and agents with a newer binary restart, the rest get `/refresh`; the schema cache is cleared.

## Configuration (`$config$/config.toml`)

| Section | Keys (defaults) |
|---|---|
| `server` | `port = 7878` |
| `execution` | `max_iterations = 5`, `skill_max_iterations = 8`, `max_retries = 3`, `max_total_errors = 6`, `max_identical_calls = 3`, `max_tokens_per_turn = 0` (unlimited), `preserve_pairs = 1`, `script_confirm = "auto"` (`"always"`), `script_timeout_secs = 1500`, `sudo_cache_secs = 300` |
| `memory` | `enabled = true`, `after_commands = false`, `max_facts = 3`, `max_notes = 4`, `action_chars = 400` |
| `context` | `fact_similarity = 0.3`, `fact_margin = 0.12`, `hybrid_search = true`, `dedup_similarity = 0.92`, `search_limit = 8`, `facts_max_chars = 800`, `dialog_map_turns = 20`, `dialog_map_chars = 140`, `map_filter_every = 5` (0 = off), `keep_rounds = 1`, `masked_result_chars = 240`, `masked_arg_chars = 160` |
| `llm` | prompts (`system`, `assist`, `skill`, `control`, `label`, `filter`, `memory`), temperatures, `fallback_model` (empty = none), providers `completions` and `embeddings` |
| `aliases` | `name = { skill, tool, payload }`: short names for `osy <alias>` |
| `theme` | terminal colors |

Defaults: `qwen/qwen3-coder-next` (completions) and `perplexity/pplx-embed-v1-0.6b` (embeddings) through the
OpenAI-compatible `routerai.ru`, key from `ROUTERAI_API_KEY`.

Default prompts are written to `config.toml` on first start. A prompt changed in code applies only after the old value
is removed from your `config.toml`. New numeric options are picked up automatically; unknown keys are ignored.
Script guard rules are a separate file, see [script-guard.md](script-guard.md).
