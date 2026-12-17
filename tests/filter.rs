//! Automatic filtering of the dialog map.

use osy::user::filter::{MapFilter, build_request, to_hide};

#[test]
fn hides_what_is_not_kept_but_protects_the_latest() {
    let candidates = [2, 3, 4, 5, 6];
    // 5 and 6 are the last two: protected even though the model dropped them
    assert_eq!(to_hide(&candidates, &[3]), vec![2, 4]);
    assert_eq!(to_hide(&candidates, &[2, 3, 4]), Vec::<usize>::new());
    assert_eq!(to_hide(&[7, 8], &[]), Vec::<usize>::new());
    assert_eq!(to_hide(&[], &[1]), Vec::<usize>::new());
}

#[test]
fn hidden_set_stays_sorted_and_unique() {
    let mut f = MapFilter::default();
    f.hide([5, 1, 3]);
    f.hide([3, 9]);
    assert_eq!(f.hidden, vec![1, 3, 5, 9]);
    assert!(f.is_hidden(5) && !f.is_hidden(4));
    assert_eq!(f.hidden_before(4), 2);
    assert_eq!(f.hidden_before(100), 4);
}

#[test]
fn compaction_renumbers_the_hidden_turns() {
    let mut f = MapFilter {
        hidden: vec![0, 2, 5, 8],
        checked_at: 10,
    };
    f.shift(3);
    assert_eq!(f.hidden, vec![2, 5]);
    assert_eq!(f.checked_at, 7);

    f.shift(100);
    assert!(f.hidden.is_empty());
    assert_eq!(f.checked_at, 0);
}

#[test]
fn a_run_is_due_every_n_turns() {
    let f = MapFilter {
        hidden: vec![],
        checked_at: 10,
    };
    assert!(!f.due(19, 10));
    assert!(f.due(20, 10));
    assert!(!f.due(1000, 0), "0 turns the filter off");
    assert!(MapFilter::default().due(10, 10));
}

#[test]
fn request_lists_the_turns() {
    let lines = vec![(1, "[1] a -> b".to_owned()), (2, "[2] c -> d".to_owned())];
    let text = build_request(&lines);
    assert!(text.starts_with("DIALOG MAP"));
    assert!(text.ends_with("[1] a -> b\n[2] c -> d"));
    assert!(!text.contains("NOTES"));
}
