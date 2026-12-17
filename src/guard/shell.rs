//! Shell part of the script guard: a small shell tokenizer and the judgement of every command.
//!
//! A script is split into simple commands (quotes, operators, redirects and substitutions are
//! understood), then each command is judged with the [`GuardRules`] from `guard.toml` plus the
//! checks of flags and subcommands that live here (`rm -r`, `sed -i`, `git push --force`...).
//! Those checks always win over the rules.
//!
//! The allowlist approach (unknown means "ask") keeps it conservative. This is a safety net against
//! mistakes of the model, not a sandbox against a hostile one.

use super::{Assessment, GuardRules};

/// Classifies a shell script.
pub fn assess(code: &str, rules: &GuardRules) -> Assessment {
    if let Some(reason) = rules.raw_danger(code) {
        return Assessment::dangerous(reason);
    }

    let parsed = match parse(code) {
        Ok(parsed) => parsed,
        Err(why) => return Assessment::review(why),
    };

    if parsed
        .commands
        .iter()
        .any(|cmd| command_uses_sudo(cmd, rules))
    {
        return Assessment::dangerous("runs with root privileges (sudo)");
    }

    let mut review: Option<String> = parsed.tainted.map(str::to_owned);
    for command in &parsed.commands {
        match judge(command, rules) {
            Verdict::Danger(reason) => return Assessment::dangerous(reason),
            Verdict::Review(reason) => {
                review.get_or_insert(reason);
            }
            Verdict::Safe => {}
        }
    }

    match review {
        Some(reason) => Assessment::review(reason),
        None => Assessment::safe(),
    }
}

/// Returns `true` if any command in the script invokes `sudo` (directly, via path,
/// after assignments, or through wrappers).
pub fn uses_sudo(code: &str, rules: &GuardRules) -> bool {
    parse(code)
        .map(|parsed| {
            parsed
                .commands
                .iter()
                .any(|cmd| command_uses_sudo(cmd, rules))
        })
        .unwrap_or(false)
}

fn command_uses_sudo(command: &Command, rules: &GuardRules) -> bool {
    let mut words: Vec<&str> = command
        .words
        .iter()
        .skip_while(|w| is_assignment(w))
        .map(String::as_str)
        .collect();

    loop {
        let Some(&first) = words.first() else {
            return false;
        };
        let name = command_name(first);
        if name == "sudo" {
            return true;
        }
        if !rules.is_wrapper(&name) {
            return false;
        }
        words = words[1..]
            .iter()
            .copied()
            .skip_while(|a| a.starts_with('-') || a.parse::<f64>().is_ok())
            .collect();
    }
}

// ---------------------------------------------------------------------------------------------
// Parsing: a small shell tokenizer (quotes, operators, redirects, substitutions)
// ---------------------------------------------------------------------------------------------

/// One simple command.
struct Command {
    words: Vec<String>,
    /// Its input comes from a pipe.
    piped: bool,
}

struct Parsed {
    commands: Vec<Command>,
    /// A construct that makes the script impossible to prove harmless.
    tainted: Option<&'static str>,
}

/// Tokenizer state.
#[derive(Default)]
struct Lexer {
    commands: Vec<Command>,
    words: Vec<String>,
    cur: String,
    in_word: bool,
    piped: bool,
    tainted: Option<&'static str>,
}

impl Lexer {
    fn taint(&mut self, why: &'static str) {
        self.tainted.get_or_insert(why);
    }

    fn push_char(&mut self, c: char) {
        self.cur.push(c);
        self.in_word = true;
    }

    fn end_word(&mut self) {
        if self.in_word {
            self.words.push(std::mem::take(&mut self.cur));
            self.in_word = false;
        }
    }

    /// Finishes the current word and moves the collected words into a command.
    fn flush(&mut self) {
        self.end_word();
        if !self.words.is_empty() {
            self.commands.push(Command {
                words: std::mem::take(&mut self.words),
                piped: self.piped,
            });
        }
    }

    /// Finishes the current command; the next one reads from a pipe if `next_piped`.
    fn end_command(&mut self, next_piped: bool) {
        self.flush();
        self.piped = next_piped;
    }

    fn finish(mut self) -> Parsed {
        self.flush();
        Parsed {
            commands: self.commands,
            tainted: self.tainted,
        }
    }
}

