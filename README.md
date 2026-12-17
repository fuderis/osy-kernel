<p align="center">
  <img src="https://raw.githubusercontent.com/fuderis/osy-kernel/main/assets/logo.png" alt="Logo" width="80" />
</p>

<h1 align="center">Osy Kernel</h1>
<p align="center">
  <strong>A small AI assistant kernel for everyday tasks: few tools, few tokens, predictable behaviour.</strong><br>
  <code>rust</code> • <code>token-efficient</code> • <code>process-isolated agents</code>
</p>

<img src="https://raw.githubusercontent.com/fuderis/osy-kernel/main/assets/cover.png" alt="Cover" width="100%" />

You chat with one assistant in the terminal. It keeps its context small and does the work through **skills**
(separate agent processes), asking you where it matters.

> ⚠️ **Experimental.** Protocols and internals change often. LanceDB and Sled run inside the kernel process.
> Unix only (Linux, macOS).

## Idea

A model with many tools picks the wrong one. Osy gives the orchestrator five tools and moves everything else into skills.

| Tool | Purpose |
|---|---|
| `use_skill` | Hand a task to a skill (own prompt, own tools; its schemas never enter the orchestrator's context). |
| `run_command` | Runs `shell` or `python` on your machine, checked by the script guard. |
| `ask_user` | Confirm, input, select, secret. |
| `read_history` | Original text of one past turn. |
| `web_search` | Stub until a search backend is connected. |

Skills first; no fitting skill → `run_command`. The kernel owns execution, memory and context; a skill gets only the task text.

<img src="https://raw.githubusercontent.com/fuderis/osy-kernel/main/assets/scheme.png" alt="Scheme" width="100%" />

## Where tokens are saved

* Skill schemas stay out of the orchestrator's context; a test caps the fixed part (tool schemas ≤ 1000 tokens, assist prompt ≤ 330).
* History is the last pair only; a one-line-per-turn **dialog map** replaces transcripts.
* Finished tool rounds are pruned to short stubs.
* One skill answer is returned as is, without an extra model call.
* Memory is written by one small background call, and only after a turn that used skills. Plain chat costs one call.
* `osy <skill>.<tool> key=value` calls a tool with **no** model at all.

## Other properties

* **Star topology.** Agents talk only to the kernel, over Unix sockets.
* **Script guard.** Provably read-only shell and pure Python run silently; everything else asks, dangerous commands ask with a warning.
  Rules: `~/.config/osy/guard.toml`.
* **Memory.** Facts (RAG, hybrid search), per-session notes and rules, custom prompt. The model has no memory tools.
* **Bounded loops.** Retries and iterations are capped; process crashes are repaired; errors become tool results the model can fix.

## Quickstart

Requirements: Rust (2024 edition), `jq`, Linux or macOS.

```bash
git clone https://github.com/fuderis/osy-kernel.git && cd osy-kernel
make install-all
export ROUTERAI_API_KEY=...      # default provider; change it with `osy config`
```

```bash
osy chat                  # full assistant
osy chat -s <skill>       # one isolated skill
osy test.hello name=Bob   # call a tool directly (<skill>.<tool>), no LLM
osy status                # kernel and agents
```

Chat commands: `/notes`, `/rules`, `/prompt`, `/facts`, `/remember`, `/compact [n]`, `/clear`, `/rename`, `/clone`, `/new`, `/remove`, `/help`, `/exit`.
Other commands: `agent list|new`, `server start|stop|restart|status`, `refresh`, `config`, `trace`, `facts eval <cases.jsonl>`.

## Writing an agent

```bash
cd osy-kernel && osy agent new weather "Weather agent"
make install-agent weather
```

```rust
#[derive(Skill, Clone, Copy, Debug, Display, Serialize, Deserialize, Eq, PartialEq, Hash)]
#[serde(rename_all = "snake_case")]
#[display(rename_all = "snake_case")]
pub enum SkillKind {
    /// Current weather and forecasts.
    #[tool(name = "now", description = "Weather for a city.")]
    Weather,
}
```

The macro generates the skill list, tool schemas and dispatch; you write `handle_now`. See [docs/agent-guide.md](docs/agent-guide.md).

## Official agents

* [Osy Media](https://github.com/fuderis/osy-media.git): Local media library (video and audio).
* [Osy Forge](https://github.com/fuderis/osy-forge.git): Development tools and project management.
* [Osy Home](https://github.com/fuderis/osy-home.git): Arduino smart home controller.
* [Osy Infra](https://github.com/fuderis/osy-infra.git): Remote VPS infrastructure management.

Built on: `rigging` (TUI), `anylm` (LLM client), `cistern` (Sled + LanceDB), `pearce` (Axum, Unix sockets, SSE), `atoman` (state, config, logs).

## Docs

| Docs File | Description |
|---|---|
| [Architecture](docs/architecture.md) | Topology, modules, storage, API, config. |
| [Request Flow](docs/request-flow.md) | Orchestrator, skill and tool loops, self-healing. |
| [Memory Context](docs/memory-context.md) | Memory layers, token budget. |
| [Script Guard](docs/script-guard.md) | Command safety, dialogs, secrets, sudo. |
| [Agent Guide](docs/agent-guide.md) | Writing agents. |

Tests: `cargo test` (see [`tests/`](tests)).

## Roadmap

- [x] Isolated agents over Unix sockets, parallel skills.
- [x] Five-tool orchestrator, memory step, session notes and rules.
- [x] Token economy: pruning, dialog map and filter, hybrid fact search.
- [x] Interactive dialogs: confirm, select, prompt, secret.
- [x] Script guard with one rules file (shell/python).
- [ ] Workspace events: client-side file operations and commands.
- [ ] Native web search (Obscura integration).

## Support the project

If Osy is useful to you, you can support its development with TON.
The button opens a ready transfer in Tonkeeper; any TON wallet can also scan or copy the address.

<p align="center">
  <a href="https://app.tonkeeper.com/transfer/UQBq2GVLt_nu6bF8ku0RneWDr_B0AdrBMXVPcRrNmTU6mz65">
    <img src="https://raw.githubusercontent.com/fuderis/osy-kernel/main/assets/donate.png" alt="Donate with TON" width="280" />
  </a>
</p>

<p align="center"><code>UQBq2GVLt_nu6bF8ku0RneWDr_B0AdrBMXVPcRrNmTU6mz65</code></p>

## License

[GNU GPL v3.0](LICENSE.md). A commercial license is available for proprietary products.
Contact: **Bulat Sharipov** ([@fuderis](https://github.com/fuderis) / `synapdrake@ya.ru`).
