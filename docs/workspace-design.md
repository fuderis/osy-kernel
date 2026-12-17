# Workspace and sources (planned)

> Status: design, not implemented. Adds an event to `osy-share`; agents must be rebuilt.

Gives agents one way to work with the user's project **on the client side**: read, search, edit, create, move, delete files and run commands in the working directory.
The server stores no files. An agent that needs a file on the server saves it into its own temporary directory.
This is the base for a file agent and, later, a code-style agent that works on a project.

## Principles

- Files stay on the user's machine. The kernel only relays requests; the CLI executes them.
- File access is a protocol feature, not an orchestrator tool. The orchestrator still has its five tools;
  files are used by skills (`use_skill`).
- The model never sees file content on its own. A skill's tool code decides what to read and what to return to its model.
- Files are protected by two checks: the **working directory boundary** and **secret files**. Both ask the user. Commands go through the script guard.
- Every change is logged in `.osy/`; file changes made by operations can be reverted, files changed by commands cannot.

## Event

A new event, separate from `Event::Dialog`. A dialog is a question to a human; a workspace request is a machine operation
on the client (a file operation or a command) that normally has no user interaction.
When a check needs the user's approval, the CLI asks **locally**; the kernel never sends a dialog for it.

```rust
Event::Workspace(WorkspaceRequest)   // kernel → CLI, SSE stream
// answer: POST /callback/{id} with WorkspaceResult
```

Name: `Workspace`: the working directory (`current_path`) is the project the agent works in.

Flow:

```mermaid
sequenceDiagram
    participant A as Agent (skill code)
    participant K as Kernel
    participant C as CLI
    A->>K: event!(Workspace::read("src/main.rs", 1..80), 30)
    K->>C: Event::Workspace { id, op }
    C->>C: resolve path, check cwd boundary and secrets
    C->>C: run the operation, write .osy/changes if it changes a file
    C->>K: POST /callback/{id}  WorkspaceResult
    K->>A: result
```

The agent crate wraps it in helpers, so skill code reads like normal code:

```rust
let text = workspace::read(&tx, "src/main.rs", 1..80).await?;
workspace::edit(&tx, "src/main.rs", old, new).await?;
let out  = workspace::run(&tx, Shell, "cargo test").await?;
```

## Operations

