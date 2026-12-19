//! Context, structure and domain guards shared by every public entry point.
//! Pure std; all checks are generic features (punctuation shape, keyword and
//! domain cues, prompts, URLs/paths, quote spans), never acceptance fixtures.

use crate::context;
use crate::score;
use crate::Direction;

/// Structural identifier/URL/email/path check for a whole token.
pub(crate) fn looks_like_identifier(token: &str) -> bool {
    let lower = token.to_lowercase();
    lower.contains("://")
        || lower.contains('@')
        || lower.contains('/')
        || lower.contains('\\')
        || lower.contains('_')
        || lower.starts_with("www.")
}

/// Code/command keywords that signal the current token is an identifier or
/// command argument rather than prose in the wrong layout.
pub(crate) const CODE_KEYWORDS: &[&str] = &[
    "const",
    "let",
    "var",
    "function",
    "fn",
    "def",
    "class",
    "struct",
    "enum",
    "impl",
    "import",
    "export",
    "return",
    "echo",
    "type",
    "interface",
    "namespace",
    "using",
    "include",
    "git",
    "cargo",
    "npm",
    "pnpm",
    "yarn",
    "node",
    "python",
    "pip",
    "docker",
    "kubectl",
    "sudo",
];

/// Unambiguous declaration keywords in target-language prose (English prose
/// frequently uses `let`, `class`, `return`, `include`, `using`, `type`).
const TOEN_CODE_KEYWORDS_ANY: &[&str] = &["const", "var", "def", "fn", "struct", "enum", "impl"];
const TOEN_CODE_KEYWORDS_LINE_START: &[&str] = &[
    "function", "import", "export", "namespace", "using", "class", "return", "type", "interface",
];

const SQL_KEYWORDS: &[&str] = &[
    "select", "insert", "update", "delete", "create", "drop", "alter", "from", "where", "join",
    "table", "values", "into", "group", "order", "having", "limit", "union",
];

const META_CUE_STEMS: &[&str] = &["layout", "typed", "typing", "literally"];

const SHELL_CUE_STEMS: &[&str] = &[
    "терминал",
    "консол",
    "набери",
    "введи",
    "запуст",
    "скрипт",
    "шелл",
    "terminal",
    "console",
    "shell",
    "execute",
    "script",
];

const CONFIG_CUE_STEMS: &[&str] = &[
    "файл",
    "параметр",
    "настройк",
    "конфиг",
    "переменн",
    "формул",
    "код",
    "запрос",
    "таблиц",
    "функци",
    "модул",
    "документ",
    "инструкц",
    "config",
    "parameter",
    "setting",
    "environment",
    "variable",
    "formula",
    "schema",
    "token",
    "password",
    "secret",
    "query",
];

/// True when the current line begins with a shell/REPL prompt rather than
/// prose: `$ `/`> `/`% `/`# `, PowerShell `PS...>`, cmd `C:\...>`, or
/// `user@host:~$` / `[user@host dir]$` style prompts.
pub(crate) fn line_starts_shell_prompt(line: &str) -> bool {
    let mut t = line.trim_start();
    loop {
        if !t.starts_with('(') {
            break;
        }
        let Some(close) = t.find(')') else {
            break;
        };
        let prefix = &t[1..close];
        if prefix.is_empty()
            || prefix.chars().any(char::is_whitespace)
            || prefix.chars().count() > 32
        {
            break;
        }
        let rest = t[close + 1..].trim_start();
        if rest.is_empty() {
            break;
        }
        t = rest;
    }
    if matches!(t.trim(), "$" | ">" | "%" | "#" | ">>>" | "λ") {
        return true;
    }
    if ["$ ", "> ", "% ", "# ", ">>> ", "λ "]
        .iter()
        .any(|m| t.starts_with(m))
    {
        return true;
    }
    if t.starts_with("PS") && t.contains('>') {
        return true;
    }
    let bytes = t.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && t.contains('>') {
        return true;
    }
    if t.starts_with('[') {
        if let Some(close) = t.find(']') {
            if t[1..close].contains('@') {
                let after = t[close + 1..].trim_start();
                if after.starts_with('$') || after.starts_with('#') {
                    return true;
                }
            }
        }
    }
    if let Some(first) = t.split_whitespace().next() {
        if let Some(pos) = first.find('@') {
            let tail = &first[pos + 1..];
            if tail.contains('$') || tail.contains('#') {
                return true;
            }
        }
    }
    let trimmed = t.trim_end();
    if (trimmed.starts_with("~/") || trimmed.starts_with('/'))
        && (trimmed.ends_with('$') || trimmed.ends_with('#') || trimmed.ends_with('%'))
    {
        return true;
    }
    false
}

pub(crate) fn current_line(context_before: &str) -> &str {
    let start = context_before
        .char_indices()
        .rev()
        .find(|&(_, c)| matches!(c, '\n' | '\r'))
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    &context_before[start..]
}

