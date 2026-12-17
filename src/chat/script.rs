//! Client-side execution of `Dialog::Script` (runs in the CLI process).
//!
//! # Privileges (`use_sudo`)
//!
//! The previous approach asked for the password and cached it with `sudo -v`, but sudo keeps its
//! credentials per terminal (`timestamp_type=tty`) and the script itself was started WITHOUT sudo,
//! so the elevated rights never reached the command. Now the **whole script runs as root**:
//!
//! * `sudo -n bash -c <code>` if sudo needs no password (NOPASSWD or a fresh timestamp);
//! * otherwise `sudo -S -p '' -k bash -c <code>` and the password goes to sudo's stdin
//!   (never to argv, environment or disk), so no terminal is needed.
//!
//! The password is validated before the run, kept in memory only for `execution.sudo_cache_secs`
//! (0 = ask every time) and is overwritten with zeros when dropped. Inside such a script every
//! command is already root, so `sudo` calls in the script itself are harmless no-ops.

use crate::prelude::*;

use osy_share::{CommandResult, ScriptLang};
use std::{
    fmt, io,
    process::Stdio,
    sync::{LazyLock, Mutex as StdMutex},
    time::Instant,
};
use tokio::{
    io::AsyncWriteExt,
    process::{Child, Command},
};

/// Maximum size of one captured output stream (the tail is kept: the result is usually at the end).
const OUTPUT_CAP_BYTES: usize = 64 * 1024;

/// A password that lives in memory only and is overwritten with zeros when dropped.
#[derive(Clone)]
pub struct Password(String);

impl Password {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        // SAFETY: zero bytes are valid UTF-8, so the string stays valid
        unsafe {
            for byte in self.0.as_bytes_mut() {
                std::ptr::write_volatile(byte, 0);
            }
        }
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(***)")
    }
}

/// How a script gets its privileges.
#[derive(Debug)]
pub enum Elevation<'a> {
    /// Run as the current user.
    User,
    /// Run as root, sudo needs no password.
    Passwordless,
    /// Run as root, the password is fed to sudo through stdin.
    Password(&'a Password),
}

/// State of sudo on this machine.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum SudoAuth {
    /// sudo works without a password.
    Ready,
    /// A password is required.
    NeedsPassword,
    /// sudo cannot be used at all (not installed, user is not allowed, unsupported OS).
    Unavailable(String),
}

static SUDO_CACHE: LazyLock<StdMutex<Option<(Password, Instant)>>> =
    LazyLock::new(|| StdMutex::new(None));

/// Returns the remembered sudo password if it is still fresh.
pub fn cached_password() -> Option<Password> {
    let ttl = Duration::from_secs(Config::get().execution.sudo_cache_secs);
    if ttl.is_zero() {
        return None;
    }

    let mut guard = SUDO_CACHE.lock().ok()?;
    match guard.as_ref() {
        Some((password, at)) if at.elapsed() < ttl => Some(password.clone()),
        _ => {
            *guard = None;
            None
        }
    }
}

/// Remembers a validated password (no-op if caching is disabled).
pub fn remember_password(password: &Password) {
    if Config::get().execution.sudo_cache_secs == 0 {
        return;
    }
    if let Ok(mut guard) = SUDO_CACHE.lock() {
        *guard = Some((password.clone(), Instant::now()));
    }
}

/// Forgets the remembered password.
pub fn forget_password() {
    if let Ok(mut guard) = SUDO_CACHE.lock() {
        *guard = None;
    }
}

/// Checks whether sudo can be used right now without a password.
pub async fn sudo_probe() -> SudoAuth {
    let output = Command::new("sudo")
        .args(["-n", "true"])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .await;

    match output {
        Ok(out) if out.status.success() => SudoAuth::Ready,
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
            if stderr.contains("password is required") || stderr.contains("terminal is required") {
                SudoAuth::NeedsPassword
            } else {
                SudoAuth::Unavailable(stderr.trim().to_owned())
            }
        }
        Err(e) => SudoAuth::Unavailable(format!("sudo cannot be started: {e}")),
    }
}

/// Checks the password with `sudo -S -k true` (cached credentials are ignored).
pub async fn sudo_check_password(password: &Password) -> bool {
    let child = Command::new("sudo")
        .args(["-S", "-p", "", "-k", "true"])
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn();

    let Ok(mut child) = child else {
        return false;
    };

    write_password(&mut child, password).await;
    child.wait().await.map(|s| s.success()).unwrap_or(false)
}

/// Writes `password\n` to the child's stdin and closes it.
async fn write_password(child: &mut Child, password: &Password) {
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(password.as_str().as_bytes()).await;
        let _ = stdin.write_all(b"\n").await;
        // dropping stdin closes the pipe
    }
}

/// Builds the shell command for the script.
fn build_command(code: &str, elevation: &Elevation<'_>) -> Command {
    match elevation {
        Elevation::User => {
            let mut cmd = Command::new("bash");
            cmd.arg("-c").arg(code);
            cmd
        }
        Elevation::Passwordless => {
            let mut cmd = Command::new("sudo");
            cmd.args(["-n", "--", "bash", "-c"]).arg(code);
            cmd
        }
        Elevation::Password(_) => {
            let mut cmd = Command::new("sudo");
            cmd.args(["-S", "-p", "", "-k", "--", "bash", "-c"])
                .arg(code);
            cmd
        }
    }
}

