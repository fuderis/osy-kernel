//! Example tools for tests.
//!
//! * `hello`        : the minimal tool (one argument, one answer);
//! * `progress`     : streams `Event::Thinking` status lines while working;
//! * `confirm`      : asks the user with `Dialog::Confirm`, then runs a script on the user's machine;
//! * `where`        : reads `current_path`, the directory where the user's CLI was started.
//!
//! A handler gets the channel `tx` (events go to the kernel, which forwards them to the user or to
//! the model) and the typed request. Return `Err` for failures: the kernel turns them into a tool
//! result, so the model sees the text and can fix the call.

use crate::prelude::*;

// --- hello ---------------------------------------------------------------------------------------

#[derive(Deserialize, Schema)]
pub struct HelloAction {
    /// Name to greet (default: World).
    pub name: Option<String>,
}

#[log()]
pub async fn handle_hello(tx: Sender<Bytes>, query: ToolQuery<HelloAction>) -> Result<()> {
    let ToolQuery { payload, .. } = query;

    let target = payload.name.unwrap_or("World".into());
    event!(Answer("Hello, {target}!"))?;

    Ok(())
}

// --- progress: Event::Thinking stream ------------------------------------------------------------

#[derive(Deserialize, Schema)]
pub struct ProgressAction {
    /// Number of fake work steps (1-10, default 3).
    pub steps: Option<u8>,
}

/// `Thinking` lines are status messages for the user: they are shown while the tool works
/// and are NOT part of the result that the model reads. Only `Answer` is.
#[log()]
pub async fn handle_progress(tx: Sender<Bytes>, query: ToolQuery<ProgressAction>) -> Result<()> {
    let steps = query.payload.steps.unwrap_or(3).clamp(1, 10);

    for step in 1..=steps {
        event!(Thinking("Working... step {step}/{steps}"))?;
        tokio::time::sleep(Duration::from_millis(400)).await;
    }

    event!(Answer("Done in {steps} steps."))?;

    Ok(())
}

// --- confirm_demo: Dialog::Confirm + a script on the client ----------------------------------------

#[derive(Deserialize, Schema)]
pub struct ConfirmAction {
    /// Text to print on the user's machine.
    pub text: String,
}

/// Dangerous actions must be confirmed by the user. `Dialog::confirm` blocks until the user answers
/// (or the timeout expires). `Dialog::script` would ask by itself (the script is shown first);
/// use `Dialog::confirmed_script` after your own confirmation, so the user is asked only once.
#[log()]
pub async fn handle_confirm(tx: Sender<Bytes>, query: ToolQuery<ConfirmAction>) -> Result<()> {
    let text = query.payload.text;

    let answer = event!(
        Dialog::confirm(
            format!("Print `{text}` on your machine?"),
            Some(Confirm::Yes)
        ),
        60
    )?;

    if !matches!(answer, Some(Confirm::Yes) | Some(Confirm::Always)) {
        event!(Answer("Cancelled by the user."))?;
        return Ok(());
    }

    // the script runs in the CLI process of the user; `use_sudo = true` would run it as root
    // (the CLI asks for the password itself, it never reaches the kernel or the model)
    let code = format!("echo '{}'", text.replace('\'', ""));
    let result = event!(Dialog::silent_script(Shell, code), 30)?;

    let reply = match result {
        Some(CommandResult {
            stdout,
            success: true,
            ..
        }) => format!("Printed: {}", stdout.trim()),
        Some(CommandResult {
            stderr, exit_code, ..
        }) => {
            format!(
                "The script failed (exit code {exit_code}): {}",
                stderr.trim()
            )
        }
        None => "The script did not finish in time.".to_string(),
    };
    event!(Answer(reply))?;

    Ok(())
}

// --- where: current_path ---------------------------------------------------------------------------

#[derive(Deserialize, Schema)]
pub struct WhereAction {
    /// Also list up to 20 entries of the directory.
    pub list: Option<bool>,
}

/// `query.current_path` is the directory where the user started the CLI: resolve relative paths
/// against it, never against the agent's own working directory.
#[log()]
pub async fn handle_where(tx: Sender<Bytes>, query: ToolQuery<WhereAction>) -> Result<()> {
    let ToolQuery {
        current_path,
        payload,
        ..
    } = query;

    let dir = current_path.unwrap_or_else(|| PathBuf::from("."));
    let mut out = format!("Working directory: {}", dir.display());

    if payload.list.unwrap_or(false) {
        let mut entries = tokio::fs::read_dir(&dir).await?;
        let mut names = vec![];
        while let Some(entry) = entries.next_entry().await? {
            names.push(entry.file_name().to_string_lossy().to_string());
            if names.len() >= 20 {
                break;
            }
        }
        names.sort();
        out.push_str(&format!("\nEntries: {}", names.join(", ")));
    }

    event!(Answer(out))?;

    Ok(())
}
