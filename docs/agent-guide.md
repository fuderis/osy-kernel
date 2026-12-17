# Writing agents

An agent is a separate binary `osy-<name>` with one `enum` and one handler per tool.
Transport, schemas, process lifecycle, dialogs and self-healing belong to the kernel.

```bash
osy agent new weather "Weather agent"   # creates ./weather from the template, runs git init
mv weather agents/                      # agents/ is git-ignored (make prepare creates it)
make install-agent weather
```

## Contract

```
osy-<n> metadata    → Prints AgentMeta (name, description, version, skills, sock_path) as JSON
osy-<n> serve       → HTTP on the Unix socket:
    GET  /ping, /refresh
    POST /skills/list
    POST /skills/{skill}/tools          → Tool schemas
    POST /skills/{skill}/call/{tool}    → SSE Event stream
```

The template (`crates/agent`) already implements all of it; you write skills.

## Skill enum

```rust
#[derive(Skill, Clone, Copy, Debug, Display, Serialize, Deserialize, Eq, PartialEq, Hash)]
#[serde(rename_all = "snake_case")]
#[display(rename_all = "snake_case")]
pub enum SkillKind {
    /// Weather and forecasts.                      // description the orchestrator sees
    #[skill(prompt = "Prefer metric units.")]       // optional rules for the skill's own model
    #[tool(name = "now", description = "Weather for a city.")]
    #[tool(name = "forecast", description = "Forecast for N days.")]
    Weather,
}
```

- Variant `Weather` → module `weather`. Tool `x_y` → struct `XYAction` (`Deserialize + Schema`; its doc comments become argument descriptions)
  and `handle_x_y(tx, ToolQuery<XYAction>)`.
- `#[tool(.., no_action)]`: no arguments. `#[tool(.., action = Type)]`: custom action type.
- The skill's model gets **only your tools**. No `run_command`, `ask_user`, notes or history; there is no calculator, compute in your code.
- `#[skill(prompt)]` is appended to the kernel's skill prompt. Put domain rules there (units, limits, "never touch /etc"), not persona.

## Handler

```rust
#[derive(Deserialize, Schema)]
pub struct NowAction {
    /// City name.
    pub city: String,
}

#[log()]
pub async fn handle_now(tx: Sender<Bytes>, query: ToolQuery<NowAction>) -> Result<()> {
    let ToolQuery { current_path, payload, .. } = query;
    event!(Thinking("Fetching {}...", payload.city))?;
    event!(Answer("Sunny, 21 °C"))?;
    Ok(())
}
```

`event!` sends through the `tx` in scope.

| You send | Who sees it |
|---|---|
| `Answer(text)` | Added to the **tool result** (several are concatenated); a direct CLI call prints it |
| `Thinking(text)` | Status line for the user only |
| `Dialog::…` with a timeout | The user answers, you get the value back |
| `Err(..)` / `Error(..)` | Becomes `Tool error: …`: the model fixes the call or reports failure |

Write error texts that say which argument is wrong and why. Keep answers short: the orchestrator sees only the final text.

## Dialogs

```rust
// confirmation (timeout in seconds or Duration)
let answer = event!(Dialog::confirm("Delete 12 files?", None), 60)?;
if !matches!(answer, Some(Confirm::Yes) | Some(Confirm::Always)) {
    event!(Answer("Cancelled by the user."))?;
    return Ok(());
}

// script on the user's machine: no second question
let res = event!(Dialog::silent_script(Shell, "rm -f ./tmp/*.log"), 30)?;

// secret input (hidden, never logged)
let key = event!(Dialog::secret("API key", None), 60, String)?;
```

- `Dialog::script` asks by itself (the CLI shows the script and classifies it); `silent_script` does not: use it after your own question.
- A script with `sudo` runs as root; the CLI asks for the password, it never reaches you ([script-guard.md](script-guard.md#sudo)).
- Dialog results: `Option<CommandResult>`, `Option<Confirm>`, `Option<String>`, `Option<Option<usize>>` (select); `None` means timeout.

## Working directory

`query.current_path` is where the user started the CLI. Resolve relative paths against it, never against the agent's own directory.

## Rules of thumb

- One atomic action per tool; let the model combine them.
- Be idempotent or confirm first: the kernel may repeat a call once after an agent crash.
- Arguments named `password`, `token`, `api_key`, `secret` are hidden in logs and status lines.
- The same call with identical arguments runs at most 3 times per skill run (`max_identical_calls`).
- Agents live behind a Unix socket (`$cache/osy-{name}/socket.sock`): Linux and macOS only.

Working examples: `crates/agent/src/skills/test.rs` (`hello`, `progress`, `confirm`, `where`).
Build agents against the current `osy-share`; rebuild them after kernel protocol changes.
