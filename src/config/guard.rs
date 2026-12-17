//! The rules of the script guard.

use atoman::Config;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Dangerous command group with a shared reason.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DangerousEntry {
    pub names: Vec<String>,
    pub reason: String,
}

impl Default for DangerousEntry {
    fn default() -> Self {
        Self {
            names: Vec::new(),
            reason: "dangerous command".into(),
        }
    }
}

/// Dangerous substring pattern in script text.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PatternEntry {
    pub text: String,
    pub reason: String,
}

impl Default for PatternEntry {
    fn default() -> Self {
        Self {
            text: String::new(),
            reason: "dangerous text".into(),
        }
    }
}

/// Shell guard rules.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ShellGuardOptions {
    /// Read-only shell commands that may run without confirmation when safe.
    pub safe: Vec<String>,
    /// Commands that always require confirmation with a warning.
    pub dangerous: Vec<DangerousEntry>,
    /// Dangerous text patterns matched anywhere in a script.
    pub patterns: Vec<PatternEntry>,
    /// Interpreters dangerous when receiving piped input.
    pub pipe_interpreters: Vec<String>,
    /// Command wrappers whose inner command must be evaluated.
    pub wrappers: Vec<String>,
    /// Path/name substrings indicating secrets.
    pub secrets: Vec<String>,
    /// Read-only subcommands per program (lowercase program -> subcommands).
    pub readonly_subcommands: HashMap<String, Vec<String>>,
}

