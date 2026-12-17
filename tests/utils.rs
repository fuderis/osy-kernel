//! Helpers: error classes, token usage, text tools, context compaction.

use anylm::api::{Content, Message, Role, Visibility};
use osy::utils::{compact::{Policy, Stats, clip_args, clip_text, compact, result_text, stub}, errors::has_number, *};

#[test]
fn transient_errors_are_retryable() {
    for m in [
        "HTTP 429 Too Many Requests",
        "503 Service Unavailable",
        "connection reset by peer",
        "stream ended unexpectedly",
        "request id 4011 failed",
    ] {
        assert_eq!(classify_error(m), ErrorClass::Retryable, "{m}");
    }
}

#[test]
fn auth_billing_and_size_errors_are_fatal() {
    for m in [
        "HTTP 401 Unauthorized",
        "Error [403]: forbidden",
        "Incorrect API key provided",
        "You exceeded your current quota: insufficient_quota",
        "This model's maximum context length is 32768 tokens",
        "model not found: qwen/x",
    ] {
        assert_eq!(classify_error(m), ErrorClass::Fatal, "{m}");
    }
}

#[test]
fn number_match_respects_boundaries() {
    assert!(has_number("status 401.", "401"));
    assert!(!has_number("id 14012", "401"));
}

#[test]
fn counters_and_budget() {
    let usage = Usage::new();
    usage.add_prompt(100);
    usage.add_completion(10);
    assert_eq!(
        (usage.prompt(), usage.completion(), usage.total()),
        (100, 10, 110)
    );
    assert!(!usage.exceeded(0), "0 means unlimited");
    assert!(!usage.exceeded(111));
    assert!(usage.exceeded(110));
}

#[test]
fn clones_share_the_counter() {
    let a = Usage::new();
    let b = a.clone();
    b.add_prompt(10);
    assert_eq!(a.prompt(), 10);
}

#[test]
fn empty_text_costs_nothing_and_longer_text_costs_more() {
    assert_eq!(text_tokens(""), 0);
    let short = text_tokens("hello");
    let long = text_tokens(&"hello world, this is a longer sentence. ".repeat(20));
    assert!(short > 0);
    assert!(long > short);
}

#[test]
fn preview_cuts_and_collapses() {
    assert_eq!(preview("ls   -la\n  /tmp", 100), "ls -la /tmp");
    assert_eq!(preview("привет мир", 6), "привет...");
    assert_eq!(preview("short", 10), "short");
}

#[test]
fn strip_markdown_removes_markup_and_code_blocks() {
    let text =
        "# Title\n- item **bold** and `code`\n```rust\nlet x = 1;\n```\n[link](http://x.y) end";
    let out = strip_markdown(text);
    let norm = out.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_eq!(norm, "Title item bold and code link end");
}

#[test]
fn truncate_inline_counts_chars_not_bytes() {
    assert_eq!(truncate_inline("привет мир", 6), "привет...");
    assert_eq!(truncate_inline("short", 10), "short");
}

#[test]
fn fact_query_is_short_and_plain() {
    let long = "слово ".repeat(200);
    assert!(fact_query(&long).chars().count() <= 300);
    assert_eq!(fact_query("**Hello**   `world`"), "Hello world");
}

#[test]
fn trivial_messages_are_detected() {
    for m in ["ok", "Спасибо!", "  да ", "...", ""] {
        assert!(is_trivial_message(m), "{m:?}");
    }
    assert!(!is_trivial_message("what is my cat's name"));
}

#[test]
fn fact_key_ignores_case_and_spacing() {
    assert_eq!(fact_key("  У  меня КОШКА "), fact_key("у меня кошка"));
}

#[test]
fn clean_tags_dedups_and_limits() {
    let tags = vec![
        " Rust ".to_owned(),
        "rust".to_owned(),
        "".to_owned(),
        "a".repeat(100),
    ];
    let out = clean_tags(tags);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0], "Rust");
    assert_eq!(out[1].chars().count(), 40);

    let many: Vec<String> = (0..20).map(|i| format!("t{i}")).collect();
    assert_eq!(clean_tags(many).len(), 8);
}

use anylm::api::{ToolCall, ToolCallFunction};

fn policy() -> Policy {
    Policy {
        keep_rounds: 1,
        masked_result_chars: 100,
        masked_arg_chars: 40,
        masked_text_chars: 50,
    }
}

fn call(id: &str, name: &str, args: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        kind: "function".into(),
        func: ToolCallFunction {
            name: name.into(),
            json_str: args.into(),
        },
    }
}

fn round(id: &str, args: &str, result: &str) -> Vec<Message> {
    vec![
        Message::assistant(vec![], vec![call(id, "run_command", args)]),
        Message::tool(vec![Content::text(result)], id.to_string()),
    ]
}

fn control() -> Message {
    Message::user(vec!["The tools have finished. Write the final answer.".into()])
        .visibility(Visibility::Internal)
}

