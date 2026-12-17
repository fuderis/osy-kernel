//! The tools of the orchestrator: `use_skill`, `run_command`, `ask_user`, `read_history`, `web_search`.

use anylm::{IntoSchema, Tool};
use osy::{
    Manager,
    config::Config,
    memory::Trace,
    tools::{
        self, CommandAction, CommandKind, UseSkill,
        command::{clip, format_result, succeeded},
    },
    utils::{text_tokens, tools_tokens},
};
use osy_share::{CommandResult, Event, SessionId};
use pearce::Bytes;
use tokio::sync::mpsc;

fn names(tools: &[Tool]) -> Vec<String> {
    tools.iter().map(|t| t.name.clone()).collect()
}

fn result(stdout: &str, stderr: &str, exit_code: i16, success: bool) -> CommandResult {
    CommandResult {
        stdout: stdout.into(),
        stderr: stderr.into(),
        exit_code,
        success,
    }
}

#[test]
fn the_orchestrator_has_exactly_its_five_tools() {
    assert_eq!(
        names(&tools::tools_list()),
        ["use_skill", "run_command", "ask_user", "read_history", "web_search"]
    );
    // the same list reaches the model through the manager
    assert_eq!(names(&Manager::get_tools()), names(&tools::tools_list()));

    // the memory tools and the notes tool are gone: the kernel writes memory itself
    let all = names(&tools::tools_list());
    for gone in ["search_fact", "remember_fact", "apply_notes"] {
        assert!(!all.contains(&gone.to_owned()), "{gone}");
    }
}

#[test]
fn web_search_is_always_offered() {
    // no config flag: the stub is part of the toolset
    assert!(names(&tools::tools_list()).contains(&"web_search".to_owned()));
}

#[test]
fn only_the_direct_tools_are_run_by_run_tool() {
    for name in ["run_command", "ask_user", "read_history", "web_search"] {
        assert!(tools::is_direct_tool(name), "{name}");
    }
    // a skill is run by the skill loop, not by `run_tool`
    assert!(!tools::is_direct_tool("use_skill"));
    assert!(!tools::is_direct_tool("remember_fact"));
}

#[test]
fn only_commands_wait_for_a_question_of_the_same_step() {
    assert!(tools::is_gated("run_command"));
    for name in ["ask_user", "read_history", "web_search", "use_skill", "unknown"] {
        assert!(!tools::is_gated(name), "{name}");
    }
}

#[test]
fn the_fixed_cost_of_a_request_stays_small() {
    // The schemas and prompts are sent with EVERY request: raise these limits only on purpose.
    assert!(tools_tokens(&tools::tools_list()) <= 1000);

    let cfg = Config::default();
    assert!(text_tokens(&cfg.llm.assist_prompt()) <= 330);
    assert!(text_tokens(cfg.llm.skill_prompt()) <= 100);
    assert!(text_tokens(cfg.llm.control_prompt()) <= 80);
    assert!(text_tokens(cfg.llm.memory_prompt()) <= 220);
}

#[test]
fn use_skill_answers_directly_unless_the_model_asks_otherwise() {
    let action = |finalize: Option<&str>| UseSkill {
        tool_call_id: String::new(),
        skill: "s".into(),
        query: "q".into(),
        finalize: finalize.map(str::to_owned),
    };

    assert!(action(None).is_direct());
    assert!(action(Some("direct")).is_direct());
    assert!(action(Some("whatever")).is_direct());
    assert!(!action(Some(" LLM ")).is_direct());
}

