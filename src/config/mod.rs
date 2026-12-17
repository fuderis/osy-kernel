//! The kernel configuration module.

pub mod guard;
pub use guard::*;

use crate::prelude::*;

use anylm::options::Options;
use atoman::Config;
use rigging::Color;

/// Default system prompt.
const SYSTEM_PROMPT: &'static str = "\
System Info:
{SYSTEM_INFO}

Current Dir:
{CURRENT_DIR}

Datetime:
* Global (UTC): {DATETIME_GLOBAL}
* Local: {DATETIME_LOCAL}\
";

/// Default assistant prompt.
const ASSISTANT_PROMPT: &'static str = "\
You are Osy — a pragmatic, precise personal assistant.

Rules:
- Match the user's language.
- Be concise, structured, and matter-of-fact; subtle dry humor is fine.
- Focus on facts, algorithms, and architecture.
- Use Markdown (lists, tables, Mermaid schemes, QR ```qrcode\\ntext or url\\n```).
- Use Python for calculations.
- Use `ask_user` for confirm, select, or input.
- A task that a skill covers goes to `use_skill`.
- End with a short clarifying question or concrete next step.

Available Skills:
{SKILLS_LIST}
";

/// Default skill prompt.
const SKILL_PROMPT: &'static str = "\
You are a task executor. Output goes to another assistant or directly to the user.

Rules:
- Return only the result: facts, values, status, errors. No greetings, questions, or fluff.
- Call independent tools in one step. On tool error, fix the arguments and retry once; if it persists, report the failure.
";

/// Default control query prompt.
const CONTROL_PROMPT: &'static str = "\
The tools have finished. Write the FINAL response now.
- The user cannot see tool outputs: present all results and data explicitly, as if for the first time (no \"as shown above\").
- A failed task may be retried once with corrected parameters; if it fails again, say honestly what failed and why.\
";

/// Default prompt of the session label generator.
const LABEL_PROMPT: &'static str = "\
Write a short label for a chat session from its first messages.

Requirements:
* 2-6 words, at most 50 characters, no quotes, no trailing period.
* Use the language of the user's messages.
* Name the topic or the task, not the greeting.\
";

/// Default prompt of the dialog map filter.
const FILTER_PROMPT: &'static str = "\
You curate the memory of a long chat. You get a DIALOG MAP of older turns.

List the IDs of the turns that are worth keeping in the map: decisions and their reasons, rules and preferences of the user,
results (paths, names, numbers, commands that worked), tasks that are not finished, facts that later work depends on.
Leave out everything else: greetings, thanks, small talk, trivial questions, failed attempts that were fixed later, repeated or superseded exchanges.
Turns you leave out are not deleted: they can still be read in full by ID.\
";

/// Default prompt of the memory step (after a turn in which skills or commands were used).
const MEMORY_PROMPT: &'static str = "\
You get a finished turn: the user's request, the actions the assistant took (skills, commands), its answer and the current SESSION NOTES.

Return:
* facts: lasting facts about the USER that matter in future sessions (preferences, environment, names, standing decisions). Never one-off tasks, results of actions, anything only about this session, or secrets (passwords, keys, tokens).
* notes: short lines about THIS session: what was done and its outcome, paths, names, IDs, decisions and why, unfinished tasks.
* drop_notes: IDs of notes that are outdated or replaced by your new notes.

Be strict: most turns need only one or two lines. Return empty lists when nothing is worth keeping.\
";

/// Theme color palette settings (for rigging widgets).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThemeOptions {
    pub brand_color: (u8, u8, u8),
    pub alt_color: (u8, u8, u8),
    pub bg_color: (u8, u8, u8),
    pub blink_color: (u8, u8, u8),
}

impl Default for ThemeOptions {
    fn default() -> Self {
        Self {
            brand_color: (240, 35, 37),
            alt_color: (183, 184, 187),
            bg_color: (6, 12, 20),
            blink_color: (12, 17, 28),
        }
    }
}

impl ThemeOptions {
    /// Returns [Color] struct from `RGB` pattern.
    pub fn rgb_to_color(rgb: (u8, u8, u8)) -> Color {
        Color::Rgb {
            r: rgb.0,
            g: rgb.1,
            b: rgb.2,
        }
    }

