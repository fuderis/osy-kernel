> This file is generated automatically by the `forge` skill (`scan` tool). Do not edit it by hand: the next `scan` run overwrites it.

# Architecture of `osy-kernel`

- Root: `/home/fuderis/Projects/osy-kernel`
- Files: 110
- Build systems: Rust (cargo), make

## Cargo workspace

5 package(s).

> Excluded by `.gitignore`: osy-forge, osy-home, osy-infra, osy-media.

| Crate | Version | Path | Description | Targets |
|---|---|---|---|---|
| `osy` | 0.32.0 | `.` | Osy: a lightweight, fast and token-frugal AI assistant for everyday tasks. | lib:osy, bin:osy, test:facts, test:filter, test:guard, test:memory, test:notes, test:script, test:tools, test:utils |
| `osy-agent` | 0.1.0 | `crates/agent` | Clean agent template for Osy Kernel. | bin:osy-agent |
| `osy-event` | 0.0.0 | `crates/event` |  | proc-macro:osy_event |
| `osy-share` | 0.0.0 | `crates/share` |  | lib:osy_share |
| `osy-skill` | 0.0.0 | `crates/skill` |  | proc-macro:osy_skill |

### Dependencies between workspace crates

- `osy` -> osy-event, osy-share
- `osy-agent` -> osy-event, osy-share, osy-skill

### `osy` 0.32.0

- Path: `.`
- Description: Osy: a lightweight, fast and token-frugal AI assistant for everyday tasks.
- Info: edition 2024
- Targets:
  - `osy` [lib] `src/lib.rs`
  - `osy` [bin] `src/main.rs`
  - `facts` [test] `tests/facts.rs`
  - `filter` [test] `tests/filter.rs`
  - `guard` [test] `tests/guard.rs`
  - `memory` [test] `tests/memory.rs`
  - `notes` [test] `tests/notes.rs`
  - `script` [test] `tests/script.rs`
  - `tools` [test] `tests/tools.rs`
  - `utils` [test] `tests/utils.rs`
- Dependencies (16): `osy-event` (path crates/event), `osy-share` (path crates/share), `anylm` ^0.8.1 (features full), `atoman` ^0.16.0 (features full), `chrono` ^0.4.42 (features serde), `cistern` ^0.7.0 (features full), `heck` ^0.5.0, `include_dir` ^0.7.4, `libc` ^0.2.186, `macron` ^0.8.1 (features full), `pearce` ^0.12.1 (features full), `rigging` ^0.10.0 (features full), `serde_json` ^1.0.149, `serde` ^1.0.228 (features derive), `sysinfo` ^0.38.4, `tokio` ^1.54.1 (features full)

### `osy-agent` 0.1.0

- Path: `crates/agent`
- Description: Clean agent template for Osy Kernel.
- Info: edition 2024
- Targets:
  - `osy-agent` [bin] `crates/agent/src/main.rs`
- Dependencies (12): `osy-event` (path crates/event), `osy-share` (path crates/share), `osy-skill` (path crates/skill), `anylm` ^0.8.1 (features full), `atoman` ^0.16.0 (features full), `chrono` ^0.4.42 (features serde), `macron` ^0.8.1 (features full), `pearce` ^0.12.1 (features full), `rigging` ^0.10.0 (features full), `serde_json` ^1.0.149, `serde` ^1.0.228 (features derive), `tokio` ^1.54.1 (features full)

### `osy-event` 0.0.0

- Path: `crates/event`
- Info: edition 2024, not published
- Targets:
  - `osy_event` [proc-macro] `crates/event/src/lib.rs`
- Dependencies (3): `proc-macro2` ^1, `quote` ^1, `syn` ^2 (features full+parsing+extra-traits)

### `osy-share` 0.0.0

- Path: `crates/share`
- Info: edition 2024, not published
- Targets:
  - `osy_share` [lib] `crates/share/src/lib.rs`
- Dependencies (12): `anylm` ^0.8.1 (features full), `atoman` ^0.16.0 (features full), `chrono` ^0.4.42 (features serde), `macron` ^0.8.1 (features full), `pearce` ^0.12.1 (features full), `rand` ^0.10.1, `rigging` ^0.10.0 (features full), `serde_json` ^1.0.149, `serde` ^1.0.228 (features derive), `sha2` ^0.11.0, `tokio` ^1.54.1 (features full), `uuid` ^1.10 (features v7+fast-rng)

### `osy-skill` 0.0.0

- Path: `crates/skill`
- Info: edition 2024, not published
- Targets:
  - `osy_skill` [proc-macro] `crates/skill/src/lib.rs`
- Dependencies (3): `proc-macro2` ^1, `quote` ^1, `syn` ^2 (features full+parsing+extra-traits)

## File tree

Descriptions are the first lines of the `//!` comments (88 of 88 Rust files have one).