impl Default for ShellGuardOptions {
    fn default() -> Self {
        Self {
            safe: vec![
                "ls",
                "dir",
                "pwd",
                "cd",
                "echo",
                "printf",
                "cat",
                "head",
                "tail",
                "wc",
                "cal",
                "whoami",
                "id",
                "uname",
                "uptime",
                "df",
                "du",
                "free",
                "ps",
                "which",
                "whereis",
                "type",
                "file",
                "stat",
                "grep",
                "egrep",
                "fgrep",
                "uniq",
                "cut",
                "tr",
                "diff",
                "cmp",
                "basename",
                "dirname",
                "realpath",
                "readlink",
                "nproc",
                "lscpu",
                "lsblk",
                "lsusb",
                "lspci",
                "lsof",
                "ss",
                "sleep",
                "true",
                "false",
                "test",
                "[",
                "seq",
                "bc",
                "expr",
                "jq",
                "md5sum",
                "sha1sum",
                "sha256sum",
                "sha512sum",
                "nl",
                "tac",
                "rev",
                "column",
                "fold",
                "paste",
                "comm",
                "od",
                "xxd",
                "hexdump",
                "strings",
                "find",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            dangerous: vec![
                DangerousEntry {
                    names: vec!["sudo", "su", "doas", "pkexec"]
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                    reason: "escalates privileges".into(),
                },
                DangerousEntry {
                    names: vec![
                        "shred", "wipefs", "fdisk", "sfdisk", "parted", "gdisk", "mkswap", "dd",
                    ]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                    reason: "low-level disk operation".into(),
                },
                DangerousEntry {
                    names: vec!["shutdown", "reboot", "poweroff", "halt", "telinit"]
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                    reason: "shuts down or reboots the machine".into(),
                },
            ],
            patterns: vec![
                PatternEntry {
                    text: ":(){".into(),
                    reason: "looks like a fork bomb".into(),
                },
                PatternEntry {
                    text: "rm -rf".into(),
                    reason: "removes files recursively and forcefully".into(),
                },
                PatternEntry {
                    text: "rm -fr".into(),
                    reason: "removes files recursively and forcefully".into(),
                },
                PatternEntry {
                    text: "--no-preserve-root".into(),
                    reason: "removes the root directory".into(),
                },
                PatternEntry {
                    text: "drop database".into(),
                    reason: "drops a database".into(),
                },
                PatternEntry {
                    text: "drop table".into(),
                    reason: "drops a table".into(),
                },
                PatternEntry {
                    text: "truncate table".into(),
                    reason: "empties a table".into(),
                },
                PatternEntry {
                    text: "mkfs".into(),
                    reason: "formats a disk".into(),
                },
                PatternEntry {
                    text: "chmod -r".into(),
                    reason: "changes permissions recursively".into(),
                },
                PatternEntry {
                    text: "chmod 777".into(),
                    reason: "opens permissions to everyone".into(),
                },
                PatternEntry {
                    text: "chown -r".into(),
                    reason: "changes owners recursively".into(),
                },
                PatternEntry {
                    text: "git push --force".into(),
                    reason: "force-pushes".into(),
                },
                PatternEntry {
                    text: "git push -f".into(),
                    reason: "force-pushes".into(),
                },
                PatternEntry {
                    text: "git reset --hard".into(),
                    reason: "discards local changes".into(),
                },
                PatternEntry {
                    text: "git clean -f".into(),
                    reason: "deletes untracked files".into(),
                },
                PatternEntry {
                    text: "of=/dev/".into(),
                    reason: "writes to a device".into(),
                },
                PatternEntry {
                    text: ">/dev/sd".into(),
                    reason: "writes to a disk".into(),
                },
                PatternEntry {
                    text: ">/dev/hd".into(),
                    reason: "writes to a disk".into(),
                },
                PatternEntry {
                    text: ">/dev/nvme".into(),
                    reason: "writes to a disk".into(),
                },
            ],
            pipe_interpreters: vec![
                "sh", "bash", "zsh", "dash", "fish", "ksh", "csh", "tcsh", "eval", "source", ".",
                "exec", "python", "python3", "perl", "ruby", "node", "php", "pwsh",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            wrappers: vec![
                "xargs", "nohup", "time", "nice", "ionice", "env", "command", "timeout", "watch",
                "stdbuf", "setsid",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            secrets: vec![
                ".ssh",
                "id_rsa",
                "id_ed25519",
                ".gnupg",
                ".aws",
                ".kube",
                "/etc/shadow",
                "/etc/sudoers",
                ".netrc",
                ".pgpass",
                ".git-credentials",
                ".npmrc",
                ".pypirc",
                ".env",
                "credential",
                "secret",
                "token",
                "wallet",
                "keychain",
                "private",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            readonly_subcommands: HashMap::from([
                (
                    "git".to_owned(),
                    vec![
                        "status",
                        "log",
                        "diff",
                        "show",
                        "rev-parse",
                        "rev-list",
                        "describe",
                        "ls-files",
                        "ls-tree",
                        "blame",
                        "shortlog",
                        "grep",
                        "cat-file",
                    ]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                ),
                (
                    "systemctl".to_owned(),
                    vec![
                        "status",
                        "is-active",
                        "is-enabled",
                        "is-failed",
                        "list-units",
                        "list-unit-files",
                        "show",
                        "cat",
                    ]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                ),
                (
                    "docker".to_owned(),
                    vec!["ps", "images", "logs", "inspect", "version", "info"]
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                ),
                (
                    "podman".to_owned(),
                    vec!["ps", "images", "logs", "inspect", "version", "info"]
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                ),
            ]),
        }
    }
}

/// Python guard rules.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PythonGuardOptions {
    /// Pure standard-library modules allowed without confirmation when no forbidden names are used.
    pub pure_modules: Vec<String>,
    /// Forbidden built-ins/attributes/names in Python scripts.
    pub forbidden_names: Vec<String>,
}

impl Default for PythonGuardOptions {
    fn default() -> Self {
        Self {
            pure_modules: vec![
                "math",
                "cmath",
                "decimal",
                "fractions",
                "statistics",
                "random",
                "datetime",
                "zoneinfo",
                "calendar",
                "time",
                "json",
                "re",
                "string",
                "textwrap",
                "itertools",
                "functools",
                "collections",
                "operator",
                "bisect",
                "heapq",
                "typing",
                "dataclasses",
                "enum",
                "unicodedata",
                "hashlib",
                "base64",
                "uuid",
                "numbers",
                "difflib",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            forbidden_names: vec![
                "open",
                "exec",
                "eval",
                "compile",
                "input",
                "breakpoint",
                "getattr",
                "setattr",
                "delattr",
                "globals",
                "locals",
                "vars",
                "memoryview",
                "help",
                "exit",
                "quit",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        }
    }
}

/// Script guard config (`GuardRules::get() -> Arc<GuardRules>`).
#[derive(Default, Clone, Debug, Serialize, Deserialize, Config)]
#[serde(default)]
pub struct GuardRules {
    /// Shell command and pattern guard options.
    pub shell: ShellGuardOptions,
    /// Python AST/name/module guard options.
    pub python: PythonGuardOptions,
}

impl GuardRules {
    /// Is the command (lowercase name) on the list of read-only commands?
    pub fn is_safe(&self, name: &str) -> bool {
        contains_ci(&self.shell.safe, name)
    }

    /// Why a command is always dangerous (`None`: it is not).
    pub fn danger_reason(&self, name: &str) -> Option<String> {
        let needle = name.trim().to_lowercase();
        self.shell.dangerous.iter().find_map(|entry| {
            entry
                .names
                .iter()
                .any(|n| n.trim().to_lowercase() == needle)
                .then(|| non_empty(&entry.reason, "dangerous command"))
        })
    }

    /// The first dangerous text found in the script.
    pub fn raw_danger(&self, code: &str) -> Option<String> {
        let spaced = normalise(code, false);
        let glued = normalise(code, true);

        self.shell.patterns.iter().find_map(|entry| {
            let text = normalise(&entry.text, false);
            if text.is_empty() {
                return None;
            }
            let glued_pat = !text.contains(' ');
            (spaced.contains(&text) || (glued_pat && glued.contains(&text)))
                .then(|| non_empty(&entry.reason, "dangerous text"))
        })
    }

    /// Is it an interpreter that must not receive piped data?
    pub fn is_pipe_interpreter(&self, name: &str) -> bool {
        contains_ci(&self.shell.pipe_interpreters, name)
    }

    /// Is it a wrapper of another command (`xargs`, `timeout`...)?
    pub fn is_wrapper(&self, name: &str) -> bool {
        contains_ci(&self.shell.wrappers, name)
    }

    /// Does the word look like a path or a name that holds secrets?
    pub fn looks_secret(&self, word: &str) -> bool {
        let word = word.to_lowercase();
        self.shell
            .secrets
            .iter()
            .any(|m| !m.is_empty() && word.contains(&m.trim().to_lowercase()))
    }

    /// Is `sub` a reading subcommand of `program` (`git status`, `docker ps`)?
    pub fn is_readonly_subcommand(&self, program: &str, sub: &str) -> bool {
        let prog = program.trim().to_lowercase();
        self.shell
            .readonly_subcommands
            .iter()
            .find(|(k, _)| k.trim().to_lowercase() == prog)
            .is_some_and(|(_, subs)| contains_ci(subs, sub))
    }

    /// Does the program have a list of reading subcommands?
    pub fn has_subcommands(&self, program: &str) -> bool {
        let prog = program.trim().to_lowercase();
        self.shell
            .readonly_subcommands
            .keys()
            .any(|k| k.trim().to_lowercase() == prog)
    }

    /// Is the Python module a pure one (it only computes)?
    pub fn is_pure_module(&self, module: &str) -> bool {
        contains_ci(&self.python.pure_modules, module)
    }

    /// Is the Python name forbidden (files, code execution, input, internals)?
    pub fn is_forbidden_name(&self, name: &str) -> bool {
        contains_ci(&self.python.forbidden_names, name)
    }
}

fn contains_ci(items: &[String], needle: &str) -> bool {
    let needle = needle.trim().to_lowercase();
    items.iter().any(|s| s.trim().to_lowercase() == needle)
}

fn non_empty(reason: &str, fallback: &str) -> String {
    match reason.trim() {
        "" => fallback.to_owned(),
        reason => reason.to_owned(),
    }
}

/// Whitespace-normalised lowercase form of a text (`glued` = no whitespace at all).
fn normalise(text: &str, glued: bool) -> String {
    let lower = text.to_lowercase();
    if glued {
        lower.split_whitespace().collect()
    } else {
        lower.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}