fn word_tokens(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
}

fn line_has_url_or_path(line: &str) -> bool {
    for tok in line.split_whitespace() {
        if tok.contains("://") {
            return true;
        }
        let bytes = tok.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            return true;
        }
        let has_slash = tok.contains('/') || tok.contains('\\');
        if has_slash
            && tok.len() > 1
            && tok.chars().any(|c| c.is_ascii_alphanumeric())
            && (tok.starts_with('/') || tok.starts_with("~/") || tok.matches('/').count() >= 2)
        {
            return true;
        }
    }
    false
}

fn line_has_code_punctuation(line: &str) -> bool {
    if line.contains('{') || line.contains('}') {
        // Require JSON/code-like shape; wrong-layout Russian prose uses `{`/`}`
        // as the Х/Ъ letter keys (e.g. "{jnbnt" -> "хотите").
        if line.contains('"') || line.contains(':') {
            return true;
        }
    }
    for op in ["=>", "::", "->", ":=", "==", "!=", "&&", "||"] {
        if line.contains(op) {
            return true;
        }
    }
    // Assignment/value context: trailing `=` or an identifier immediately
    // followed by `=` (api_key=, token=, password=, x = ...).
    let trimmed = line.trim_end();
    if let Some(prev) = trimmed.strip_suffix('=').and_then(|s| s.chars().last()) {
        if !matches!(prev, '=' | '!' | '<' | '>' | '+' | '-') {
            return true;
        }
    }
    let chars: Vec<char> = line.chars().collect();
    for i in 0..chars.len() {
        if chars[i] == '=' {
            let prev_ok = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
            let next_ok = i + 1 < chars.len()
                && (chars[i + 1].is_alphanumeric() || chars[i + 1] == '_' || chars[i + 1] == ' ');
            if prev_ok && next_ok {
                return true;
            }
        }
    }
    // Function-call shape: identifier immediately followed by `(`.
    for i in 0..chars.len() {
        if chars[i] == '(' && i > 0 {
            let prev = chars[i - 1];
            if (prev.is_ascii_alphanumeric() || prev == '_') && !matches!(chars[i - 1], '(' | ')') {
                return true;
            }
        }
    }
    // Control statement ending in an open paren: `for (`, `if (`.
    if trimmed.ends_with('(') {
        let before = trimmed[..trimmed.len() - 1].trim_end();
        if let Some(last) = before.split_whitespace().last() {
            if matches!(
                last.to_lowercase().as_str(),
                "for" | "if" | "while" | "switch" | "match"
            ) {
                return true;
            }
        }
    }
    false
}

fn line_has_sql_statement(line: &str) -> bool {
    let sql_count = line
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .filter(|w| {
            w.chars().all(|c| c.is_ascii_uppercase())
                && SQL_KEYWORDS.contains(&w.to_ascii_lowercase().as_str())
        })
        .count();
    if sql_count == 0 {
        return false;
    }
    sql_count >= 2 || line.contains('*') || line.trim_start().to_ascii_uppercase().starts_with("SELECT ")
}

