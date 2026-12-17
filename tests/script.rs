//! Client-side script execution (`chat::script`).

use osy::chat::{Elevation, Password, cap_tail, confirm_prompt, is_bad_password, run_code, run_script};
use osy_share::ScriptLang;

#[test]
fn password_debug_does_not_leak() {
    let p = Password::new("hunter2");
    assert_eq!(format!("{p:?}"), "Password(***)");
    assert_eq!(p.as_str(), "hunter2");
}

#[test]
fn detects_bad_password_messages() {
    assert!(is_bad_password("sudo: 1 incorrect password attempt"));
    assert!(is_bad_password("Sorry, try again."));
    assert!(!is_bad_password("bash: foo: command not found"));
}

#[test]
fn cap_tail_keeps_the_end_and_char_boundaries() {
    assert_eq!(cap_tail("short".into(), 100), "short");

    let text = "ы".repeat(100); // 200 bytes
    let capped = cap_tail(text, 51);
    assert!(capped.starts_with("[... "));
    assert!(capped.ends_with('ы'));
}

#[test]
fn confirm_prompt_mentions_root_and_code() {
    let p = confirm_prompt("apt update\n", ScriptLang::Shell, true, None);
    assert!(p.contains("root"));
    assert!(p.contains("apt update"));
    assert!(!p.contains("Dangerous"));
    assert!(!confirm_prompt("ls", ScriptLang::Shell, false, None).contains("root"));
    assert!(
        confirm_prompt("rm -rf x", ScriptLang::Shell, false, Some("removes files"))
            .contains("Dangerous")
    );

    let py = confirm_prompt("print(1)", ScriptLang::Python, false, None);
    assert!(py.contains("Python code") && py.contains("```python"));
}

#[tokio::test]
async fn runs_a_plain_script() {
    let res = run_script("echo hi; echo err >&2; exit 3", Elevation::User).await;
    assert_eq!(res.stdout.trim(), "hi");
    assert_eq!(res.stderr.trim(), "err");
    assert_eq!(res.exit_code, 3);
    assert!(!res.success);
}

#[tokio::test]
async fn runs_python_from_stdin() {
    // skipped on a machine without Python
    let res = run_code(
        "print(2**64)\nimport sys\nsys.exit(4)",
        ScriptLang::Python,
        Elevation::User,
    )
    .await;
    if res.stderr.contains("not installed") {
        return;
    }
    assert_eq!(res.stdout.trim(), "18446744073709551616");
    assert_eq!(res.exit_code, 4);
}
