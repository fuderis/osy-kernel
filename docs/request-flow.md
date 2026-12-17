# Request flow

Three entry points, three token prices:

| Entry | Command | Path | LLM calls |
|---|---|---|---|
| Direct tool | `osy <skill>.<tool> key=value` | CLI → `/sessions/{sid}/skills/{skill}/call/{tool}` → agent | **0** |
| One skill | `osy chat -s <skill>` | `/sessions/{sid}/skills/{skill}/query` → `run_skill` | ≥ 2 |
| Orchestrator | `osy chat` | `/sessions/{sid}/query` → `handle_query` | ≥ 1; one skill action ≥ 3 |

## Orchestrator (`handlers/query.rs`)

`handle_user_query` loads **only the last pair** *(User, Assistant)* and starts the recursive `handle_query`
with a token meter and an empty action trace. One iteration:

1. **Context**, rebuilt every iteration, never accumulated. Stable parts first, volatile last (friendly to provider prompt caching):

   ```
   [system]  assist prompt + skill list + /prompt + /rules + dialog map
   [history] last User → Assistant pair (+ steps of the current turn)
   [system]  base prompt (OS, path, time to the minute) + session notes + user facts
   [user]    current message (or the control prompt on iterations > 0)
   ```

   An empty block costs zero tokens. Finished rounds are pruned first (see [memory-context.md](memory-context.md#context-budget)).
2. **Plan.** One LLM stream with the five tools. Text goes straight to the user; tool calls are collected.
   The last round gets no tools.
3. **Direct tools** (`run_command`, `ask_user`, `read_history`, `web_search`) run one by one after the whole plan is received.
   If `ask_user` is in the plan, `run_command` and skills of this step are skipped
   ("Not executed: ask_user was called in the same step"): nothing runs before the answer is known.
4. **Skills** (`use_skill`) run in parallel. A failed skill writes its error into its own `use_skill` result; the others are unaffected and never re-run.
5. **Next round** if there were results. **Direct finalize:** if exactly one skill succeeded, no direct tool ran and the model
   did not set `finalize = "llm"`, the skill's text is the answer and no further model call is made.
   A command's output is never shown as is: the model reads it.
6. **Finish.** `Usage`, `Finish`, then the pair *(question, final answer)* is stored and background jobs start:
   session label, dialog map filter, memory step.

## Skill (`handlers/skills.rs::run_skill`)

An isolated loop: system prompt + skill prompt + agent prompt + the task text. Tools: **only the agent's own**
(schemas fetched over IPC once, cached until `osy refresh`). No history.

- Tool errors go back to the model as results.
- `skill_max_iterations` or the token budget turns the last step into a no-tools step: the model reports what it has.
- An identical call (tool + arguments) runs at most `max_identical_calls` times.
- The first answer without tool calls is the result.

## Tool call (`handlers/tools.rs::handle_tool`)

`POST .../call/{tool}` over the Unix socket; the response is an `Event` stream.

- Agent unreachable → `agent.ensure()` and **one** retry.
- `Answer` accumulates into the result; `Thinking` goes to the client; `Dialog` is relayed to the client (300 s) and its answer returned to the agent;
  an agent `Error` becomes `Tool error: ...`.
- Secret placeholders `{{secret:…}}` are replaced with real values right before the call and masked again in the result.
- Arguments named `password`, `token`, `api_key`… show as `***` in logs and statuses.

## `run_command`

`run_command { kind, code }`, `kind` = `shell` or `python`. The tool sends `Dialog::Script` and waits for the CLI (up to 300 s for confirmation plus run time).
The model has no switch to skip confirmation; the CLI classifies the script itself ([script-guard.md](script-guard.md)).

Result for the model: `exit_code`, `stdout`, `stderr`; each stream is cut to 6000 characters (first quarter + last three quarters, the cut is marked).
Declined, not started or timed-out commands return `The command did not complete: <reason>`.

## Cost of scenarios

| Scenario | LLM calls |
|---|---|
| Plain question | 1 completion (+1 embedding if facts are searched). No memory step |
| One action through a skill (direct finalize) | plan 1 + skill ≥ 2, then 1 small background memory call |
| Same with `finalize = "llm"` | plan 1 + skill ≥ 2 + control 1, + memory |
| Calculation or command | `run_command` round + answer round; no memory step by default |
| 2nd exchange of an untitled session | +1 small background call (label), once |
| `osy <skill>.<tool>` | 0 |

## Self-healing

An error of execution is an observation for the model, not an exception. A human is asked only when no plan can be obtained.

| Level | Where | Catches | Reaction |
|---|---|---|---|
| L0 agent process | `handlers/tools.rs` | IPC request failed | `ensure()` + one retry, else L1 |
| L1 tool | `handlers/tools.rs`, `tools/mod.rs` | tool error, bad arguments, unknown tool, declined command | error text is the tool result; the model fixes the call |
| L2 skill model | `handlers/skills.rs` | request error, broken stream, empty answer | pause 0.4 s → 6.4 s, retry (`max_retries` in a row, `max_total_errors` per run); fatal errors are not retried; then `fallback_model` once |
| L3 whole skill | `tools/skill.rs` | skill failed | error becomes the `use_skill` result; the orchestrator retries differently or reports |
| L4 orchestrator model | `handlers/query.rs` | same errors while planning | retry + fallback model; then `Dialog::Confirm`: "yes" repeats the iteration |
| L5 control round | `control_prompt` | results with errors | one corrected retry or an honest failure report |

- A closed client connection stops everything; agents die with the kernel.
- `utils::classify_error` is heuristic (by message text): 401/402/403/404, "invalid api key", "insufficient_quota",
  "maximum context length", "model not found" are fatal (hint, no retry); 429, 5xx, timeouts and dropped streams are retried.
- Iteration limits end with a last step **without tools** where the model reports what was done and what failed.
- Known gaps: errors are classified by text (no typed errors in `anylm`); a skill answering "from memory" is prevented only by its prompt.