/// Splits a script into simple commands. `Err` = the script cannot be analysed.
fn parse(code: &str) -> Result<Parsed, &'static str> {
    let chars: Vec<char> = code.chars().collect();
    let mut lx = Lexer::default();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();

        match c {
            '\\' => match next {
                Some('\n') => {
                    lx.end_word();
                    i += 1;
                }
                Some(n) => {
                    lx.push_char(n);
                    i += 1;
                }
                None => return Err("ends with a lone backslash"),
            },
            '\'' => {
                let Some(len) = chars[i + 1..].iter().position(|&q| q == '\'') else {
                    return Err("has an unterminated quote");
                };
                lx.cur.extend(&chars[i + 1..i + 1 + len]);
                lx.in_word = true;
                i += len + 1;
            }
            '"' => {
                lx.in_word = true;
                i += 1;
                loop {
                    match chars.get(i) {
                        None => return Err("has an unterminated quote"),
                        Some('"') => break,
                        Some('\\') if i + 1 < chars.len() => {
                            lx.cur.push(chars[i + 1]);
                            i += 2;
                        }
                        Some('$') if chars.get(i + 1) == Some(&'(') => {
                            lx.taint("substitutes the output of a command");
                            lx.cur.push('$');
                            i += 1;
                        }
                        Some('`') => {
                            lx.taint("substitutes the output of a command");
                            i += 1;
                        }
                        Some(&q) => {
                            lx.cur.push(q);
                            i += 1;
                        }
                    }
                }
            }
            '`' => {
                lx.taint("substitutes the output of a command");
                lx.end_word();
            }
            '$' if next == Some('(') => {
                lx.taint("substitutes the output of a command");
                lx.push_char('$');
            }
            '<' => {
                match next {
                    Some('(') => lx.taint("uses process substitution"),
                    Some('<') => lx.taint("uses a heredoc"),
                    _ => {}
                }
                lx.end_word();
            }
            '>' | '&' if c == '>' || next == Some('>') => {
                // a redirect (`>`, `>>`, `&>`): harmless only into /dev/null or another descriptor
                if c == '>' && lx.in_word && lx.cur.chars().all(|d| d.is_ascii_digit()) {
                    lx.cur.clear();
                    lx.in_word = false; // `2>`: the digit is a descriptor, not an argument
                }
                lx.end_word();
                if c == '&' {
                    i += 1;
                }
                if chars.get(i + 1) == Some(&'>') {
                    i += 1;
                }
                if chars.get(i + 1) == Some(&'&') {
                    // `2>&1`
                    i += 1;
                    while chars
                        .get(i + 1)
                        .is_some_and(|d| d.is_ascii_digit() || *d == '-')
                    {
                        i += 1;
                    }
                } else {
                    let mut j = i + 1;
                    while chars.get(j).is_some_and(|w| *w == ' ' || *w == '\t') {
                        j += 1;
                    }
                    let start = j;
                    while chars
                        .get(j)
                        .is_some_and(|w| !w.is_whitespace() && !";|&<>()".contains(*w))
                    {
                        j += 1;
                    }
                    let target: String = chars[start..j].iter().collect();
                    if target != "/dev/null" {
                        lx.taint("writes to a file (output redirect)");
                    }
                    i = j - 1;
                }
            }
            '&' if next == Some('&') => {
                lx.end_command(false);
                i += 1;
            }
            '&' => {
                lx.taint("starts a background process");
                lx.end_command(false);
            }
            '|' => match next {
                Some('|') => {
                    lx.end_command(false);
                    i += 1;
                }
                Some('&') => {
                    lx.end_command(true);
                    i += 1;
                }
                _ => lx.end_command(true),
            },
            ';' | '\n' => lx.end_command(false),
            '(' | ')' => {
                lx.taint("uses a subshell or grouping");
                lx.end_command(false);
            }
            '#' if !lx.in_word => {
                while i + 1 < chars.len() && chars[i + 1] != '\n' {
                    i += 1;
                }
            }
            c if c.is_whitespace() => lx.end_word(),
            c => lx.push_char(c),
        }
        i += 1;
    }

    Ok(lx.finish())
}

// ---------------------------------------------------------------------------------------------
// Judging one command
// ---------------------------------------------------------------------------------------------

enum Verdict {
    Safe,
    Review(String),
    Danger(String),
}

fn danger(reason: &str) -> Verdict {
    Verdict::Danger(reason.to_owned())
}

fn review(reason: impl Into<String>) -> Verdict {
    Verdict::Review(reason.into())
}

/// `NAME=value`
fn is_assignment(word: &str) -> bool {
    match word.split_once('=') {
        Some((name, _)) => {
            !name.is_empty()
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }
        None => false,
    }
}

/// Command name without a directory.
fn command_name(word: &str) -> String {
    word.rsplit('/').next().unwrap_or(word).to_lowercase()
}

/// A short option cluster (`-rf`) that contains any of `letters`.
fn has_short_flag(args: &[String], letters: &[char]) -> bool {
    args.iter().any(|a| {
        a.starts_with('-')
            && !a.starts_with("--")
            && a.chars().skip(1).any(|c| letters.contains(&c))
    })
}

fn has_arg(args: &[String], names: &[&str]) -> bool {
    args.iter().any(|a| names.contains(&a.as_str()))
}