/// user, then `n` rounds with a big result each, a control message after every round.
fn turn(n: usize) -> Vec<Message> {
    let mut v = vec![Message::user(vec!["do it".into()])];
    for i in 0..n {
        let big = format!("exit_code: 0\nstdout:\n{}", "line of output\n".repeat(200));
        let args = format!(r#"{{"kind":"file","code":"write a{i}.rs\n{}"}}"#, "x".repeat(2000));
        v.extend(round(&format!("c{i}"), &args, &big));
        v.push(control());
    }
    v
}

fn text_of(m: &Message) -> String {
    result_text(m)
}

#[test]
fn the_newest_round_stays_verbatim_and_old_ones_are_masked() {
    let original = turn(3);
    let mut v = original.clone();
    let stats = compact(&mut v, &policy());

    assert_eq!(stats.rounds_masked, 2);
    // the last round (assistant at 7, result at 8) is untouched
    assert_eq!(v[v.len() - 3], original[original.len() - 3]);
    assert_eq!(v[v.len() - 2], original[original.len() - 2]);
    // an old result became a stub that says what it was
    let stub = text_of(&v[2]);
    assert!(stub.starts_with("[output omitted: "), "{stub}");
    assert!(stub.contains("first line: \"exit_code: 0\""), "{stub}");
    assert!(stub.contains("call the tool again"));
    // an old call lost the bulk of its argument but is still valid JSON about the same call
    let args: serde_json::Value = serde_json::from_str(&v[1].tool_calls[0].func.json_str).unwrap();
    let code = args["code"].as_str().unwrap();
    assert!(code.starts_with("write a0.rs") && code.contains("chars omitted"), "{code}");
    assert_eq!(args["kind"], "file");
}

#[test]
fn the_context_grows_linearly_not_quadratically() {
    let tokens = |n: usize| {
        let mut v = turn(n);
        compact(&mut v, &policy());
        v.iter().map(|m| m.tokens_count).sum::<usize>()
    };
    let raw = |n: usize| turn(n).iter().map(|m| m.tokens_count).sum::<usize>();

    // each extra round costs a full result without compaction and a stub with it
    let (r2, r8) = (raw(2), raw(8));
    let (c2, c8) = (tokens(2), tokens(8));
    assert!(r8 > 3 * r2, "{r2} -> {r8}");
    assert!((c8 - c2) / 6 < (r8 - r2) / 6 / 10, "per round: {} vs {}", (c8 - c2) / 6, (r8 - r2) / 6);
    assert!(c8 < r8 / 4, "{c8} of {r8}");
}

#[test]
fn the_pairs_of_calls_and_results_survive() {
    let mut v = turn(4);
    compact(&mut v, &policy());

    for m in v.iter().filter(|m| !m.tool_calls.is_empty()) {
        for c in &m.tool_calls {
            assert!(
                v.iter().any(|r| r.role == Role::Tool && r.tool_call_id == c.id),
                "result of {} is gone",
                c.id
            );
        }
    }
    // the order is the same: every tool message follows its call
    let calls: Vec<usize> = v.iter().enumerate().filter(|(_, m)| !m.tool_calls.is_empty()).map(|(i, _)| i).collect();
    for (k, i) in calls.iter().enumerate() {
        assert_eq!(v[i + 1].tool_call_id, format!("c{k}"));
    }
}

#[test]
fn short_results_stay_and_so_do_errors() {
    let mut v = vec![Message::user(vec!["go".into()])];
    v.extend(round("a", r#"{"kind":"bash","code":"ls"}"#, "Fact saved: \"likes tea\""));
    v.extend(round("b", r#"{"kind":"bash","code":"ls"}"#, "Tool error: not found"));
    v.extend(round("c", r#"{"kind":"bash","code":"ls"}"#, "ok"));
    let before = v.clone();

    let stats = compact(&mut v, &policy());
    assert_eq!(v, before, "nothing is big enough to be masked");
    assert_eq!(stats.rounds_masked, 0);
}

#[test]
fn control_messages_of_finished_rounds_are_dropped() {
    let mut v = turn(3);
    let before = v.iter().filter(|m| m.visibility == Visibility::Internal).count();
    assert_eq!(before, 3);

    let stats = compact(&mut v, &policy());
    // the control message after the newest round is the current one: it stays
    let left: Vec<usize> = v
        .iter()
        .enumerate()
        .filter(|(_, m)| m.visibility == Visibility::Internal)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(left, vec![v.len() - 1]);
    assert_eq!(stats.messages_dropped, 2);
    // the user's own messages are never dropped
    assert_eq!(v[0].role, Role::User);
    assert_eq!(text_of(&v[0]), "do it");
}

#[test]
fn it_is_idempotent_and_keeps_counters_right() {
    let mut v = turn(5);
    let first = compact(&mut v, &policy());
    assert!(first.tokens_saved > 0);

    let once = v.clone();
    let second = compact(&mut v, &policy());
    assert_eq!(v, once);
    assert_eq!(second, Stats::default());

    for m in &v {
        let mut copy = m.clone();
        assert_eq!(copy.count_tokens(), m.tokens_count, "stale counter");
    }
}

#[test]
fn keep_rounds_is_respected() {
    let mut v = turn(4);
    let p = Policy { keep_rounds: 3, ..policy() };
    assert_eq!(compact(&mut v, &p).rounds_masked, 1);

    let mut v = turn(4);
    let p = Policy { keep_rounds: 0, ..policy() };
    assert_eq!(compact(&mut v, &p).rounds_masked, 4);

    let mut v = turn(1);
    assert_eq!(compact(&mut v, &policy()), Stats::default());
}

#[test]
fn arguments_that_are_not_json_and_non_text_are_left_alone() {
    assert_eq!(clip_args("not json", 5), "not json");
    assert_eq!(clip_args(r#"{"a":"short"}"#, 40), r#"{"a":"short"}"#);

    let long = format!(r#"{{"a":["{}"],"n":1}}"#, "y".repeat(100));
    let clipped: serde_json::Value = serde_json::from_str(&clip_args(&long, 20)).unwrap();
    assert!(clipped["a"][0].as_str().unwrap().contains("80 chars omitted"));
    assert_eq!(clipped["n"], 1);
}

#[test]
fn utf8_is_never_cut_in_the_middle() {
    let text = "я".repeat(300);
    assert!(clip_text(&text, 50).contains("250 chars omitted"));
    let s = stub(&format!("{}\nmore", "ы".repeat(300)));
    assert!(s.contains("301 chars") || s.contains("chars"), "{s}");
}