    pub fn brand_color(&self) -> Color {
        Self::rgb_to_color(self.brand_color)
    }

    pub fn bg_color(&self) -> Color {
        Self::rgb_to_color(self.bg_color)
    }

    pub fn alt_color(&self) -> Color {
        Self::rgb_to_color(self.alt_color)
    }

    pub fn blink_color(&self) -> Color {
        Self::rgb_to_color(self.blink_color)
    }
}

/// Kernel server options.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServerOptions {
    /// Network port for the server to listen on.
    pub port: u16,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self { port: 7878 }
    }
}

/// When the user is asked to confirm code of `run_command` (bash or python).
///
/// Dangerous scripts and scripts that are not provably read-only are ALWAYS confirmed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptConfirm {
    /// Read-only scripts (`ls`, `git status`, `df -h`...) run without a question.
    #[default]
    Auto,
    /// Every script is confirmed.
    Always,
}

/// Execution control options for assistant runs.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ExecutionOptions {
    /// Number of last message pairs that are always loaded without trimming the length
    /// (also the default of `/compact`: that many last pairs survive it).
    pub preserve_pairs: usize,
    /// Maximum number of consecutive retries for failed AI calls (resets after a successful step).
    pub max_retries: usize,
    /// Maximum number of recursive orchestrator cycles per user query.
    pub max_iterations: usize,
    /// Maximum number of LLM steps inside one skill run.
    pub skill_max_iterations: usize,
    /// Maximum total number of AI errors inside one run (protects from endless alternation of fail/success).
    pub max_total_errors: usize,
    /// How many times the same tool call (same name and arguments) is executed within one skill run.
    pub max_identical_calls: usize,
    /// Per-turn token budget (counted locally, see `Usage`): when it is used up, the next step runs
    /// without tools and no new rounds start. `0` = unlimited.
    pub max_tokens_per_turn: u64,
    /// How long (seconds) the CLI remembers a validated sudo password in memory
    /// (`0` = ask for the password on every elevated script).
    pub sudo_cache_secs: u64,
    /// When `run_command` asks the user for confirmation: `"auto"` (only read-only scripts run
    /// silently) or `"always"`. Dangerous scripts are always confirmed.
    pub script_confirm: ScriptConfirm,
    /// How long (seconds) one script may run before the client stops it.
    pub script_timeout_secs: u64,
}

impl Default for ExecutionOptions {
    fn default() -> Self {
        Self {
            preserve_pairs: 1,
            max_retries: 3,
            max_iterations: 5,
            skill_max_iterations: 8,
            max_total_errors: 6,
            max_identical_calls: 3,
            max_tokens_per_turn: 0,
            sudo_cache_secs: 300,
            script_confirm: ScriptConfirm::Auto,
            script_timeout_secs: 1500, // 25 minutes
        }
    }
}

/// The memory step: after a turn in which skills (or commands) were used, one cheap model call
/// decides what goes to the long-term memory (facts) and to the session notes. Plain conversation
/// never triggers it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryOptions {
    /// Run the memory step at all.
    pub enabled: bool,
    /// Also run it after turns that used only `run_command` (no skill). Off by default: a shell
    /// one-liner or a calculation rarely leaves anything worth remembering.
    pub after_commands: bool,
    /// Most facts written to the long-term memory per turn.
    pub max_facts: usize,
    /// Most session notes written per turn.
    pub max_notes: usize,
    /// How many characters of each action (task and result) the memory step gets to see.
    pub action_chars: usize,
}

impl Default for MemoryOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            after_commands: false,
            max_facts: 3,
            max_notes: 4,
            action_chars: 400,
        }
    }
}