/// A failed result without a process (could not start, was refused...).
pub fn failure(message: impl Into<String>) -> CommandResult {
    CommandResult {
        stdout: String::new(),
        stderr: message.into(),
        exit_code: -1,
        success: false,
    }
}

/// Interpreters that may run Python 3 on this machine, the first that exists wins.
const PYTHONS: &[&str] = &["python3", "python"];

/// Runs Python code: the code goes to the interpreter's stdin (no quoting, no argument length limit).
async fn run_python(code: &str) -> CommandResult {
    for (i, python) in PYTHONS.iter().enumerate() {
        let mut cmd = Command::new(python);
        cmd.arg("-")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            // try the next name; the last one reports that Python is not installed
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if i + 1 == PYTHONS.len() {
                    return failure("Python 3 is not installed (no `python3` / `python` in PATH).");
                }
                continue;
            }
            Err(e) => return failure(e.to_string()),
        };

        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(code.as_bytes()).await;
            // dropping stdin closes the pipe: the interpreter starts running
        }
        return collect(
            child,
            Duration::from_secs(Config::get().execution.script_timeout_secs.max(1)),
            false,
            None,
        )
        .await;
    }
    failure("Python 3 is not installed.")
}

/// Runs the script (bash, or Python code) and captures its output.
pub async fn run_code(code: &str, lang: ScriptLang, elevation: Elevation<'_>) -> CommandResult {
    match lang {
        ScriptLang::Shell => run_script(code, elevation).await,
        ScriptLang::Python => run_python(code).await,
    }
}

/// Runs the script and captures its output.
pub async fn run_script(code: &str, elevation: Elevation<'_>) -> CommandResult {
    let mut cmd = build_command(code, &elevation);

    let password = match &elevation {
        Elevation::Password(password) => Some(*password),
        _ => None,
    };

    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(if password.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => return failure(e.to_string()),
    };

    if let Some(password) = password {
        write_password(&mut child, password).await;
    }

    let limit = Duration::from_secs(Config::get().execution.script_timeout_secs.max(1));
    let elevated = !matches!(elevation, Elevation::User);
    collect(child, limit, elevated, password).await
}

/// Waits for the process and turns its output into a result.
async fn collect(
    child: Child,
    limit: Duration,
    elevated: bool,
    password: Option<&Password>,
) -> CommandResult {
    match tokio::time::timeout(limit, child.wait_with_output()).await {
        // the child is dropped here and killed (`kill_on_drop`)
        Err(_) => failure(if elevated {
            format!(
                "The script ran longer than {} s and the client stopped waiting. \
                 A process started with sudo may still be running.",
                limit.as_secs()
            )
        } else {
            format!(
                "The script ran longer than {} s and was stopped.",
                limit.as_secs()
            )
        }),
        Ok(Ok(out)) => {
            let stderr = String::from_utf8_lossy(&out.stderr).to_string();

            // the password was valid a moment ago but sudo rejected it now: do not reuse it
            if password.is_some() && !out.status.success() && is_bad_password(&stderr) {
                forget_password();
            }

            CommandResult {
                stdout: cap_tail(
                    String::from_utf8_lossy(&out.stdout).to_string(),
                    OUTPUT_CAP_BYTES,
                ),
                stderr: cap_tail(stderr, OUTPUT_CAP_BYTES),
                exit_code: out
                    .status
                    .code()
                    .and_then(|c| i16::try_from(c).ok())
                    .unwrap_or(-1),
                success: out.status.success(),
            }
        }
        Ok(Err(e)) => failure(e.to_string()),
    }
}

/// Text of the confirmation dialog shown before a script runs
/// (`warning`: why the script is dangerous, see `guard::Assessment::warning`).
pub fn confirm_prompt(
    code: &str,
    lang: ScriptLang,
    use_sudo: bool,
    warning: Option<&str>,
) -> String {
    let who = if use_sudo {
        "as **root** (sudo)"
    } else {
        "on your machine"
    };
    let warning = warning
        .map(|w| format!("**⚠ Dangerous:** {w}\n\n"))
        .unwrap_or_default();
    let (what, fence) = match lang {
        ScriptLang::Shell => ("script", "bash"),
        ScriptLang::Python => ("Python code", "python"),
    };
    format!(
        "{warning}Run this {what} {who}?\n```{fence}\n{}\n```",
        code.trim_end()
    )
}

/// True if sudo's stderr says that the password was wrong.
pub fn is_bad_password(stderr: &str) -> bool {
    let s = stderr.to_lowercase();
    s.contains("incorrect password") || s.contains("sorry, try again")
}

/// Keeps the last `max` bytes (on a char boundary) and marks the cut.
pub fn cap_tail(text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }

    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    format!("[... {start} bytes truncated]\n{}", &text[start..])
}