```text
osy-kernel/
├── assets/
│   ├── cover.png
│   ├── donate.png
│   ├── logo.png
│   └── scheme.png
├── crates/
│   ├── agent/
│   │   ├── src/
│   │   │   ├── config/
│   │   │   │   └── mod.rs — Agent configuration module.
│   │   │   ├── error/
│   │   │   │   └── mod.rs — Agent error module.
│   │   │   ├── handlers/
│   │   │   │   ├── health.rs — Agent health handling (`ping`, `refresh`).
│   │   │   │   ├── mod.rs — Server handlers module.
│   │   │   │   └── skills.rs — Agent skills handling (`skills/tools list`, `tool call`).
│   │   │   ├── skills/
│   │   │   │   ├── mod.rs — Agent skills module.
│   │   │   │   └── test.rs — Example tools for tests.
│   │   │   ├── utils/
│   │   │   │   └── mod.rs — Helper methods module.
│   │   │   ├── main.rs — Entry point of the agent template.
│   │   │   └── prelude.rs — Common imports of the agent template (`use crate::prelude::*`): config, errors, logger,
│   │   ├── Cargo.toml
│   │   ├── LICENSE.md
│   │   └── README.md
│   ├── event/
│   │   ├── src/
│   │   │   └── lib.rs — The `event!` macro: sends an `Event` from an agent handler to the kernel.
│   │   └── Cargo.toml
│   ├── share/
│   │   ├── src/
│   │   │   ├── agent_metadata.rs — `AgentMeta`: the description of an agent (name, description, version, skills, socket path).
│   │   │   ├── command.rs — `CommandResult` (stdout, stderr, exit code) of a script run on the client, and `ScriptLang`
│   │   │   ├── data.rs — `StatusData`: the body of the kernel's `/status` and `/refresh` answers.
│   │   │   ├── event.rs — The protocol between the kernel (or an agent) and the client.
│   │   │   ├── lib.rs — `osy-share`: the DTOs and the protocol shared by the kernel, the CLI and the agents:
│   │   │   ├── macros.rs — Small macros for the kernel and agents: `macos_proc_protect!` (exit when the parent closes
│   │   │   ├── prompt.rs — `PromptData` and the length limits of the custom prompt (`/prompt`) and the session rules (`/rules`).
│   │   │   ├── query.rs — Request and response bodies of the kernel API: the user's message, a tool call (`ToolQuery`),
│   │   │   ├── session_id.rs — `SessionId` (`{user_id}-{timestamp}-{salt}`): a printable and parseable session identifier
│   │   │   ├── skill.rs — `Skill` (name, description, prompt) and the `SkillExt` trait that `#[derive(Skill)]` implements
│   │   │   ├── uniq_id.rs — `Id`: a UUIDv7 wrapper for dialog and callback identifiers, with a short 32-character form
│   │   │   └── user_metadata.rs — Stored metadata of a user (session list, last session) and of a session (title, number of
│   │   └── Cargo.toml
│   └── skill/
│       ├── src/
│       │   └── lib.rs — `#[derive(Skill)]`: turns the skill enum of an agent into the skill list, the tool schemas and
│       └── Cargo.toml
├── docs/
│   ├── README.md
│   ├── agent-guide.md
│   ├── architecture.md
│   ├── memory-context.md
│   ├── request-flow.md
│   └── script-guard.md
├── src/
│   ├── chat/
│   │   ├── input.rs — The input loop of the chat (CLI): reads the user's message, runs the slash commands
│   │   ├── mod.rs — The CLI side of the chat: session selection, input with slash commands, rendering of
│   │   ├── response.rs — Renders the kernel's event stream in the terminal (status, answer, token usage) and answers
│   │   ├── script.rs — Client-side execution of `Dialog::Script` (runs in the CLI process).
│   │   └── session.rs — The session menu of `osy chat`: lists the user's sessions and returns the chosen one
│   ├── commands/
│   │   ├── agent.rs — `osy agent list` and `osy agent new`: shows the running agents; scaffolds a new agent
│   │   ├── chat.rs — `osy chat`, `chat new` and `chat remove`: opens or creates a session, runs the chat loop
│   │   ├── exec.rs — Direct tool calls without an LLM: `osy <skill>.<tool> key=value` (or JSON), and the aliases
│   │   ├── facts.rs — `osy facts eval`: measures the quality of fact retrieval on your own data.
│   │   ├── health.rs — `osy status`, `osy refresh` and `osy config`: component status, reload of config and agents,
│   │   ├── mod.rs — CLI commands module.
│   │   ├── server.rs — `osy run` and `osy server start|stop|restart|status`: control of the kernel server process.
│   │   └── trace.rs — `osy trace`: follows the log files of the kernel and the agents.
│   ├── config/
│   │   ├── guard.rs — The rules of the script guard.
│   │   └── mod.rs — The kernel configuration module.
│   ├── error/
│   │   └── mod.rs — The kernel error module.
│   ├── guard/
│   │   ├── mod.rs — Script safety check (runs in the CLI process, right before a script is executed).
│   │   ├── python.rs — Safety check of Python code (the `python` kind of `run_command`), the counterpart of `guard`.
│   │   └── shell.rs — Shell part of the script guard: a small shell tokenizer and the judgement of every command.
│   ├── handlers/
│   │   ├── health.rs — Kernel API: `/ping`, `/status`, `/refresh`, `/options`.
│   │   ├── mod.rs — The HTTP handlers of the kernel, one module per route group: health, users, sessions,
│   │   ├── query.rs — The orchestrator loop. `handle_user_query` (`POST /sessions/{sid}/query`) starts the recursive
│   │   ├── sessions.rs — Kernel API for sessions: metadata, init and finish, rename, clear, compact, remove, clone,
│   │   ├── skills.rs — Skill execution. `handle_skill_query` serves `osy chat -s <skill>`; `run_skill` is the isolated
│   │   ├── tools.rs — One agent tool call over IPC. `handle_tool_call` serves direct calls; `handle_tool` restarts a
│   │   └── users.rs — Users management handlers.
│   ├── manager/
│   │   ├── agent.rs — `Agent`: one agent process: start (`metadata`, then `serve`, wait for `/ping`), health check,
│   │   └── mod.rs — Agents management module.
│   ├── memory/
│   │   ├── mod.rs — The memory step: what the kernel writes down after a turn.
│   │   ├── record.rs — The memory step itself: one model call after the turn, then the facts and notes it returns are
│   │   └── trace.rs — What happened during one turn: the skills and commands that were used. The orchestrator fills
│   ├── tools/
│   │   ├── command.rs — `run_command`: shell and Python on the user's machine.
│   │   ├── dialog.rs — `ask_user`: lets the orchestrator talk to the user directly through an interactive dialog
│   │   ├── history.rs — `read_history`: the full original text of one turn from the dialog map.
│   │   ├── mod.rs — The tools of the orchestrator (`tools_list`). They are available ONLY to the orchestrator: a
│   │   ├── search.rs — `web_search`: a stub. The tool and its schema are final, so the model already learns to use it;
│   │   └── skill.rs — `use_skill`: hands a task to a specialised skill and records the result in the context of the
│   ├── user/
│   │   ├── fact.rs — `UserFact`: a long-term fact stored in LanceDB, and the text that is embedded for it
│   │   ├── filter.rs — Automatic filtering of the dialog map (see docs/implementation.md).
│   │   ├── mod.rs — Users management module.
│   │   ├── note.rs — Session notes: the state of ONE session (what was done, paths, decisions, unfinished tasks).
│   │   ├── secret.rs — Secrets that must not reach the language model, scoped per user.
│   │   └── session.rs — `Session`: the state of one chat session (Sled): message pairs, notes, rules, dialog map,
│   ├── utils/
│   │   ├── cli.rs — Styled terminal widgets of the CLI: text, input, confirm and select.
│   │   ├── compact.rs — Pruning of the working context: what the model has already used must stop costing tokens.
│   │   ├── context.rs — Embeddings for facts and search queries.
│   │   ├── errors.rs — Classification of LLM provider errors.
│   │   ├── info.rs — System info for the prompt: OS, architecture, kernel and the Linux desktop environment.
│   │   ├── mod.rs — Helper methods module.
│   │   ├── prompt.rs — Prompt helpers: the session's local time, the CLI's `SessionInfo` and the base system prompt
│   │   ├── redact.rs — Secret-looking arguments of tool calls never go to the logs or to the client.
│   │   ├── text.rs — Text helpers: truncation, markdown stripping, previews, cleaning of fact queries,
│   │   └── usage.rs — Token accounting of one user query.
│   ├── lib.rs — Osy Kernel: a clean orchestrator (`use_skill`, `run_command`, `web_search`) with the memory,
│   ├── main.rs — The `osy` binary: the CLI command table and the kernel server routes (`serve`).
│   └── prelude.rs — Common imports of the kernel (`use crate::prelude::*`): config, errors, logger, shared state
├── tests/
│   ├── facts.rs — Long-term facts: the text that is embedded, and the quality metrics of `osy facts eval`.
│   ├── filter.rs — Automatic filtering of the dialog map.
│   ├── guard.rs — The script guard: shell and Python classification, and the rules file (`guard.toml`).
│   ├── memory.rs — The memory step: when it runs, what it sees, how its answer is limited.
│   ├── notes.rs — Session notes (local to a session, written by the memory step, edited by the user).
│   ├── script.rs — Client-side script execution (`chat::script`).
│   ├── tools.rs — The tools of the orchestrator: `use_skill`, `run_command`, `ask_user`, `read_history`, `web_search`.
│   └── utils.rs — Helpers: error classes, token usage, text tools, context compaction.
├── Cargo.toml
├── LICENSE.md
├── Makefile
└── README.md
```