fn last_token_before_caret(line: &str) -> Option<String> {
    let trimmed = line.trim_end();
    let tok = trimmed.split_whitespace().last()?;
    let cleaned = tok.trim_matches(|c: char| {
        matches!(
            c,
            '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | ',' | ';' | '`'
        )
    });
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned.to_string())
    }
}

fn has_code_keyword(line: &str, dir: Direction) -> bool {
    let words: Vec<String> = word_tokens(line).collect();
    match dir {
        Direction::ToRu => {
            let last_is_keyword = words
                .last()
                .is_some_and(|w| CODE_KEYWORDS.contains(&w.as_str()));
            let first = line
                .trim_start()
                .split_whitespace()
                .next()
                .map(|w| {
                    w.trim_matches(|c: char| !c.is_alphanumeric())
                        .to_lowercase()
                })
                .unwrap_or_default();
            last_is_keyword || CODE_KEYWORDS.contains(&first.as_str())
        }
        Direction::ToEn => {
            if words
                .iter()
                .any(|w| TOEN_CODE_KEYWORDS_ANY.contains(&w.as_str()))
            {
                return true;
            }
            let trimmed = line.trim_start();
            if let Some(first) = trimmed.split_whitespace().next() {
                let first_low = first
                    .trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase();
                if TOEN_CODE_KEYWORDS_LINE_START.contains(&first_low.as_str()) {
                    return true;
                }
            }
            false
        }
    }
}

fn has_command_identifier_before(line: &str, dir: Direction) -> bool {
    let Some(tok) = last_token_before_caret(line) else {
        return false;
    };
    let low = tok.to_ascii_lowercase();
    if CODE_KEYWORDS.contains(&low.as_str()) && (dir == Direction::ToRu || TOEN_CODE_KEYWORDS_ANY.contains(&low.as_str())) {
        return true;
    }
    // A previous lowercase technical/command identifier (e.g. `ssh `,
    // `docker `) turns the following bare token into a command argument.
    // Capitalized loanwords/brands in prose (GitHub, Docker, Cargo) are not
    // command invocations.
    if dir == Direction::ToRu && low == tok && score::protected_identifier(&low) {
        if let Some(mapped) = crate::layout::map_string(&low, Direction::ToRu) {
            if score::analyze(crate::Lang::Ru, &mapped).known {
                return false;
            }
        }
        return true;
    }
    if dir == Direction::ToEn && score::protected_identifier(&low) {
        let line_trim = line.trim_start();
        if let Some(first) = line_trim.split_whitespace().next() {
            return first == low.as_str() && line_trim.chars().any(char::is_whitespace);
        }
    }
    false
}

fn has_cue(fragment: &str, cues: &[&str]) -> bool {
    word_tokens(fragment).any(|word| cues.iter().any(|cue| word.starts_with(cue)))
}

fn sentence_fragment(context_before: &str) -> &str {
    let start = context::last_sentence_boundary(context_before);
    &context_before[start..]
}

fn unclosed_quote_before(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut double_open = false;
    let mut guillemet_open = false;
    let mut curly_open = false;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '"' => {
                let escaped = i > 0 && chars[i - 1] == '\\';
                if !escaped {
                    double_open = !double_open;
                }
            }
            '«' => guillemet_open = true,
            '»' => guillemet_open = false,
            '“' => curly_open = true,
            '”' => curly_open = false,
            _ => {}
        }
    }
    double_open || guillemet_open || curly_open
}

fn token_starts_with_punct_key(token: &str) -> bool {
    token.chars().next().is_some_and(|c| !c.is_alphabetic())
}

/// Raw-context structural guard summary stored in [`ContextInfo`] so the
/// precomputed-context API cannot bypass shell/code/URL/meta guards.
pub(crate) fn context_pre_guard(context_before: &str) -> bool {
    if context_before.is_empty() {
        return false;
    }
    let line = current_line(context_before);
    if line.trim().is_empty() {
        return false;
    }
    if line_starts_shell_prompt(line)
        || line_has_url_or_path(line)
        || line_has_code_punctuation(line)
        || line_has_sql_statement(line)
        || has_code_keyword(line, Direction::ToRu)
        || has_code_keyword(line, Direction::ToEn)
        || has_command_identifier_before(line, Direction::ToRu)
        || has_command_identifier_before(line, Direction::ToEn)
    {
        return true;
    }
    let sentence_low = sentence_fragment(context_before).to_lowercase();
    has_cue(&sentence_low, META_CUE_STEMS) || has_cue(&sentence_low, SHELL_CUE_STEMS)
}

/// True when the current sentence/short token context carries a generic
/// config/technical domain cue (used with target-frequency checks so ordinary
/// words in technical sentences still correct).
pub(crate) fn technical_domain_cue(context_before: &str) -> bool {
    let fragment = sentence_fragment(context_before).to_lowercase();
    has_cue(&fragment, CONFIG_CUE_STEMS)
}

/// Context-level guard. Returns a stable reason when the token is part of
/// code, shell, config/technical domain, URL/path or a quoted literal.
pub(crate) fn context_guard_reason(
    token: &str,
    dir: Direction,
    context_before: &str,
) -> Option<&'static str> {
    if context_before.is_empty() {
        return None;
    }
    let line = current_line(context_before);
    if line.trim().is_empty() {
        return None;
    }
    if line_starts_shell_prompt(line) {
        return Some("guard_shell_prompt");
    }
    if line_has_url_or_path(line) {
        return Some("guard_url_or_path_context");
    }
    if line_has_code_punctuation(line) {
        return Some("guard_code_punctuation");
    }
    if line_has_sql_statement(line) {
        return Some("guard_sql_context");
    }
    if has_code_keyword(line, dir) {
        return Some("guard_code_keyword");
    }
    if has_command_identifier_before(line, dir) {
        return Some("guard_command_argument");
    }
    let sentence = sentence_fragment(context_before);
    let sentence_low = sentence.to_lowercase();
    if has_cue(&sentence_low, META_CUE_STEMS) {
        return Some("guard_meta_language_context");
    }
    if has_cue(&sentence_low, SHELL_CUE_STEMS) {
        return Some("guard_shell_domain_cue");
    }
    let bare_len = token
        .trim_end_matches(|c: char| matches!(c, '.' | ',' | '!' | '?' | '…' | '—'))
        .chars()
        .count();
    // Short leading punctuation-key tokens inside an open quote span are
    // literal quotes (e.g. `" 'n "`), not wrong-layout prose; longer words
    // inside quotes still correct like ordinary prose.
    if bare_len <= 2 && token_starts_with_punct_key(token) && unclosed_quote_before(line) {
        return Some("guard_quoted_literal");
    }
    None
}