Few operations, each with limits and a small result (the cost is paid in the skill's model tokens).
Files and commands are one event: both act on the working directory.

| Op | Purpose | Notes |
|---|---|---|
| `stat` | type, size, mtime, MIME (by signature) | metadata for `Source` |
| `list` | directory entries | depth and count limits, `.gitignore` respected |
| `glob` | find names by pattern | count limit |
| `grep` | search in content | matches with a few context lines, count limit |
| `read` | text lines `a..b`, or bytes `offset..len` | default range is small; binary comes as base64 with a size cap |
| `write` | create or replace a file | atomic: temp file + rename |
| `edit` | replace an exact string (must be unique) or apply a patch | fails if the text is not found or not unique |
| `mkdir`, `copy`, `move`, `remove` | file management | `remove` of a directory needs an explicit `recursive` |
| `run` | shell or Python script in the working directory | replaces `Dialog::Script`; guard classification, see below |
| `run_trusted` | same, without the guard | replaces `Dialog::silent_script`; for scripts the agent's own code wrote |

The set can grow, but every addition must have a limit and a bounded result.

## Commands (`run`)

`Dialog::Script` moves into `Workspace` as the `run` operation. It is not a question to the user; it is an execution on the client.
The behaviour of [script-guard.md](script-guard.md) stays the same, but the CLI now asks locally, like for the other checks:

- the CLI classifies the script (`guard::assess`): safe → runs silently, review and dangerous → asks (dangerous with a warning);
- `sudo`, the password prompt, the timeout (`script_timeout_secs`), output caps and the result (`exit_code`, `stdout`, `stderr`) are unchanged;
- the script runs with `current_path` as its directory; the working directory boundary does not apply to what a script touches
  (it cannot be checked), the guard is the protection;
- the orchestrator's `run_command` tool uses the same operation instead of sending `Dialog::Script`.

### `run_trusted`

For scripts that the **agent's code** builds (not the model), usually after the agent has asked the user itself.
The CLI skips classification and confirmation, nothing else changes: timeout, output caps, `current_path` as the directory,
a password prompt for `sudo`, a `run_trusted` line in the log.

- Use `run` for anything that contains text from a model or from the user. `run_trusted` is for fixed scripts of the agent.
- The orchestrator's `run_command` never uses it.
- The name is the warning: an agent that uses it takes responsibility for the command.

Commands are logged in `.osy/changes.jsonl` (the script and its exit code), but **no snapshots are made**: files changed by a command
cannot be restored with `/undo`.

## Sources

`use_skill` gets an optional list `sources`. It tells a skill **which files the user meant**; it is a hint, not a permission.

```rust
pub enum Source {
    Path(PathBuf),   // relative to current_path
    Url(String),     // http(s) resource
    Data(String),    // data: URL, small payloads only
}
```

- `Source::parse(&str)` detects the kind: `http(s)://` → `Url`, `data:` → `Data`, anything else → `Path`.
- `ToolQuery.sources` is filled by the kernel from `use_skill`; `#[serde(default)]`, so older agents keep working.
- A simple agent works with exactly these sources. A smarter agent may ignore them and explore the project with `list`, `grep`, `read`.
- Metadata (`name`, `mime`, `size`) comes from `workspace::stat`.
- The skill's request gets one short line (`Attached: <names>`), so its model knows what the user pointed at.
- One optional field in the `use_skill` schema: keep the description short; `tests/tools.rs` (≤ 1000 tokens) must still pass.
- The orchestrator receives paths only, never content or images. Image understanding is done by a skill with its own vision call.

## Safety

Checked by the **CLI**, in this order, for every operation:

1. **Resolve.** Absolute path against `current_path`, normalize `..`, resolve symlinks (`canonicalize`).
   All later checks use the resolved path, so a link inside the working directory cannot lead outside it unnoticed.
2. **Boundary.** The resolved path must be inside `current_path`. Outside → confirmation.
3. **Secrets.** The path matches `secrets` in `guard.toml` (`.env`, `.ssh`, keys, tokens...) → confirmation, also inside the working directory.
4. **Limits.** Maximum size of a read, a write and a listing, from `config.toml`.

One confirmation dialog per request, with every file that needs approval and the reason:

```
The assistant wants to read files:

  ~/.ssh/id_ed25519      outside the working directory, looks like a secret
  ../other/notes.txt     outside the working directory

This may be unsafe: the content goes to the server and the model provider. Allow?
[ Yes ]  [ No ]
```

- Default is **No**. No "always" option. The answer applies to this request only and is not cached.
- A refusal returns `The user declined access: <names>` to the agent as a normal tool error.
- The dialog shows resolved paths.
- The checks are not configurable.
- The same dialog form is used for `run` (the guard's classification and warning text).

**Not protected on purpose:** a request for any file inside the working directory that is not a secret, and a request outside the
`sources` list. The list is a hint. An agent is a process with the user's rights; the protocol cannot stop a malicious agent
(it could also run client commands through `Workspace::run_trusted`). Installing an agent is the same trust decision as installing
any program. A sandbox for third-party agents is a separate task.

## Change log and undo

The CLI keeps a directory `.osy/` in the working directory:

```
.osy/
├── .gitignore        contains "*": the directory is never committed
├── changes.jsonl     one line per change
└── snapshots/        previous contents, named by hash
```

Line of `changes.jsonl`:

```json
{"ts":"2026-12-17T09:30:00Z","session":"…","skill":"files","tool":"edit","op":"edit","path":"src/main.rs","before":"<hash>","after":"<hash>"}
```

- Before `write`, `edit`, `move` over an existing file, and `remove`, the old content is saved as a snapshot (text files up to a size limit;
  larger files are logged without a snapshot and `remove` of them says so in the result).
- A removed file is therefore recoverable. This is why `remove` and overwriting do not ask for confirmation.
- A `run` line stores the command and the exit code only; files it changed are not restorable.
- Revert: a slash command in the chat (`/undo`, list and restore by log line). Not part of the first version.
- Snapshots are removed by age and total size (`config.toml`).

## Transport

For now everything goes through the existing SSE stream and `/callback/{id}`:

- request in `Event::Workspace`, answer as JSON in the callback;
- binary data as base64, which adds about a third; limited by `max_message_kb`;
- larger files are read in chunks (`offset`, `len`) by the agent.

Later: dedicated streaming endpoints on the server for large files (streamed request and response bodies in `pearce`),
without changing the operations or the helpers in the agent crate.

## Configuration (draft)

```toml
[files]
max_read_kb = 256          # one read result
max_write_kb = 2048        # one write
max_list = 500             # entries per list or glob
max_message_kb = 512       # one SSE or callback payload
snapshot_max_kb = 1024     # larger files are logged without a snapshot
snapshot_keep_days = 14
snapshot_max_total_mb = 500
```

The CLI reads the limits from `/options`; the kernel does not enforce what only the client can check.

## What this enables

- A **file agent** (`osy-files`): find, read, edit and reorganize files in the working directory.
- A **code agent** on top of the same operations: search the project, edit by exact replacement, run tests through `run_command`,
  show the change log.
- The orchestrator stays small: it picks a skill; all file logic is in agent code.

## Implementation order

1. `Event::Workspace`, `WorkspaceRequest`, `WorkspaceResult` in `osy-share`; request/callback round trip in the kernel.
2. CLI handler: path resolution, boundary and secret checks, local confirmation, limits.
3. Read-only operations: `stat`, `list`, `glob`, `grep`, `read`.
   Then `run` and `run_trusted`: move `Dialog::Script` and `Dialog::silent_script` (guard, sudo, timeouts) into the handler and switch `run_command` to `run`.
4. Changing operations with atomic writes, `.osy/changes.jsonl` and snapshots.
5. Helpers `workspace::*` in `crates/agent`, example skill, a section in `agent-guide.md`.
6. `Source`, `sources` in `use_skill`, `ToolQuery.sources`.
7. File agent. Then `/undo`, streaming transfer, `Url` sources.

## Open questions

- Whether `run_trusted` should be limited (for example, allowed only for agents that are installed next to the kernel, or listed in `config.toml`).
- Whether `remove` and overwrite of a file without a snapshot (too large) should ask for confirmation.
- Binary files: base64 over SSE until the streaming endpoints exist, or text-only at first.
- Whether `.osy/` should also hold other client data later (sessions, caches); today it is used only for the change log.
- File watching (notify the agent when the user edits a file during a long task).
- Windows: paths and symlinks differ; the project is Unix-only for now.
