//! The memory step: when it runs, what it sees, how its answer is limited.

use osy::{
    config::MemoryOptions,
    memory::{ActionKind, MemoryRecord, Trace, build_request, is_due, limit},
    user::SessionNotes,
};

fn skill_turn() -> Trace {
    let trace = Trace::new();
    trace.skill("files", "read Cargo.toml", "version = 0.31", false);
    trace
}

#[test]
fn plain_conversation_never_triggers_the_step() {
    let options = MemoryOptions::default();
    assert!(!is_due(&Trace::new(), &options));
}

#[test]
fn a_skill_triggers_it_and_a_command_only_when_configured() {
    let options = MemoryOptions::default();
    assert!(is_due(&skill_turn(), &options));

    let commands = Trace::new();
    commands.command("shell", "ls", "exit_code: 0", false);
    assert!(!is_due(&commands, &options));
    assert!(is_due(
        &commands,
        &MemoryOptions {
            after_commands: true,
            ..options.clone()
        }
    ));

    let off = MemoryOptions {
        enabled: false,
        ..options
    };
    assert!(!is_due(&skill_turn(), &off));
}

#[test]
fn clones_of_a_trace_share_the_actions() {
    let a = Trace::new();
    let b = a.clone();
    b.skill("s", "task", "done", false);
    assert!(a.has(ActionKind::Skill) && !a.has(ActionKind::Command));
    assert_eq!(a.actions().len(), 1);
}

#[test]
fn the_request_shows_the_turn_and_the_numbered_notes() {
    let trace = skill_turn();
    trace.skill("media", "play x", "boom", true);

    let mut notes = SessionNotes::default();
    notes.push("project is in ~/osy", false);
    notes.push("use tabs", true);

    let text = build_request(
        "what is the version?",
        "It is 0.31.",
        &trace.actions(),
        &notes,
        &MemoryOptions::default(),
    );

    assert!(text.starts_with("USER REQUEST:\nwhat is the version?"));
    assert!(text.contains("1. skill `files` (ok)"));
    assert!(text.contains("2. skill `media` (FAILED)"));
    assert!(text.contains("task: read Cargo.toml"));
    assert!(text.contains("ASSISTANT ANSWER:\nIt is 0.31."));
    assert!(text.ends_with("[1] project is in ~/osy\n[2] (pinned) use tabs"));
}

#[test]
fn long_results_are_cut_and_underscores_survive() {
    let trace = Trace::new();
    trace.skill("files", "write my_file.rs", &"x".repeat(5000), false);
    let options = MemoryOptions {
        action_chars: 50,
        ..Default::default()
    };

    let text = build_request("q", "a", &trace.actions(), &SessionNotes::default(), &options);
    assert!(text.contains("my_file.rs"), "markdown stripping would eat the underscore");
    assert!(text.len() < 600, "{}", text.len());
    assert!(text.ends_with("(none)"));
}

#[test]
fn the_answer_of_the_model_is_never_trusted_to_count() {
    let options = MemoryOptions {
        max_facts: 2,
        max_notes: 1,
        ..Default::default()
    };
    let record = MemoryRecord {
        facts: vec!["a".into(), "  ".into(), "b".into(), "c".into(), "ы".repeat(1000)],
        notes: vec!["n1".into(), "n2".into()],
        drop_notes: vec![1],
    };

    let record = limit(record, &options);
    assert_eq!(record.facts, vec!["a", "b"]);
    assert_eq!(record.notes, vec!["n1"]);
    assert_eq!(record.drop_notes, vec![1]);

    let long = limit(
        MemoryRecord {
            facts: vec!["ы".repeat(1000)],
            ..Default::default()
        },
        &MemoryOptions::default(),
    );
    assert_eq!(long.facts[0].chars().count(), 300);
}