#[test]
fn command_kind_is_shell_or_python_only() {
    let a: CommandAction = serde_json::from_str(r#"{"kind":"python","code":"print(1)"}"#).unwrap();
    assert_eq!(a.kind, CommandKind::Python);

    for (raw, kind) in [
        ("shell", CommandKind::Shell),
        ("bash", CommandKind::Shell),
        ("sh", CommandKind::Shell),
        ("py", CommandKind::Python),
    ] {
        let a: CommandAction =
            serde_json::from_str(&format!(r#"{{"kind":"{raw}","code":"x"}}"#)).unwrap();
        assert_eq!(a.kind, kind, "{raw}");
    }

    // files are a skill now
    for raw in ["file", "files", "ruby", "cmd"] {
        let text = format!(r#"{{"kind":"{raw}","code":"x"}}"#);
        assert!(serde_json::from_str::<CommandAction>(&text).is_err(), "{raw}");
    }
    assert!(serde_json::from_str::<CommandAction>(r#"{"code":"x"}"#).is_err());
}

#[test]
fn the_schema_offers_two_kinds() {
    let schema = serde_json::to_string(&CommandAction::schema()).unwrap();
    for kind in ["shell", "python"] {
        assert!(schema.contains(&format!("\"{kind}\"")), "{kind}: {schema}");
    }
    assert!(!schema.contains("\"file\""), "{schema}");
}

#[test]
fn clip_keeps_head_and_tail() {
    assert_eq!(clip("short", 100), "short");

    let text: String = ('a'..='z').cycle().take(1000).collect();
    let clipped = clip(&text, 100);
    assert!(clipped.starts_with(&text[..25]));
    assert!(clipped.ends_with(&text[925..]));
    assert!(clipped.contains("900 characters omitted"));
}

#[test]
fn clip_is_utf8_safe() {
    let text = "ы".repeat(500);
    assert!(clip(&text, 100).contains("400 characters omitted"));
}

#[test]
fn refusals_are_explained() {
    let out = format_result(&result("", "The user declined.", -1, false));
    assert_eq!(out, "The command did not complete: The user declined.");
    assert!(!succeeded(&out));
}

#[test]
fn normal_result_has_exit_code_and_streams() {
    let out = format_result(&result("hi\n", "warn\n", 2, false));
    assert_eq!(out, "exit_code: 2\nstdout:\nhi\nstderr:\nwarn");
    assert!(!succeeded(&out));

    let out = format_result(&result("", "", 0, true));
    assert!(out.contains("(no output)"));
    assert!(succeeded(&out));
}

async fn run(name: &str, args: &str) -> (String, Vec<Event>) {
    let (tx, mut rx) = mpsc::channel::<Bytes>(64);
    let trace = Trace::new();
    let text = tools::run_tool(&tx, SessionId::new(7), name, args, &trace).await;
    drop(tx);

    let mut events = vec![];
    while let Some(bytes) = rx.recv().await {
        events.push(serde_json::from_slice(&bytes).unwrap());
    }
    (text, events)
}

#[tokio::test]
async fn bad_calls_become_text_for_the_model() {
    let (text, events) = run("nonsense", "{}").await;
    assert!(text.starts_with("Unknown tool `nonsense`") && text.contains("ask_user"), "{text}");
    assert!(events.is_empty());

    // the removed memory tools are unknown now
    for old in ["remember_fact", "search_fact", "apply_notes"] {
        let (text, _) = run(old, "{}").await;
        assert!(text.starts_with("Unknown tool"), "{old}: {text}");
    }

    let (text, _) = run("run_command", "{not json").await;
    assert!(text.contains("not valid JSON"), "{text}");

    // a missing field: the handler is never reached, the model gets the reason
    let (text, _) = run("run_command", r#"{"code":"ls"}"#).await;
    assert!(text.starts_with("Tool error:") && text.contains("kind"), "{text}");

    // a file command is no longer a command
    let (text, _) = run("run_command", r#"{"kind":"file","code":"read a.txt"}"#).await;
    assert!(text.starts_with("Tool error:"), "{text}");
}

#[tokio::test]
async fn empty_arguments_are_answered_without_the_client() {
    let (text, events) = run("run_command", r#"{"kind":"shell","code":"  "}"#).await;
    assert_eq!(text, "Tool error: `code` must not be empty.");
    assert!(events.is_empty());

    let (text, _) = run("web_search", r#"{"query":"  "}"#).await;
    assert_eq!(text, "Tool error: `query` must not be empty.");
}

#[tokio::test]
async fn web_search_is_a_stub_that_tells_the_model_not_to_retry() {
    let (text, events) = run("web_search", r#"{"query":"rust 2026"}"#).await;
    assert!(text.contains("0 results") && text.contains("Do not retry"), "{text}");
    // only a status line for the user
    assert!(matches!(events.as_slice(), [Event::Thinking(_)]), "{events:?}");
}

#[tokio::test]
async fn ask_user_rejects_bad_requests_without_bothering_the_user() {
    for (args, expect) in [
        (r#"{"kind":"confirm","prompt":"  "}"#, "Tool error"),
        (r#"{"kind":"dance","prompt":"q?"}"#, "unknown kind"),
        (r#"{"kind":"select","prompt":"q?","options":["only one"," "]}"#, "needs 2-12"),
    ] {
        let (text, events) = run("ask_user", args).await;
        assert!(text.contains(expect), "{args}: {text}");
        assert!(events.is_empty(), "no dialog must have been sent: {args}");
    }
}

#[tokio::test]
async fn read_history_of_an_unknown_session_is_text_for_the_model() {
    let (text, _) = run("read_history", r#"{"index":0}"#).await;
    assert!(text.starts_with("Failed to read history"), "{text}");

    let (text, _) = run("read_history", r#"{"index":"x"}"#).await;
    assert!(text.starts_with("Tool error:"), "{text}");
}