fn judge(command: &Command, rules: &GuardRules) -> Verdict {
    let words: Vec<&String> = command
        .words
        .iter()
        .skip_while(|w| is_assignment(w))
        .collect();
    let Some(first) = words.first() else {
        return Verdict::Safe; // assignments only
    };
    let name = command_name(first);
    let args: Vec<String> = words[1..].iter().map(|w| (*w).clone()).collect();

    // always dangerous commands from the config (privileges, disks, power)
    if let Some(reason) = rules.danger_reason(&name) {
        return danger(&reason);
    }

    if command.piped && rules.is_pipe_interpreter(&name) {
        return danger("pipes data into an interpreter (downloaded code would run blindly)");
    }

    // wrappers: judge the wrapped command
    if rules.is_wrapper(&name) {
        let inner: Vec<String> = args
            .iter()
            .skip_while(|a| a.starts_with('-') || a.parse::<f64>().is_ok())
            .cloned()
            .collect();
        let inner = Command {
            words: inner,
            piped: false,
        };
        if let Verdict::Danger(reason) = judge(&inner, rules) {
            return Verdict::Danger(reason);
        }
        return review(format!("runs another command through `{name}`"));
    }

    if let Some(verdict) = destructive(&name, &args) {
        return verdict;
    }

    match read_only(&name, &args, rules) {
        Ok(()) => {
            if let Some(word) = command.words.iter().find(|w| rules.looks_secret(w)) {
                return review(format!("touches `{word}` that may hold secrets"));
            }
            Verdict::Safe
        }
        Err(reason) => review(reason),
    }
}

/// Known destructive commands that depend on flags or subcommands (`None` = not one of them).
fn destructive(name: &str, args: &[String]) -> Option<Verdict> {
    Some(match name {
        "rm" => {
            let long = args
                .iter()
                .any(|a| matches!(a.as_str(), "--recursive" | "--force" | "--no-preserve-root"));
            if long || has_short_flag(args, &['r', 'R', 'f']) {
                danger("removes files recursively or forcefully")
            } else {
                review("deletes files")
            }
        }
        n if n.starts_with("mkfs") => danger("formats a disk"),
        "init" if has_arg(args, &["0", "6"]) => danger("shuts down or reboots the machine"),
        "systemctl"
            if has_arg(
                args,
                &[
                    "poweroff",
                    "reboot",
                    "halt",
                    "suspend",
                    "hibernate",
                    "kexec",
                ],
            ) =>
        {
            danger("shuts down or reboots the machine")
        }
        "kill" if has_arg(args, &["-1"]) => danger("kills every process of the user"),
        "killall" | "pkill" => review("kills processes"),
        "chmod" | "chown" | "chgrp" => {
            if args.iter().any(|a| a == "--recursive") || has_short_flag(args, &['R']) {
                danger("changes permissions or owners recursively")
            } else {
                review("changes permissions or owners")
            }
        }
        "find" => {
            if has_arg(args, &["-delete"]) {
                danger("deletes files (find -delete)")
            } else if has_arg(args, &["-exec", "-execdir", "-ok", "-okdir"]) {
                if has_arg(args, &["rm", "shred", "dd", "mv", "chmod", "chown"]) {
                    danger("find runs a destructive command on every match")
                } else {
                    review("find runs a command on every match")
                }
            } else if args.iter().any(|a| a.starts_with("-fprint") || a == "-fls") {
                review("find writes to a file")
            } else {
                return None;
            }
        }
        "git" => return git(args),
        "docker" | "podman" if has_arg(args, &["prune"]) => danger("removes container data"),
        _ => return None,
    })
}

/// Git: reading commands pass, rewriting history and discarding work is dangerous.
fn git(args: &[String]) -> Option<Verdict> {
    let sub = args.first()?;
    if sub.starts_with('-') {
        return Some(review("git with global options"));
    }
    let rest = &args[1..];

    Some(match sub.as_str() {
        "push" => {
            if has_arg(rest, &["--force", "-f", "--delete", "-d", "--mirror"])
                || rest.iter().any(|a| a.starts_with('+'))
            {
                danger("force-pushes or deletes remote branches")
            } else {
                review("publishes commits")
            }
        }
        "reset" if has_arg(rest, &["--hard"]) => danger("discards local changes"),
        "clean" if has_arg(rest, &["--force"]) || has_short_flag(rest, &['f']) => {
            danger("deletes untracked files")
        }
        "checkout" | "restore" | "switch"
            if has_arg(rest, &[".", "--force", "-f", "--discard-changes"]) =>
        {
            danger("discards local changes")
        }
        "branch" if has_arg(rest, &["-D"]) => danger("deletes a branch"),
        "stash" if has_arg(rest, &["drop", "clear"]) => danger("drops stashed work"),
        _ => return None,
    })
}