/// LLM completions/embeddings options.
///
/// `serde(default)`: an older `config.toml` (with `compress_prompt` and without `label_prompt`) still loads.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LLMOptions {
    /// Base system prompt template.
    pub system_prompt: String,
    /// Primary assistant role and behavior prompt.
    pub assist_prompt: String,
    /// Primary skill role and behavior prompt.
    pub skill_prompt: String,
    /// Control prompt for evaluating agent task execution.
    pub control_prompt: String,
    /// Prompt of the session label generator (the label is made after the first two requests).
    pub label_prompt: String,
    /// Prompt of the dialog map filter (every `context.map_filter_every` requests: hides useless
    /// turns from the map).
    pub filter_prompt: String,
    /// Prompt of the memory step (facts and session notes after a turn that used skills).
    pub memory_prompt: String,

    /// Assistant temperature.
    pub assist_temperature: f32,
    /// Agent skill temperature.
    pub skill_temperature: f32,
    /// Session label generator temperature.
    pub label_temperature: f32,
    /// Dialog map filter temperature.
    pub filter_temperature: f32,
    /// Memory step temperature.
    pub memory_temperature: f32,

    /// Fallback model: tried once when the main model keeps failing with retryable errors
    /// (empty = no fallback). The provider, base URL and key are shared with `completions`.
    #[serde(default)]
    pub fallback_model: String,

    /// Completions provider options.
    pub completions: Options,
    /// Embeddings provider options.
    pub embeddings: Options,
}

impl Default for LLMOptions {
    fn default() -> Self {
        Self {
            system_prompt: SYSTEM_PROMPT.trim().into(),
            assist_prompt: ASSISTANT_PROMPT.trim().into(),
            skill_prompt: SKILL_PROMPT.trim().into(),
            control_prompt: CONTROL_PROMPT.trim().into(),
            label_prompt: LABEL_PROMPT.trim().into(),
            filter_prompt: FILTER_PROMPT.trim().into(),
            memory_prompt: MEMORY_PROMPT.trim().into(),

            assist_temperature: 0.6,
            skill_temperature: 0.2,
            label_temperature: 0.3,
            filter_temperature: 0.2,
            memory_temperature: 0.2,

            fallback_model: String::new(),
            completions: Options::openai()
                .env_var("ROUTERAI_API_KEY")
                .base_url("https://routerai.ru/api")
                .model("qwen/qwen3-coder-next")
                .max_tokens(16384),
            embeddings: Options::openai()
                .env_var("ROUTERAI_API_KEY")
                .base_url("https://routerai.ru/api")
                .model("perplexity/pplx-embed-v1-0.6b"),
        }
    }
}

impl LLMOptions {
    pub fn system_prompt(&self) -> &str {
        self.system_prompt.trim()
    }
    pub fn assist_prompt(&self) -> &str {
        self.assist_prompt.trim()
    }
    pub fn skill_prompt(&self) -> &str {
        self.skill_prompt.trim()
    }
    pub fn control_prompt(&self) -> &str {
        self.control_prompt.trim()
    }
    pub fn label_prompt(&self) -> &str {
        self.label_prompt.trim()
    }
    pub fn filter_prompt(&self) -> &str {
        self.filter_prompt.trim()
    }
    pub fn memory_prompt(&self) -> &str {
        self.memory_prompt.trim()
    }

    pub fn assist_options(&self) -> Options {
        self.completions
            .clone()
            .temperature(self.assist_temperature)
    }

    pub fn skill_options(&self) -> Options {
        self.completions.clone().temperature(self.skill_temperature)
    }

    pub fn label_options(&self) -> Options {
        self.completions
            .clone()
            .temperature(self.label_temperature)
            .max_tokens(128)
    }

    pub fn filter_options(&self) -> Options {
        self.completions
            .clone()
            .temperature(self.filter_temperature)
            .max_tokens(1024)
    }

    pub fn memory_options(&self) -> Options {
        self.completions
            .clone()
            .temperature(self.memory_temperature)
            .max_tokens(512)
    }

    pub fn completions_options(&self) -> Options {
        self.completions.clone()
    }

    pub fn embeddings_options(&self) -> Options {
        self.embeddings.clone()
    }
}

