//! Safety check of Python code (the `python` kind of `run_command`), the counterpart of `guard`.
//!
//! Python cannot be proven harmless the way a list of shell commands can, so the rule is simple
//! and conservative: code that only **computes** runs without a question, everything else asks.
//!
//! "Only computes" means: imports only from the list of pure standard modules (`[python]` in
//! `guard.toml`: `math`, `decimal`, `datetime`...), none of the forbidden names (`open`, `exec`,
//! `eval`, `input`, `getattr`...), and no double
//! underscore names (the way out of such restrictions leads through `__class__`, `__import__`...;
//! `__name__` and `__main__` are fine). Like the shell check this is a safety net against mistakes
//! of the model, not a sandbox against a hostile one: a script that is not trivially a calculation
//! is shown to the user.

use super::{Assessment, GuardRules};

/// Is the Python code provably only a calculation? (`Risk::Safe`), otherwise the user is asked.
pub fn assess(code: &str, rules: &GuardRules) -> Assessment {
    // a line continued with a backslash is one statement
    let code = code.replace("\\\n", " ");

    // `if __name__ == "__main__":` is common and harmless
    let code = code
        .replace("__name__", "name_")
        .replace("__main__", "main_");
    if code.contains("__") {
        return Assessment::review("Python code uses double underscore names");
    }

    for statement in code.split(['\n', ';']) {
        if let Some(modules) = imported_modules(statement) {
            for module in modules {
                if !rules.is_pure_module(&module) {
                    return Assessment::review(format!("Python code imports `{module}`"));
                }
            }
        }
    }

    for word in words(&code) {
        if rules.is_forbidden_name(&word) {
            return Assessment::review(format!("Python code uses `{word}`"));
        }
    }

    Assessment::safe()
}

/// Top-level module names of an `import a.b, c as d` / `from a.b import c` statement.
fn imported_modules(statement: &str) -> Option<Vec<String>> {
    let statement = statement.trim_start();
    let top = |name: &str| {
        name.trim()
            .split('.')
            .next()
            .unwrap_or("")
            .trim()
            .to_owned()
    };

    if let Some(rest) = statement.strip_prefix("import ") {
        return Some(
            rest.split(',')
                .map(|part| top(part.split_whitespace().next().unwrap_or("")))
                .filter(|m| !m.is_empty())
                .collect(),
        );
    }
    if let Some(rest) = statement.strip_prefix("from ") {
        // `from . import x` (a relative import) has no name: it is never a pure module
        let module = rest.split_whitespace().next().unwrap_or("");
        return Some(vec![top(module)]);
    }
    None
}

/// Identifiers of the code (letters, digits and `_`), also inside strings: stricter, not looser.
fn words(code: &str) -> Vec<String> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}
