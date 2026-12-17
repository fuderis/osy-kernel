//! Long-term facts: the text that is embedded, and the quality metrics of `osy facts eval`.

use osy::{
    commands::{aggregate, score_case},
    user::embedding_text,
};

#[test]
fn embedding_text_appends_tags_on_a_new_line() {
    let tags = vec!["rust".to_owned(), " ".to_owned(), "neovim".to_owned()];
    assert_eq!(
        embedding_text(" User codes in Rust ", &tags),
        "User codes in Rust\nrust, neovim"
    );
}

#[test]
fn embedding_text_without_tags_is_plain_text() {
    assert_eq!(embedding_text("  hello ", &[]), "hello");
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|i| i.to_string()).collect()
}

#[test]
fn perfect_hit_has_full_recall_and_rank_one() {
    let score = score_case(&s(&["rtx 4070"]), &s(&["User has an RTX 4070 card"]));
    assert_eq!(score.recall, Some(1.0));
    assert_eq!(score.reciprocal_rank, Some(1.0));
    assert!(!score.noisy);
}

#[test]
fn late_hit_and_noise_are_measured() {
    let score = score_case(
        &s(&["neovim"]),
        &s(&["User likes tea", "User edits code in Neovim"]),
    );
    assert_eq!(score.recall, Some(1.0));
    assert_eq!(score.reciprocal_rank, Some(0.5));
    assert!(score.noisy);
    assert_eq!(score.injected, 2);
}

#[test]
fn miss_scores_zero() {
    let score = score_case(&s(&["cat", "dog"]), &s(&["User has a cat"]));
    assert_eq!(score.recall, Some(0.5));

    let none = score_case(&s(&["cat"]), &[]);
    assert_eq!(none.recall, Some(0.0));
    assert_eq!(none.reciprocal_rank, Some(0.0));
    assert!(!none.noisy);
}

#[test]
fn negative_cases_count_any_injection_as_noise() {
    assert!(!score_case(&[], &[]).noisy);
    let noisy = score_case(&[], &s(&["something"]));
    assert!(noisy.noisy);
    assert_eq!(noisy.recall, None);
}

#[test]
fn aggregates_only_positive_cases_for_recall() {
    let scores = vec![
        score_case(&s(&["a"]), &s(&["a fact"])),
        score_case(&s(&["b"]), &[]),
        score_case(&[], &s(&["junk"])),
    ];
    let m = aggregate(&scores);
    assert_eq!(m.cases, 3);
    assert!((m.recall - 0.5).abs() < 1e-9);
    assert!((m.mrr - 0.5).abs() < 1e-9);
    assert!((m.noise_rate - 1.0 / 3.0).abs() < 1e-9);
}