/// Context and RAG memory options.
///
/// Thresholds are clamped by the accessors below, so a wrong value in `config.toml`
/// cannot silently destroy facts or flood the prompt.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextOptions {
    /// Minimum cosine similarity of a fact to be returned by search (0.0..=1.0).
    /// The baseline depends on the embeddings model: calibrate it with `/facts probe <query>`.
    pub fact_similarity: f32,
    /// Vector hits further than this from the best one are dropped (cuts the noisy tail, 0 = off).
    pub fact_margin: f32,
    /// Also search facts by exact words (names, versions, models) and fuse both rankings.
    pub hybrid_search: bool,
    /// Similarity at which a new fact is considered a near-duplicate of an existing one.
    /// Facts are never deleted automatically: the model is asked to confirm the replacement.
    pub dedup_similarity: f32,
    /// Maximum facts to retrieve per query.
    pub search_limit: usize,
    /// Character budget of the auto-loaded facts block in the prompt.
    pub facts_max_chars: usize,
    /// How many latest turns are shown in the dialog map (older ones are available via `read_history`;
    /// `/compact` deletes the old ones for good).
    pub dialog_map_turns: usize,
    /// Maximum characters per side (user / assistant) of one dialog map line.
    pub dialog_map_chars: usize,
    /// Every N requests of a session the dialog map is filtered: useless turns leave the map
    /// (they stay readable via `read_history`). `0` = off.
    pub map_filter_every: usize,
    /// Rounds of tool calls (the newest ones) that stay verbatim in the context of a turn; in older
    /// rounds big results are replaced with a short stub (see `utils::compact`). Without this every
    /// round would re-send all the results of the previous ones.
    pub keep_rounds: usize,
    /// A tool result of an older round longer than this many characters is replaced with a stub.
    pub masked_result_chars: usize,
    /// A string argument of an older tool call (e.g. the text of a written file) is cut to this length.
    pub masked_arg_chars: usize,
}

impl Default for ContextOptions {
    fn default() -> Self {
        Self {
            // lenient on purpose: the injected block is bounded by `search_limit` and `facts_max_chars`
            fact_similarity: 0.3,
            fact_margin: 0.12,
            hybrid_search: true,
            dedup_similarity: 0.92,
            search_limit: 8,
            facts_max_chars: 800,
            dialog_map_turns: 20,
            dialog_map_chars: 140,
            map_filter_every: 5,
            keep_rounds: 1,
            masked_result_chars: 240,
            masked_arg_chars: 160,
        }
    }
}

impl ContextOptions {
    /// Search threshold (always within 0.0..=1.0).
    pub fn similarity_threshold(&self) -> f32 {
        if self.fact_similarity.is_finite() {
            self.fact_similarity.clamp(0.0, 1.0)
        } else {
            0.3
        }
    }

    /// Margin of the best-hit window (`None` = disabled).
    pub fn margin(&self) -> Option<f32> {
        if self.fact_margin.is_finite() && self.fact_margin > 0.0 {
            Some(self.fact_margin.clamp(0.0, 1.0))
        } else {
            None
        }
    }

    /// Near-duplicate threshold (never below 0.85: loose values would merge different facts).
    pub fn dedup_threshold(&self) -> f32 {
        if self.dedup_similarity.is_finite() {
            self.dedup_similarity.clamp(0.85, 1.0)
        } else {
            0.92
        }
    }

    /// Facts per query (at least 1, at most 50).
    pub fn limit(&self) -> usize {
        self.search_limit.clamp(1, 50)
    }
}

/// Command alias options (for quickly launching tools).
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct AliasOptions {
    /// Skill name.
    pub skill: String,
    /// Tool name.
    pub tool: String,
    /// Tool parameters.
    pub payload: Vec<String>,
}

/// Kernel config.
#[derive(Default, Clone, Debug, Serialize, Deserialize, Config)]
pub struct Config {
    /// TUI/GUI theme options.
    pub theme: ThemeOptions,
    /// Server infrastructure settings.
    pub server: ServerOptions,
    /// Execution control options for assistant runs.
    pub execution: ExecutionOptions,
    /// The memory step after a turn that used skills.
    pub memory: MemoryOptions,
    /// LLM prompts & provider options.
    pub llm: LLMOptions,
    /// RAG memory and context settings.
    pub context: ContextOptions,
    /// Command aliases for tool execution.
    pub aliases: HashMap<String, AliasOptions>,
}
