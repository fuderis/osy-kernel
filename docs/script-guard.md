# Script guard, dialogs and secrets

## Guard

`run_command` never decides whether the user is asked: the tool has no such argument. The kernel always sends
`Dialog::Script { needs_confirm: true }`, and the **CLI classifies the script itself** (`guard::assess`, called from `chat/response.rs`).

| Class | Definition | Behaviour |
|---|---|---|
| `Safe` | Shell: every command is on the read-only list; no redirect into a file (only `/dev/null`, `2>&1`); no command substitution, heredoc or background process; no secret-looking path. Python: only pure modules, no forbidden names, no `__` names | runs silently (`script_confirm = "auto"`) |
| `Review` | Anything not provably harmless: unknown command, file change, download, syntax the checker cannot parse | asks |
| `Dangerous` | `rm -r`/`-f`, `dd`, `mkfs`, disk tools, piping into an interpreter (`curl … \| sh`), `git reset --hard`, `push --force`, `clean -f`, `checkout .`, shutdown, `chmod -R`, `find -delete`, `DROP DATABASE`, fork bombs, any `sudo` | asks, the dialog starts with a warning |

The check is an **allowlist** (unknown means "ask") and a safety net against the model's mistakes, not a sandbox against a hostile model.
`script_confirm = "always"` also asks for safe scripts. There is deliberately no "never".

### Rules file: `$config$/guard.toml`

All lists are one file. The built-in defaults live in `src/config/guard.rs` (`GuardRules`) and are used for every missing key.

| Section | Contents |
|---|---|
| `[shell] safe` | read-only commands |
| `[shell] dangerous` | `{ names = [...], reason = "..." }`: commands that always ask, with a warning |
| `[shell] patterns` | `{ text, reason }`: dangerous text anywhere in a script (also inside `bash -c "..."`) |
| `[shell] pipe_interpreters`, `wrappers`, `secrets` | interpreters that must not receive piped data; wrappers (`xargs`, `timeout`…) whose inner command is judged; path/name fragments that hold secrets |
| `[shell.readonly_subcommands]` | reading subcommands of `git`, `systemctl`, `docker`, `podman` |
| `[python] pure_modules`, `forbidden_names` | allowed computing modules; names that touch files, run code or read input |

Add what you trust, remove what you do not. A missing or broken file never switches the guard off: defaults are used.
Flag-dependent checks (`rm -r`, `sed -i`, `git push --force`, `find -delete`…) are code in `guard/shell.rs` and
**always win over the lists**: putting `rm` into `safe` cannot make `rm -rf` safe.
Python is deliberately not on the shell list: a calculation runs silently only when the code provably just computes.

### Limits

- `execution.script_timeout_secs` (1500): the CLI stops a longer script.
- The kernel waits 300 s for the confirmation plus the run time.
- Each output stream is capped at 64 KiB in the CLI (the tail is kept); the model gets 6000 characters per stream.
- Every call is a fresh shell: variables and `cd` are not kept.

## Dialogs

A dialog is a question that travels from the kernel (or an agent) to the CLI and back. The sender registers `Callback::register(id)`,
sends `Event::Dialog(..)` and waits until the client posts the answer to `/callback/{id}`.
Agent dialogs are relayed by the kernel (300 s, `tools::DIALOG_TIMEOUT`).

Types: `Confirm`, `Input` (`multiline`, `secret`: hidden, single line, never pre-filled), `Select`, `Script`.

**`ask_user`** (orchestrator only): `kind` = `confirm` / `input` / `select` (2–12 options). Invalid requests are rejected before the user is bothered.
A skill's model does not have it; agents ask through dialogs from their own tool code.

## Secrets

An `input` with `secret = true` is stored in memory of the session's owner (`UserState::store_secret`: at most 16, 30 minutes).
The model sees only the placeholder `{{secret:…}}`.

- The kernel substitutes the real value into tool arguments right before the call to an agent (`handlers/tools.rs`).
- Every result going back to the model is masked again.
- Arguments with secret-looking names (`password`, `token`, `api_key`…) are shown as `***` in logs and statuses (`utils::redact_secret_args`).

## sudo

A shell script that calls `sudo` is `Dangerous`, and the **whole script runs as root** (`guard::uses_sudo`):

1. `sudo -n` first: works if no password is needed.
2. Otherwise the CLI asks through a hidden input (3 attempts), validates with `sudo -S -p '' -k true` and runs
   `sudo -S -p '' -k bash -c <code>` with the password on sudo's **stdin** (never argv, environment, logs or disk).
3. The password stays in memory for `sudo_cache_secs` (300; `0` = ask every time) and is zeroed on drop.

Python code is fed to `python3 -` through stdin.
