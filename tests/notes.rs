//! Session notes (local to a session, written by the memory step, edited by the user).

use osy::user::{
    SessionNotes,
    note::{NOTE_MAX_CHARS, NOTES_MAX, Push},
};

fn notes(texts: &[&str]) -> SessionNotes {
    let mut n = SessionNotes::default();
    n.apply(texts.iter().map(|t| t.to_string()).collect(), &[]);
    n
}

#[test]
fn adds_trims_and_skips_duplicates_and_empty() {
    let mut n = SessionNotes::default();
    let out = n.apply(vec![" a ".into(), "a".into(), "  ".into(), "b".into()], &[]);
    assert_eq!(out.added, 2);
    assert!(!out.full);
    assert_eq!(n.items.len(), 2);
    assert_eq!(n.items[0].text, "a");
}

#[test]
fn ids_are_not_reused_after_drop() {
    let mut n = notes(&["a", "b"]);
    n.apply(vec![], &[2]);
    n.apply(vec!["c".into()], &[]);
    let ids: Vec<u16> = n.items.iter().map(|x| x.id).collect();
    assert_eq!(ids, vec![1, 3]);
}

#[test]
fn overflow_is_reported_not_an_error() {
    let mut n = SessionNotes::default();
    let many: Vec<String> = (0..NOTES_MAX + 1).map(|i| format!("note {i}")).collect();
    let out = n.apply(many, &[]);
    assert!(out.full);
    assert_eq!(out.added, NOTES_MAX);

    // after dropping one, the add goes through
    let out = n.apply(vec!["fresh".into()], &[1]);
    assert!(!out.full);
    assert_eq!(out.added, 1);
    assert_eq!(n.items.len(), NOTES_MAX);
}

#[test]
fn note_text_is_truncated_by_chars() {
    let mut n = SessionNotes::default();
    n.apply(vec!["ы".repeat(NOTE_MAX_CHARS + 50)], &[]);
    assert_eq!(n.items[0].text.chars().count(), NOTE_MAX_CHARS);
}

#[test]
fn prompt_block_is_empty_without_notes() {
    assert!(SessionNotes::default().prompt_block().is_empty());
    let block = notes(&["tables only"]).prompt_block();
    assert!(block.contains("* tables only"));
    // the model reads notes as plain lines: IDs are for the memory step and the user only
    assert!(!block.contains("[1]"));
}

#[test]
fn the_memory_step_sees_ids_and_pins() {
    let mut n = notes(&["a", "b"]);
    n.set_pinned(2, true);
    assert_eq!(n.numbered(), "[1] a\n[2] (pinned) b");
}

#[test]
fn the_memory_step_cannot_drop_a_pinned_note() {
    let mut n = notes(&["keep me", "drop me"]);
    assert!(n.set_pinned(1, true));

    let out = n.apply(vec![], &[1, 2]);
    assert_eq!(out.dropped, 1);
    assert_eq!(out.pinned_kept, 1);
    assert_eq!(n.items.len(), 1);
    assert_eq!(n.items[0].text, "keep me");
}

#[test]
fn the_user_can_remove_a_pinned_note() {
    let mut n = notes(&["a"]);
    n.set_pinned(1, true);
    assert!(n.remove(1));
    assert!(!n.remove(1));
}

#[test]
fn a_notebook_of_pinned_notes_has_no_room_left() {
    let mut n = SessionNotes::default();
    for i in 0..NOTES_MAX {
        n.push(&format!("n{i}"), true);
    }
    assert_eq!(n.push("more", false), Push::Full);
    let out = n.apply(vec!["more".into()], &[]);
    assert!(out.full);
}

#[test]
fn clear_removes_everything_but_ids_keep_counting() {
    let mut n = notes(&["a", "b"]);
    n.set_pinned(1, true);
    n.clear();
    assert!(n.items.is_empty());
    assert_eq!(n.push("c", false), Push::Added(3));
}

#[test]
fn notes_without_the_pinned_field_still_load() {
    let json =
        r#"{"next_id":1,"items":[{"id":1,"text":"a","created_at":"2026-01-01T00:00:00Z"}]}"#;
    let n: SessionNotes = serde_json::from_str(json).unwrap();
    assert!(!n.items[0].pinned);
}