/// Is the command known to only READ (`Err` carries the reason why it is not provably so)?
///
/// Commands with flag checks come first; the plain list of read-only commands is the fallback,
/// so a flag check can never be bypassed by adding a command to the list.
fn read_only(name: &str, args: &[String], rules: &GuardRules) -> Result<(), String> {
    let unsafe_flag = |flag: &str| Err(format!("`{name}` with `{flag}` may change something"));

    match name {
        "date" => match args.iter().find(|a| *a == "-s" || a.starts_with("--set")) {
            Some(flag) => unsafe_flag(flag),
            None => Ok(()),
        },
        "hostname" => match args.iter().find(|a| !a.starts_with('-')) {
            Some(_) => Err("`hostname` with a name changes it".into()),
            None => Ok(()),
        },
        "set" if args.is_empty() => Ok(()),
        "sort" => match args
            .iter()
            .find(|a| a.starts_with("-o") || a.starts_with("--output"))
        {
            Some(flag) => unsafe_flag(flag),
            None => Ok(()),
        },
        "rg" => match args.iter().find(|a| a.starts_with("--pre")) {
            Some(flag) => unsafe_flag(flag),
            None => Ok(()),
        },
        "sed" => {
            if let Some(flag) = args.iter().find(|a| {
                a.starts_with("--in-place")
                    || (a.starts_with('-') && !a.starts_with("--") && a.contains('i'))
            }) {
                return unsafe_flag(flag);
            }
            if args.iter().any(|a| sed_writes(a)) {
                return Err("`sed` script writes files or runs commands".into());
            }
            Ok(())
        }
        "ip" => {
            let first = args.first().map(String::as_str).unwrap_or("");
            let mutating = has_arg(
                args,
                &[
                    "add", "del", "delete", "set", "flush", "change", "replace", "append",
                ],
            );
            if matches!(
                first,
                "a" | "addr" | "address" | "link" | "route" | "r" | "neigh"
            ) && !mutating
            {
                Ok(())
            } else {
                Err("`ip` may change the network configuration".into())
            }
        }
        "journalctl" => match args.iter().find(|a| {
            ["--vacuum", "--rotate", "--flush", "--sync", "--relinquish"]
                .iter()
                .any(|p| a.starts_with(p))
        }) {
            Some(flag) => unsafe_flag(flag),
            None => Ok(()),
        },
        // programs with a list of reading subcommands in the rules (`systemctl status`, `docker ps`...)
        n if rules.has_subcommands(n) && n != "git" => {
            let sub = args.iter().find(|a| !a.starts_with('-'));
            match sub {
                Some(sub) if rules.is_readonly_subcommand(n, sub) => Ok(()),
                _ => Err(format!("`{n}` may change something")),
            }
        }
        "git" => git_read_only(args, rules),
        n if rules.is_safe(n) => Ok(()),
        _ => Err(format!("`{name}` is not on the list of read-only commands")),
    }
}

/// Reading git subcommands.
fn git_read_only(args: &[String], rules: &GuardRules) -> Result<(), String> {
    let Some(sub) = args.first() else {
        return Ok(()); // plain `git` prints the help
    };
    let rest = &args[1..];
    let changes = || Err(format!("`git {sub}` may change the repository"));

    if rest.iter().any(|a| a.starts_with("--output")) {
        return changes();
    }

    match sub.as_str() {
        sub if rules.is_readonly_subcommand("git", sub) => Ok(()),
        "remote" if rest.iter().all(|a| a == "-v" || a == "--verbose") => Ok(()),
        "tag" if rest.iter().all(|a| a == "-l" || a == "--list") => Ok(()),
        "branch"
            if rest.iter().all(|a| {
                matches!(
                    a.as_str(),
                    "-a" | "-r" | "-v" | "-vv" | "-l" | "--list" | "--show-current" | "--all"
                )
            }) =>
        {
            Ok(())
        }
        "stash" if matches!(rest.first().map(String::as_str), Some("list" | "show")) => Ok(()),
        "config" if has_arg(rest, &["--get", "--get-all", "--list", "-l"]) => Ok(()),
        "reflog" if rest.is_empty() || rest[0] == "show" => Ok(()),
        _ => changes(),
    }
}

/// `s/a/b/w file` and `s/a/b/e`: a substitution whose flags write a file or run a command.
fn sed_writes(script: &str) -> bool {
    let mut chars = script.chars();
    if chars.next() != Some('s') {
        return false;
    }
    let Some(delim) = chars.next() else {
        return false;
    };
    if delim.is_alphanumeric() || delim.is_whitespace() {
        return false;
    }
    script
        .split(delim)
        .nth(3)
        .is_some_and(|flags| flags.contains('w') || flags.contains('e'))
}
