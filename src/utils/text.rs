//! Text helpers: truncation, markdown stripping, previews, cleaning of fact queries,
//! detection of trivial messages, fact keys and tags.

/// Helper for safe string truncation (UTF-8 / Cyrillic aware).
pub fn truncate_str(s: &str, max_len: usize) -> String {
    let char_count = s.chars().count();
    if char_count > max_len {
        let truncated: String = s.chars().take(max_len).collect();
        format!("\"{truncated}...\"")
    } else {
        format!("\"{s}\"")
    }
}

/// Helper for strip markdown.
pub fn strip_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_code_block = false;

    for line in text.lines() {
        let trimmed = line.trim();

        // switch the state of the fenced code block (``` or ~~~)
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_code_block = !in_code_block;
            out.push(' ');
            continue;
        }
        if in_code_block {
            continue;
        }

        // skip table separators like |---|---| and horizontal lines --- / ***
        if !trimmed.is_empty()
            && trimmed
                .chars()
                .all(|c| matches!(c, '|' | '-' | ':' | '=' | '*' | '_' | ' '))
        {
            continue;
        }

        // remove headings (#), quotes (>) and list markers (-, *, +, 1.) at the beginning of the line
        let mut s = trimmed.trim_start_matches(['#', '>', ' ']);
        if let Some(rest) = s
            .strip_prefix("- ")
            .or_else(|| s.strip_prefix("* "))
            .or_else(|| s.strip_prefix("+ "))
        {
            s = rest;
        } else if let Some(dot_pos) = s.find(". ") {
            if dot_pos <= 3 && s[..dot_pos].chars().all(|c| c.is_ascii_digit()) {
                s = &s[dot_pos + 2..];
            }
        }

        // clean up inline markup: [text](url) -> text, **bold**, *italic*, `code`, table cells |
        let mut chars = s.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '[' => {
                    let mut label = String::new();
                    let mut closed = false;
                    for c in chars.by_ref() {
                        if c == ']' {
                            closed = true;
                            break;
                        }
                        label.push(c);
                    }
                    out.push_str(&label);
                    if closed && chars.peek() == Some(&'(') {
                        chars.next();
                        for c in chars.by_ref() {
                            if c == ')' {
                                break;
                            }
                        }
                    }
                }
                '*' | '_' | '`' | '~' => {}
                '|' => out.push(' '),
                _ => out.push(ch),
            }
        }

        out.push(' ');
    }

    out
}

/// One-line preview of code or any text for status lines and logs: whitespace is collapsed and
/// the text is cut to `max_chars` characters (UTF-8 aware). Unlike `truncate_inline` the markdown
/// is kept as is (it is code).
///
/// NB: `{text:80}` in a format string only PADS to 80 characters, it never truncates.
pub fn preview(text: &str, max_chars: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");

    let mut chars = normalized.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

pub fn truncate_inline(text: &str, max_chars: usize) -> String {
    let cleaned = strip_markdown(text);
    let normalized = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");

    let mut chars = normalized.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

/// Builds a compact search query for fact retrieval from a user message (no LLM involved).
///
/// Drops code blocks and markdown, collapses whitespace and cuts the text to `FACT_QUERY_MAX_CHARS`
/// (a long text dilutes the embedding). The language is kept as is: embeddings are multilingual.
pub fn fact_query(text: &str) -> String {
    const FACT_QUERY_MAX_CHARS: usize = 300;

    strip_markdown(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(FACT_QUERY_MAX_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Returns true for pure acknowledgements ("ok", "thanks", "да"...) where searching memory is pointless.
pub fn is_trivial_message(text: &str) -> bool {
    const TRIVIAL: &[&str] = &[
        "ok",
        "okay",
        "k",
        "yes",
        "no",
        "yep",
        "nope",
        "thanks",
        "thx",
        "thank you",
        "got it",
        "sure",
        "fine",
        "cool",
        "ок",
        "окей",
        "да",
        "нет",
        "угу",
        "ага",
        "спасибо",
        "благодарю",
        "понял",
        "поняла",
        "ясно",
        "хорошо",
        "ладно",
        "отлично",
        "круто",
    ];

    let normalized = text
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();

    normalized.is_empty() || TRIVIAL.contains(&normalized.as_str())
}

/// Normalizes a fact text for exact-duplicate comparison (case and whitespace insensitive, Unicode-aware).
pub fn fact_key(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Cleans keywords of a fact: trims, drops empty and duplicate (case-insensitive) tags,
/// keeps at most 8 tags of at most 40 characters each.
pub fn clean_tags(tags: Vec<String>) -> Vec<String> {
    const MAX_TAGS: usize = 8;
    const MAX_TAG_CHARS: usize = 40;

    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();

    for tag in tags {
        let tag: String = tag.split_whitespace().collect::<Vec<_>>().join(" ");
        let tag: String = tag.chars().take(MAX_TAG_CHARS).collect();
        if tag.is_empty() || !seen.insert(tag.to_lowercase()) {
            continue;
        }
        out.push(tag);
        if out.len() >= MAX_TAGS {
            break;
        }
    }

    out
}
