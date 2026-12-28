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

/// Casual/social address, greeting and discourse cues used to disambiguate
/// low-frequency short slang targets from technical abbreviations. Matched as
/// complete words (not prefixes) so ordinary verbs/nouns do not trigger.
const CASUAL_ADDRESS_WORDS: &[&str] = &[
    "привет",
    "приветик",
    "здравствуй",
    "здравствуйте",
    "здарова",
    "здорово",
    "доброе",
    "добрый",
    "доброго",
    "здаров",
    "здоров",
    "хай",
    "салют",
    "йоу",
    "чувак",
    "бро",
    "окей",
    "слушай",
    "слушайте",
    "слышь",
    "эй",
    "о",
    "а",
    "ах",
    "ох",
    "эх",
    "ну",
    "да",
    "ладно",
    "ок",
    "хорошо",
    "короче",
    "извини",
    "прости",
    "скажи",
    "скажите",
    "подожди",
    "погоди",
    "блин",
    "чёрт",
    "черт",
    "ага",
    "угу",
    "спасибо",
    "hi",
    "hey",
    "hello",
];

const CASUAL_ADDRESS_STEMS: &[&str] = &[
    "привет",
    "здравств",
    "слушай",
    "слышь",
    "спасиб",
    "извин",
    "подожд",
    "погод",
];

const CASUAL_GREETING_COMPLEMENTS: &[&str] = &[
    "дела",
    "ты",
    "вы",
    "сам",
    "сама",
    "оно",
    "жизнь",
    "настроение",
    "делишки",
    "поживаешь",
    "поживаете",
];

/// Terminal/command-entry cues strong enough to indicate shell context even
/// when a few argument words separate them from the caret. Launch/script
/// words stay local-window-only so ordinary reporting prose still corrects.
const STRONG_SHELL_CONTEXT_STEMS: &[&str] = &[
    "терминал",
    "консол",
    "шелл",
    "terminal",
    "console",
    "shell",
    "набери",
    "введи",
];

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

/// True when `word` is a compact vowel/letter-dropped abbreviation (an
/// ordered subsequence of length >= 2 shorter than the cue word) of any
/// English technical/domain keyword (e.g. `cfg` inside `config`). This is a
/// general structural feature, not a token list.
pub(crate) fn looks_like_technical_abbreviation(word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    if !(2..=3).contains(&w.len()) || !w.iter().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    // Vowel-dropped abbreviations only (e.g. cfg), not ordinary words that
    // happen to be letter subsequences of a keyword.
    if w.iter()
        .any(|c| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y'))
    {
        return false;
    }
    let cues = CONFIG_CUE_STEMS
        .iter()
        .chain(SHELL_CUE_STEMS.iter());
    for cue in cues {
        let c: Vec<char> = cue.chars().collect();
        if c.len() <= w.len()
            || !c.iter().all(|ch| ch.is_ascii_lowercase())
            || c.first() != w.first()
        {
            continue;
        }
        let mut wi = 0usize;
        for &ch in &c {
            if wi < w.len() && w[wi] == ch {
                wi += 1;
            }
        }
        if wi == w.len() {
            return true;
        }
    }
    false
}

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
        .find(|&(_, c)| crate::context::physical_break(c))
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    &context_before[start..]
}

fn word_tokens(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
}

fn ident(s: &str) -> bool {
    assignment_prefix(s)
}

fn added_cli_head(s: &str) -> bool {
    matches!(
        s,
        "gh" | "yarn"
            | "node"
            | "python"
            | "make"
            | "find"
            | "cat"
            | "dir"
            | "echo"
            | "printf"
            | "setx"
            | "pnpm"
    )
}

fn powershell_command(s: &str) -> bool {
    s.split_once('-').is_some_and(|(verb, noun)| {
        [
            "Get",
            "Set",
            "New",
            "Remove",
            "Add",
            "Clear",
            "Write",
            "Read",
            "Move",
            "Copy",
            "Test",
            "Invoke",
            "Start",
            "Stop",
            "Import",
            "Export",
            "Select",
            "Where",
            "ForEach",
            "Out",
            "ConvertTo",
            "ConvertFrom",
        ]
        .iter()
        .any(|x| verb.eq_ignore_ascii_case(x))
            && ident(noun)
    })
}

fn added_command_shape(line: &str) -> bool {
    let mut words = line.split_whitespace();
    let Some(head) = words.next() else {
        return false;
    };
    if !added_cli_head(head) && !known_cli_program(head) && !powershell_command(head) {
        return false;
    }
    let shell = matches!(head, "powershell" | "pwsh" | "bash" | "sh" | "zsh" | "fish")
        || powershell_command(head);
    words.any(|w| {
        w == ">>"
            || shell
                && (w.strip_prefix("$env:").is_some_and(ident)
                    || w.strip_prefix('$').is_some_and(ident))
    })
}

fn declaration_shape(line: &str) -> bool {
    let mut w = line.split_whitespace();
    let Some(first) = w.next() else {
        return false;
    };
    let second = w.next().unwrap_or("");
    let third = w.next().unwrap_or("");
    match first {
        "let" => {
            second.strip_suffix(':').is_some_and(ident) || ident(second) && third.starts_with('=')
        }
        "abstract" | "public" | "private" | "final" | "async" => {
            matches!(second, "class" | "function")
                && (third.is_empty() || ident(third))
                && w.next().is_none()
        }
        "from" => ident(second) && third == "import",
        "new" => second.strip_suffix('<').is_some_and(ident),
        "package" => ident(second) && third.is_empty(),
        _ => false,
    }
}

// Single forward walk over already-supported SELECT roles. The preexisting
// uppercase and punctuation facts remain independent of this prefix grammar.
#[derive(Copy, Clone, PartialEq, Eq)]
enum SelectRole {
    Source,
    Join,
    On,
    Where,
    Group,
    Having,
    Order,
    Limit,
    Union,
}

impl SelectRole {
    fn word(w: &str) -> Option<Self> {
        use SelectRole::*;
        [
            ("join", Join),
            ("on", On),
            ("where", Where),
            ("group", Group),
            ("having", Having),
            ("order", Order),
            ("limit", Limit),
            ("union", Union),
        ]
        .into_iter()
        .find(|(name, _)| w.eq_ignore_ascii_case(name))
        .map(|(_, r)| r)
    }

    fn allows(self, next: Self) -> bool {
        use SelectRole::*;
        match self {
            Source | On => matches!(next, Join | Where | Group | Having | Order | Limit | Union),
            Join => next == On || Source.allows(next),
            Where => matches!(next, Group | Having | Order | Limit | Union),
            Group => matches!(next, Having | Order | Limit | Union),
            Having => matches!(next, Order | Limit | Union),
            Order => matches!(next, Limit | Union),
            Limit => next == Union,
            Union => false,
        }
    }
}

fn select_name(w: &str) -> bool {
    w.split('.').all(ident)
        && !SQL_KEYWORDS
            .iter()
            .chain(["on", "by", "as", "set"].iter())
            .any(|name| w.eq_ignore_ascii_case(name))
}

// A token can contain adjacent punctuation (a=b, p.hue,tint), but two
// whitespace-separated operand words are never an expression by themselves.
fn select_expr(mut w: &str, role: SelectRole, need: &mut bool) -> bool {
    let list = matches!(role, SelectRole::Group | SelectRole::Order);
    while !w.is_empty() {
        let n = w
            .bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.'))
            .count();
        if n > 0 {
            let atom = &w[..n];
            if !*need || !(select_name(atom) || atom.bytes().all(|c| c.is_ascii_digit())) {
                return false;
            }
            *need = false;
            w = &w[n..];
        } else {
            if *need {
                return false;
            }
            let op = w.as_bytes()[0];
            let cmp = matches!(op, b'=' | b'<' | b'>');
            if !(matches!(op, b'+' | b'-' | b'*' | b'/') || (list && op == b',') || (!list && cmp))
            {
                return false;
            }
            let pair = matches!(op, b'<' | b'>') && w.as_bytes().get(1) == Some(&b'=')
                || w.starts_with("<>");
            w = &w[1 + usize::from(pair)..];
            *need = true;
        }
    }
    true
}

enum ProjectionEnd {
    Continue(SelectRole, bool),
    End(bool),
}

fn select_projection<'a>(
    words: &mut impl Iterator<Item = &'a str>,
    compound: bool,
) -> ProjectionEnd {
    let mut need_item = true;
    let mut alias = false;
    let mut marked = compound;
    for token in words.by_ref() {
        let next_role = if token.eq_ignore_ascii_case("from") {
            Some(SelectRole::Source)
        } else if compound && token.eq_ignore_ascii_case("union") {
            Some(SelectRole::Union)
        } else {
            None
        };
        if let Some(next) = next_role {
            return if need_item {
                ProjectionEnd::End(false)
            } else {
                ProjectionEnd::Continue(next, marked)
            };
        }
        if !need_item && token.eq_ignore_ascii_case("as") && !alias {
            need_item = true;
            alias = true;
            marked = true;
            continue;
        }
        for (i, part) in token.split(',').enumerate() {
            if i > 0 {
                if need_item {
                    return ProjectionEnd::End(false);
                }
                need_item = true;
                alias = false;
                marked = true;
            }
            if part.is_empty() {
                continue;
            }
            if !need_item && !alias && matches!(part, "+" | "-" | "*" | "/") {
                need_item = true;
                marked = true;
                continue;
            }
            let name = if compound {
                select_name(part)
            } else {
                part.split('.').all(ident)
            };
            if !need_item
                || !(name || !alias && (part == "*" || part.bytes().all(|c| c.is_ascii_digit())))
            {
                return ProjectionEnd::End(false);
            }
            marked |= part.contains('.') || part == "*";
            need_item = false;
        }
    }

    // A UNION SELECT arm already has two independently corroborated roles.
    ProjectionEnd::End(compound)
}

fn select_tail<'a>(words: impl Iterator<Item = &'a str>, title: bool) -> bool {
    use SelectRole::*;
    let mut words = words.peekable();
    let mut compound = false;
    loop {
        let (mut role, mut marked) = match select_projection(&mut words, compound) {
            ProjectionEnd::End(ok) => return ok,
            ProjectionEnd::Continue(next, marked) => (next, marked),
        };
        loop {
            match role {
                Source | Join => {
                    let Some(relation) = words.next() else {
                        return marked || !title;
                    };
                    if !select_name(relation) {
                        return false;
                    }
                    marked |= relation.contains('.');
                    if words.next_if(|w| w.eq_ignore_ascii_case("as")).is_some() {
                        let Some(alias) = words.next() else {
                            return true;
                        };
                        if !ident(alias) || !select_name(alias) {
                            return false;
                        }
                        marked = true;
                    } else if words.next_if(|w| ident(w) && select_name(w)).is_some()
                        && !marked
                        && words.peek().is_none()
                    {
                        return false;
                    }
                }
                On | Where | Group | Having | Order => {
                    if matches!(role, Group | Order) {
                        let Some(by) = words.next() else { return true };
                        if !by.eq_ignore_ascii_case("by") {
                            return false;
                        }
                    }
                    let mut need = true;
                    while let Some(&w) = words.peek() {
                        if SelectRole::word(w).is_some() {
                            if need {
                                return false;
                            }
                            break;
                        }
                        if !select_expr(w, role, &mut need) {
                            return false;
                        }
                        words.next();
                    }
                }
                Limit => {
                    let Some(n) = words.next() else { return true };
                    if !n.bytes().all(|c| c.is_ascii_digit()) {
                        return false;
                    }
                }
                Union => {
                    let Some(select) = words.next() else {
                        return true;
                    };
                    if !select.eq_ignore_ascii_case("select") {
                        return false;
                    }
                    compound = true;
                    break;
                }
            }
            let Some(w) = words.next() else {
                return marked || !title;
            };
            let Some(next) = SelectRole::word(w) else {
                return false;
            };
            if !role.allows(next) {
                return false;
            }
            marked = true;
            role = next;
        }
    }
}

fn structural_sql(line: &str) -> bool {
    let mut words = line.split_whitespace();
    let Some(head) = words.next() else {
        return false;
    };
    // A second role must follow an operand, not merely another keyword.
    let title = head.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
        && head.as_bytes()[1..].iter().all(u8::is_ascii_lowercase);
    let role = if head.eq_ignore_ascii_case("select") {
        "from"
    } else if head.eq_ignore_ascii_case("update") {
        "set"
    } else if head.eq_ignore_ascii_case("delete") {
        "from"
    } else if head.eq_ignore_ascii_case("insert") {
        "into"
    } else if head.eq_ignore_ascii_case("create")
        || head.eq_ignore_ascii_case("alter")
        || head.eq_ignore_ascii_case("drop")
    {
        "table"
    } else {
        return false;
    };
    let immediate = matches!(role, "into" | "table") || head.eq_ignore_ascii_case("delete");
    let Some(operand) = words.next() else {
        return false;
    };
    if immediate {
        return !title && operand.eq_ignore_ascii_case(role) && words.next().is_some_and(ident);
    }
    if head.eq_ignore_ascii_case("select") {
        return select_tail(std::iter::once(operand).chain(words), title);
    }
    // Only UPDATE reaches here. SET follows the relation, optionally
    // followed by a single alias (with or without AS), not a word list.
    if !operand.split('.').all(ident) {
        return false;
    }
    let Some(next) = words.next() else {
        return false;
    };
    if next.eq_ignore_ascii_case("set") {
        return !title || operand.contains('.');
    }
    let explicit_alias = next.eq_ignore_ascii_case("as");
    if explicit_alias {
        if !words.next().is_some_and(ident) {
            return false;
        }
    } else if !ident(next) {
        return false;
    }
    (!title || explicit_alias || operand.contains('.'))
        && words.next().is_some_and(|w| w.eq_ignore_ascii_case("set"))
}

fn expression_shape(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with('=')
        || trimmed.starts_with("@media ") && trimmed.trim_end().ends_with('(')
    {
        return true;
    }
    for op in ["+=", "-=", "*=", "="] {
        if let Some((left, right)) = trimmed.split_once(op) {
            let name = left.split_whitespace().last().unwrap_or("");
            if ident(name) && (op != "=" || right.trim_start().starts_with(['"', '\''])) {
                return true;
            }
        }
    }
    // These are open prefixes, not evidence about unrelated words later
    // on the same line. A completed infix likewise does not survive prose.
    let mut words = trimmed.split_whitespace().rev();
    let Some(last) = words.next() else {
        return false;
    };
    if let Some(name) = last.strip_suffix("?.").or_else(|| last.strip_suffix('[')) {
        if ident(name) {
            return true;
        }
    }
    if let Some(name) = last.strip_prefix('[').and_then(|s| s.strip_suffix('.')) {
        if ident(name) {
            return true;
        }
    }
    if last
        .strip_suffix('.')
        .and_then(|s| s.split_once('.'))
        .is_some_and(|(a, b)| ident(a) && b.split('.').all(ident))
    {
        // A terminal dotted name alone is an expression; a dotted token
        // inside a sentence is no longer at the caret after whitespace.
        // Other independently witnessed code shapes still take precedence.
        let detached = trimmed.ends_with(char::is_whitespace);
        let before = trimmed
            .trim_end()
            .strip_suffix(last)
            .unwrap_or("")
            .trim_end();
        if !detached || before.is_empty() || before.ends_with(['=', '(', '[', ',', '+', '*']) {
            return true;
        }
    }
    let numeric = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let marked = |s: &str| {
        numeric(s)
            || s.strip_prefix('(')
                .and_then(|x| x.strip_suffix(')'))
                .is_some_and(|inside| numeric(inside) || ident(inside))
    };
    if last
        .split_once(['+', '*'])
        .is_some_and(|(a, b)| numeric(a) && numeric(b))
    {
        return true;
    }
    if let (Some(op), Some(lhs)) = (words.next(), words.next()) {
        if matches!(op, "+" | "-" | "*" | "/")
            && (marked(lhs) && marked(last)
                || words.next().is_none()
                    && (marked(lhs) && ident(last) || ident(lhs) && marked(last)))
        {
            return true;
        }
    }
    false
}

fn address_shape(tok: &str) -> bool {
    let clean = tok
        .strip_prefix("mailto:")
        .unwrap_or(tok)
        .trim_end_matches(':');
    if let Some((local, host)) = clean.split_once('@') {
        if !local.is_empty()
            && !host.is_empty()
            && local
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
            && host.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return true;
        }
    }
    if let Some(rest) = tok.strip_prefix("www.") {
        if rest.split_once('/').is_some_and(|(host, _)| {
            host.split_once('.')
                .is_some_and(|(a, b)| ident(a) && ident(b))
        }) {
            return true;
        }
    }
    if let Some(rest) = tok
        .strip_prefix("\\\\")
        .or_else(|| tok.strip_prefix("..\\"))
        .or_else(|| tok.strip_prefix(".\\"))
    {
        if rest.contains('\\')
            && (!tok.starts_with("\\\\") || rest.trim_end_matches('\\').contains('\\'))
            && rest.trim_end_matches('\\').split('\\').all(|p| {
                !p.is_empty()
                    && p.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
        {
            return true;
        }
    }
    tok.strip_suffix(':')
        .and_then(|s| s.rsplit_once('.'))
        .is_some_and(|(base, ext)| {
            ident(base)
                && (1..=5).contains(&ext.len())
                && ext.bytes().all(|b| b.is_ascii_alphabetic())
        })
}
fn line_has_url_or_path(line: &str) -> bool {
    for tok in line.split_whitespace() {
        if address_shape(tok) || tok.contains("://") {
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
    if structural_sql(line) {
        return true;
    }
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

pub(crate) fn known_cli_program(program: &str) -> bool {
    const CLI_PROGRAMS: &[&str] = &[
        "apt",
        "awk",
        "bash",
        "builtin",
        "cargo",
        "cd",
        "chmod",
        "chown",
        "cmd",
        "cp",
        "curl",
        "docker",
        "doas",
        "env",
        "exec",
        "fish",
        "git",
        "gpg",
        "grep",
        "kubectl",
        "ls",
        "mkdir",
        "mv",
        "nohup",
        "npm",
        "npx",
        "openssl",
        "pip",
        "powershell",
        "pwsh",
        "rg",
        "rm",
        "rsync",
        "scp",
        "sed",
        "sh",
        "ssh",
        "ssh-add",
        "sudo",
        "systemctl",
        "wget",
        "xargs",
        "zsh",
    ];
    CLI_PROGRAMS.contains(&program)
        || ["./", "../", ".\\", "..\\"].iter().any(|prefix| {
            program
                .strip_prefix(prefix)
                .is_some_and(|tail| !tail.is_empty())
        })
        || program.rsplit_once('.').is_some_and(|(_, ext)| {
            ["exe", "cmd", "bat", "ps1", "sh"]
                .iter()
                .any(|suffix| ext.eq_ignore_ascii_case(suffix))
        })
}

// Cooked argv facts must outlive the fixed vocabulary scratch. These states
// recognize structural shapes; a long unknown name never aliases a short one.
#[derive(Default)]
struct WordShape {
    prefix: [u8; 4],
    len: usize,
    ext: [u8; 3],
    ext_len: Option<usize>,
    option: u8, // 1: first dash, 2: second dash, 3: name, 4: value, 5: invalid
}
impl WordShape {
    fn accept(&mut self, c: char) {
        let b = if c.is_ascii() { c as u8 } else { 0xff };
        if self.len < self.prefix.len() {
            self.prefix[self.len] = b;
        }
        self.len += 1;
        if c == '.' {
            self.ext_len = Some(0);
        } else if let Some(n) = self.ext_len.as_mut() {
            if *n < self.ext.len() {
                self.ext[*n] = b.to_ascii_lowercase();
            }
            *n = (*n + 1).min(4);
        }
        self.option = match (self.option, b) {
            (0, b'-') => 1,
            (1, b'-') => 2,
            (1 | 2, b'a'..=b'z' | b'A'..=b'Z' | b'_') | (2, b'0'..=b'9') => 3,
            (3, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-' | b'.') => 3,
            (3, b'=') | (4, _) => 4,
            _ => 5,
        };
    }
    fn path(&self) -> bool {
        let first = &self.prefix[..self.len.min(4)];
        (self.len > 2 && (first.starts_with(b"./") || first.starts_with(b".\\")))
            || (self.len > 3 && (first.starts_with(b"../") || first.starts_with(b"..\\")))
            || self.ext_len.is_some_and(|n| {
                n <= 3 && matches!(&self.ext[..n], b"exe" | b"cmd" | b"bat" | b"ps1" | b"sh")
            })
    }
}

fn is_shell_escape(quote: Option<char>, next: char) -> bool {
    match quote {
        Some('\'') => false,
        Some('"') => matches!(next, '$' | '`' | '"' | '\\'),
        _ => {
            next.is_whitespace()
                || matches!(next, '\'' | '"' | '\\' | ';' | '|' | '&' | '`' | '-' | '=')
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
enum CliCue {
    #[default]
    None,
    Syntax,
    PositionalArguments,
}
#[derive(Default)]
struct Segment {
    words: usize,
    explicit: bool,
    plausible: bool,
    collision: bool,
    prose_collision: bool,
    bash: bool,
    wrapper: bool,
    dispatch_syntax: bool,
    lookup: bool,
    narrative: bool,
    subject: bool,
    option: bool,
    confirmed_option: bool,
    new_head: bool,
    powershell_head: bool,
    operand: bool,
    shell_operand: bool,
    plain: usize,
    function: bool,
    term: bool,
    bare_term: bool,
    restart: bool,
    resumed: bool,
    after: usize,
}
fn subject(w: &str) -> bool {
    ["we", "she", "he", "they", "i", "you", "it"]
        .iter()
        .any(|x| w.eq_ignore_ascii_case(x))
}
fn discourse(w: &str) -> bool {
    ["then", "next", "now", "but", "so", "and", "or"]
        .iter()
        .any(|x| w.eq_ignore_ascii_case(x))
        || subject(w)
}
fn function_word(w: &str) -> bool {
    [
        "a", "an", "in", "around", "the", "on", "to", "with", "of", "her", "his", "their", "our",
        "your", "my", "by", "past",
    ]
    .iter()
    .any(|x| w.eq_ignore_ascii_case(x))
}
fn shell_quote(c: char) -> Option<char> {
    match c {
        '\'' | '‘' | '’' => Some('\''),
        '"' | '“' | '”' => Some('"'),
        _ => None,
    }
}
fn orthographic(token: &str, i: usize, c: char, prev: Option<char>, next: Option<char>) -> bool {
    if !matches!(c, '\'' | '’')
        || !prev.is_some_and(char::is_alphabetic)
        || !next.is_some_and(char::is_alphabetic)
    {
        return false;
    }
    let tail = &token[i + c.len_utf8()..];
    let atom = tail
        .split(|k: char| !k.is_alphabetic())
        .next()
        .unwrap_or("");
    !tail[atom.len()..]
        .chars()
        .next()
        .is_some_and(|k| shell_quote(k) == Some('\''))
        && (next.is_some_and(char::is_uppercase)
            || token.chars().next().is_some_and(char::is_uppercase)
            || ["t", "s", "d", "m", "ll", "re", "ve"]
                .iter()
                .any(|suffix| atom.eq_ignore_ascii_case(suffix)))
}
fn assignment_prefix(w: &str) -> bool {
    w.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && w.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
impl Segment {
    fn push(&mut self, raw: &str, complete: bool) {
        // Only short names can match the vocabulary. Preserve whether the
        // name preceding '=' was an option even if its operand is very long.
        let mut buf = [0u8; 96];
        let mut n = 0;
        let mut overflow = false;
        let mut quote = None;
        let mut it = raw.char_indices().peekable();
        let mut shape = WordShape::default();
        let mut spelled = false;
        while let Some((i, mut c)) = it.next() {
            let inner = orthographic(
                raw,
                i,
                c,
                raw[..i].chars().next_back(),
                it.peek().map(|&(_, v)| v),
            );
            if let Some(q) = shell_quote(c).filter(|_| !inner) {
                spelled = true;
                if quote == Some(q) {
                    quote = None;
                    continue;
                }
                if quote.is_none() {
                    quote = Some(q);
                    continue;
                }
            }
            if c == '\\'
                && it
                    .peek()
                    .is_some_and(|&(_, next)| is_shell_escape(quote, next))
            {
                spelled = true;
                c = it.next().unwrap().1;
            }
            shape.accept(c);
            let len = c.len_utf8();
            if !overflow && n + len <= buf.len() {
                c.encode_utf8(&mut buf[n..n + len]);
                n += len;
            } else {
                overflow = true;
            }
        }
        let w = if overflow {
            ""
        } else {
            std::str::from_utf8(&buf[..n]).unwrap_or("")
        };
        let plain = !w.is_empty() && w == raw && w.bytes().all(|b| b.is_ascii_alphabetic());
        if self.term {
            if self.after == 0 {
                self.restart = complete && plain && discourse(w);
            }
            if self.after == 1 {
                self.resumed = self.restart && complete && plain;
            }
            self.after = self.after.saturating_add(1);
            return;
        }
        if complete && w == "--" {
            self.term = true;
            self.bare_term = w == raw;
            return;
        }
        let option = matches!(shape.option, 3 | 4);
        let path = shape.path();
        if self.words == 0 {
            self.powershell_head = !spelled && powershell_command(w);
            self.new_head = !spelled && added_cli_head(w);
            self.collision = matches!(w, "bash" | "cargo" | "curl" | "fish" | "pip");
            self.prose_collision = ["bash", "cargo", "curl", "fish", "pip"]
                .iter()
                .any(|name| w.eq_ignore_ascii_case(name));
            self.bash = w == "bash";
            self.wrapper = matches!(w, "command" | "time" | "env" | "exec" | "sudo" | "builtin");
            self.dispatch_syntax = self.wrapper && known_cli_program(w);
            self.explicit = (path || known_cli_program(w)) && !self.collision && !self.wrapper;
            self.narrative = subject(w)
                || function_word(w)
                || [
                    "when", "while", "after", "before", "how", "what", "why", "where", "well",
                    "that", "this", "these", "those",
                ]
                .iter()
                .any(|x| w.eq_ignore_ascii_case(x));
            self.plausible = raw.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && raw
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
        } else {
            if self.wrapper {
                if option {
                    self.lookup = true;
                    self.wrapper = false;
                } else if !matches!(w, "command" | "time" | "env" | "exec" | "sudo" | "builtin") {
                    if path || known_cli_program(w) {
                        self.explicit = true;
                        self.wrapper = false;
                    } else if !w.split_once('=').is_some_and(|(k, _)| assignment_prefix(k)) {
                        self.wrapper = false;
                    }
                }
            }
            if self.subject && plain && !self.option && !self.operand && !self.shell_operand {
                self.narrative = true;
            }
            self.subject = !self.option && plain && subject(w);
            self.operand |= path;
            self.shell_operand |= spelled && !self.narrative;
            self.function |= plain && function_word(w);
            if plain {
                self.plain = self.plain.saturating_add(1);
            }
        }
        self.confirmed_option |= option && complete && !spelled;
        self.option |= option;
        self.words = self.words.saturating_add(1);
    }
    fn cue(&self) -> CliCue {
        let explicit = self.explicit
            || (!self.narrative && self.plausible && !self.lookup && (self.option || self.operand));
        if self.term && explicit {
            return CliCue::PositionalArguments;
        }
        if self.narrative && !self.explicit {
            return CliCue::None;
        }
        if self.term && self.prose_collision && self.shell_operand && !self.narrative {
            return CliCue::PositionalArguments;
        }
        if self.term && self.prose_collision && self.bare_term && self.plain >= 2 && self.resumed {
            return CliCue::None;
        }
        if self.term && self.bash {
            return CliCue::PositionalArguments;
        }
        if self.collision
            && !self.term
            && !self.option
            && !self.operand
            && !self.shell_operand
            && self.function
            && self.plain >= 2
        {
            return CliCue::None;
        }
        if explicit
            || self.dispatch_syntax
            || self.collision
            || self.option
            || self.lookup
            || self.term && (self.plausible || self.words == 0)
        {
            CliCue::Syntax
        } else {
            CliCue::None
        }
    }
}

#[derive(Default)]
struct CliFacts {
    guard_start: usize,
    cue: CliCue,
    assignment: bool,
    proven_syntax: bool,
}

// One stream over original UTF-8 spans. Active argv and credential values
// intentionally have different quote/delimiter rules; neither sees a
// normalized copy or invents a close at end-of-prefix.
#[derive(Clone, Copy)]
struct Event {
    i: usize,
    c: char,
    prev: Option<char>,
    next: Option<char>,
}
#[derive(Default)]
struct Argv {
    retired: usize,
    seg: Segment,
    chain: bool,
    start: Option<usize>,
    quote: Option<char>,
    assignment: bool,
    citation: bool,
    escaped: bool,
}
impl Argv {
    fn observe(&mut self, line: &str, Event { i, c, prev, next }: Event) {
        if self.escaped {
            self.escaped = false;
            return;
        }

        let inner_apostrophe = self
            .start
            .is_some_and(|s| orthographic(&line[s..], i - s, c, prev, next));
        if !self.citation
            && self.quote.is_none()
            && (c.is_whitespace() || matches!(c, ';' | '|' | '&' | '`'))
        {
            if let Some(s) = self.start.take() {
                self.seg.push(&line[s..i], true);
            }
            self.assignment = false;
            if c == '`' && self.seg.narrative {
                self.citation = true;
            } else if !c.is_whitespace() {
                let background = c == '&' && prev != Some('&') && next != Some('&');
                if (c == ';' || background)
                    && self.seg.cue() != CliCue::None
                    && (self.seg.explicit
                        || self.seg.option
                        || self.seg.collision
                        || self.seg.dispatch_syntax)
                {
                    self.retired = i + c.len_utf8();
                }
                self.chain = !background
                    && matches!(c, '|' | '&')
                    && (self.chain || self.seg.cue() != CliCue::None);
                self.seg = Segment::default();
            }
        } else if self.citation {
            if c == '`' {
                self.citation = false;
            }
        } else {
            let s = *self.start.get_or_insert(i);
            if let Some(q) = shell_quote(c).filter(|_| !inner_apostrophe) {
                if self.quote == Some(q) {
                    self.quote = None;
                } else if self.quote.is_none() {
                    self.quote = Some(q);
                    self.assignment |= line[s..i].strip_suffix('=').is_some_and(assignment_prefix);
                }
            } else if c == '\\' && next.is_some_and(|n| is_shell_escape(self.quote, n)) {
                self.escaped = true;
            }
        }
    }
    fn finish(mut self, line: &str) -> CliFacts {
        if let Some(s) = self.start {
            self.seg.push(&line[s..], false);
        }
        let cue = match self.seg.cue() {
            CliCue::None if self.chain && !self.seg.narrative => CliCue::Syntax,
            other => other,
        };
        let corroborated = self.seg.confirmed_option
            || self.seg.operand
            || self.seg.dispatch_syntax
            || (self.chain && self.seg.explicit);
        let proven_syntax = !self.seg.narrative
            && self.quote.is_none()
            && !self.citation
            && ((self.seg.powershell_head || self.seg.new_head) && corroborated
                || cue != CliCue::None
                    && self.seg.explicit
                    && self.seg.confirmed_option
                    && (self.seg.operand || self.chain));
        CliFacts {
            proven_syntax,
            cue,
            assignment: self.assignment,
            guard_start: if self.seg.narrative && self.seg.words >= 2 {
                self.retired
            } else {
                0
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    None,
    Weak,
    Active,
}
fn numeral(w: &str) -> bool {
    (!w.is_empty()
        && w.len() <= 9
        && w.chars()
            .all(|c| c.is_ascii_digit() || ('０'..='９').contains(&c)))
        || matches!(
            w,
            "one"
                | "two"
                | "three"
                | "four"
                | "five"
                | "six"
                | "seven"
                | "eight"
                | "nine"
                | "ten"
                | "eleven"
                | "twelve"
                | "sixteen"
                | "twenty"
                | "twenty-four"
        )
}
fn unit(w: &str) -> bool {
    matches!(
        w.trim_end_matches('s'),
        "digit" | "word" | "character" | "letter"
    )
}
fn width(a: &[&str]) -> usize {
    match a {
        [n, u, ..] if numeral(n) && unit(u) => 2,
        [w, ..]
            if w.split_once('-')
                .is_some_and(|(n, u)| numeral(n) && unit(u)) =>
        {
            1
        }
        _ => 0,
    }
}
fn noun(a: &[&str], entry: bool) -> Option<usize> {
    let mut i = 0;
    let mut has_width = false;
    while let Some(&w) = a.get(i) {
        if i > 10 {
            return None;
        }
        let n = width(&a[i..]);
        if n != 0 {
            i += n;
            has_width = true;
            continue;
        }
        if matches!(
            w,
            "the"
                | "a"
                | "an"
                | "your"
                | "new"
                | "current"
                | "old"
                | "ssh"
                | "gpg"
                | "sudo"
                | "key"
                | "unlock"
                | "login"
                | "master"
                | "admin"
                | "account"
                | "encryption"
                | "temporary"
                | "email"
                | "sms"
                | "ваш"
                | "свой"
                | "новый"
                | "текущий"
                | "старый"
                | "шестизначный"
        ) || w.ends_with("'s")
        {
            i += 1;
        } else {
            break;
        }
    }
    let n = match &a[i..] {
        ["password" | "passphrase" | "passcode" | "passkey" | "pin" | "otp" | "totp" | "пароль"
        | "пин" | "пин-код" | "pin-код", ..] => 1,
        ["code", ..] if has_width && entry => 1,
        ["verification" | "authenticator" | "2fa" | "mfa", "code" | "codes", ..]
        | ["seed", "phrase", ..]
        | ["recovery" | "backup", "code" | "codes" | "phrase" | "key", ..]
        | ["security", "code" | "answer", ..]
        | ["access" | "api", "token" | "key", ..]
        | ["authentication" | "auth", "code" | "token", ..]
        | ["код", "подтверждения" | "доступа", ..]
        | ["одноразовый", "код", ..] => 2,
        ["one-time" | "two-factor" | "multi-factor", "code" | "password" | "passcode", ..] => 2,
        ["one-time" | "two-factor" | "multi-factor", "authentication" | "verification" | "security", "code", ..]
        | ["one", "time", "password" | "code", ..] => 3,
        ["код", ..] if entry => 1,
        _ => return None,
    };
    Some(i + n)
}
// The normalized terms borrow one slab. A bit at the first folded byte
// preserves the original case of that *particular* word without rescanning
// the body or copying an entity name.
struct OriginalCase {
    base: usize,
    upper: [u64; 48],
}
impl OriginalCase {
    fn proper(&self, term: &str) -> bool {
        if term.is_empty() {
            return false;
        }
        let i = term.as_ptr() as usize - self.base;
        self.upper
            .get(i / 64)
            .is_some_and(|w| w & (1 << (i % 64)) != 0)
    }
}
fn entity(a: &[&str], original: &OriginalCase) -> bool {
    let mut a = a;
    while let ["your" | "my" | "the" | "a" | "this", tail @ ..] = a {
        a = tail;
    }
    match a {
        ["phone"
        | "mobile"
        | "device"
        | "app"
        | "account"
        | "identity"
        | "user"
        | "application"
        | "email"
        | "authenticator"
        | "приложения"]
        | ["private", "key"]
        | ["учётной" | "учетной", "записи"] => true,
        [] => false,
        _ if a.len() <= 4 => {
            let names = a.strip_suffix(&["account"]).unwrap_or(a);
            !names.is_empty()
                && names.len() <= 3
                && names
                    .iter()
                    .all(|n| matches!(*n, "inc." | "corp." | "ltd.") || original.proper(n))
        }
        _ => false,
    }
}
fn request(mut a: &[&str], body: &OriginalCase, bare: bool) -> bool {
    while let ["please" | "пожалуйста" | "[sudo]" | "[ssh]" | "[gpg]", tail @ ..] = a {
        a = tail;
    }
    let entry = matches!(
        a.first(),
        Some(
            &("enter"
                | "re-enter"
                | "reenter"
                | "type"
                | "retype"
                | "re-type"
                | "paste"
                | "input"
                | "confirm"
                | "repeat"
                | "provide"
                | "supply"
                | "введите"
                | "повторите"
                | "подтвердите"
                | "укажите"
                | "вставьте")
        )
    );
    if entry {
        a = &a[1..];
    } else if !bare {
        return false;
    }
    let Some(n) = noun(a, entry) else {
        return false;
    };
    a = &a[n..];
    if let ["or", tail @ ..] = a {
        let Some(n) = noun(tail, entry) else {
            return false;
        };
        a = &tail[n..];
    }
    let mut annotations = 0;
    loop {
        match a {
            ["again" | "here" | "below" | "now" | "please" | "здесь" | "ниже" | "сейчас", tail @ ..] => {
                a = tail
            }
            ["ещё", "раз", tail @ ..] => a = tail,
            ["(again)" | "(otp)" | "(totp)" | "(required)" | "[required]" | "*", tail @ ..] => {
                annotations += 1;
                a = tail;
            }
            [n, u, tail @ ..]
                if [('(', ')'), ('[', ']')].iter().any(|&(open, close)| {
                    n.strip_prefix(open).is_some_and(numeral)
                        && u.strip_suffix(close).is_some_and(unit)
                }) =>
            {
                annotations += 1;
                a = tail;
            }
            [n, u, qualifier, tail @ ..]
                if unit(u)
                    && [('(', ')'), ('[', ']')].iter().any(|&(open, close)| {
                        n.strip_prefix(open).is_some_and(numeral)
                            && qualifier.strip_suffix(close) == Some("required")
                    }) =>
            {
                annotations += 1;
                a = tail;
            }
            _ => break,
        }
        if annotations > 2 {
            return false;
        }
    }
    match a {
        [] => true,
        ["and" | "then", "press" | "hit", "return" | "enter" | "submit"] => true,
        ["to", "continue"] | ["to", "sign" | "log", "in"] => true,
        ["to", "sign" | "log", "in", "to", e @ ..]
        | ["to", "verify", e @ ..]
        | ["for" | "from" | "to" | "of" | "из" | "от" | "для", e @ ..] => entity(e, body),
        ["sent" | "delivered", "to" | "from", e @ ..] => entity(e, body),
        _ => false,
    }
}
// A field delimiter consumes the preceding grammar segment, including
// rejected ones. Only the anchor permissions survive it, never its text.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Anchor {
    #[default]
    Root,
    Greeting,
    Imperative,
    Closed,
}
fn greeting(s: &str) -> bool {
    let mut words = s.split_whitespace();
    words.next().is_some_and(|w| {
        ["welcome", "hello", "hi", "здравствуйте", "привет"]
            .iter()
            .any(|v| w.chars().flat_map(char::to_lowercase).eq(v.chars()))
    }) && words.take(3).count() <= 2
}
fn label(input: &str, anchor: Anchor, bare: bool) -> bool {
    // At most 32 words / 768 original bytes per supported production.
    // A long preface cannot veto a subsequent independently anchored label.
    let input = input.trim();
    let mut left = input.len().saturating_sub(768);
    while !input.is_char_boundary(left) {
        left += 1;
    }
    let span = &input[left..];
    if !span.chars().any(char::is_alphabetic) {
        return false;
    }
    // Unicode lowercase can expand (e.g. dotted I). UTF-8 capacity here is
    // four times the input bound, not an allocation per token or per suffix.
    let mut buf = [0u8; 3072];
    let mut original = OriginalCase {
        base: buf.as_ptr() as usize,
        upper: [0; 48],
    };
    let mut n = 0;
    for c in span.chars() {
        if c.is_uppercase() {
            original.upper[n / 64] |= 1 << (n % 64);
        }
        let c = match c {
            '‘' | '’' => '\'',
            '‐' | '‑' | '–' => '-',
            _ => c,
        };
        for folded in c.to_lowercase() {
            n += folded.encode_utf8(&mut buf[n..]).len();
        }
    }
    let text = std::str::from_utf8(&buf[..n])
        .unwrap()
        .trim_end_matches('.');
    // Walk the words once from right to left. Every candidate shares the
    // same normalized tail; there is no split/collect/normalize per restart.
    let mut words = [""; 32];
    let mut at = words.len();
    // Bare noun restarts after punctuation need a greeting of <=3 atoms.
    // Mark that bounded prefix once. An offset inside a word counts as one.
    let first = text
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '—'))
        .next()
        .unwrap_or("");
    let greet = left == 0
        && anchor == Anchor::Root
        && bare
        && matches!(
            first,
            "welcome" | "hello" | "hi" | "здравствуйте" | "привет"
        );
    let greet_limit = if greet {
        text.split_whitespace()
            .nth(3)
            .map_or(text.len(), |w| w.as_ptr() as usize - text.as_ptr() as usize)
    } else {
        0
    };
    for raw in text.split_whitespace().rev() {
        // A suffix and its atom share their trailing comma run. Find its
        // boundary once, not once per delimiter in an overlapping suffix.
        let trimmed = raw.trim_end_matches(',');
        let start = raw.as_ptr() as usize - text.as_ptr() as usize;
        // The final comma contributes the already-collected word tail.
        // Earlier delimiters in this trailing run would each prepend an
        // empty word, which cannot start a request (bare or imperative).
        if trimmed.len() < raw.len()
            && request(
                &words[at..],
                &original,
                greet && start + raw.len() - 1 <= greet_limit,
            )
        {
            return true;
        }
        for (off, sep) in trimmed
            .char_indices()
            .rev()
            .filter(|(_, c)| matches!(c, ',' | '—'))
        {
            let allow_bare = greet && start + off <= greet_limit;
            let next = off + sep.len_utf8();
            if next == raw.len() {
                if request(&words[at..], &original, allow_bare) {
                    return true;
                }
            } else if next < trimmed.len() && at > 0 {
                words[at - 1] = &trimmed[next..];
                if request(&words[at - 1..], &original, allow_bare) {
                    return true;
                }
            }
        }
        if at == 0 {
            return false;
        }
        at -= 1;
        words[at] = trimmed;
    }
    left == 0
        && anchor != Anchor::Closed
        && request(
            &words[at..],
            &original,
            bare && matches!(anchor, Anchor::Root | Anchor::Greeting),
        )
}
fn wrapper(c: char) -> Option<char> {
    match c {
        '"' | '\'' => Some(c),
        '‘' | '’' => Some('’'),
        '“' => Some('”'),
        '«' => Some('»'),
        '(' => Some(')'),
        _ => None,
    }
}
fn stop(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | ';' | '…')
}
fn clause(s: &str) -> bool {
    let mut w = s.split_whitespace();
    let Some(first) = w.next() else {
        return false;
    };
    if first.len() > 64 {
        return false;
    }
    if first.ends_with([':', '：', '>']) && first.chars().next().is_some_and(char::is_alphabetic) {
        return true;
    }
    let is = |w: &str, candidates: &[&str]| {
        candidates
            .iter()
            .any(|v| w.chars().flat_map(char::to_lowercase).eq(v.chars()))
    };
    let pronoun = |s: &str| subject(s) || is(s, &["мы", "она", "они", "он"]);
    // Only a temporal adjunct may have an attached comma. In both spellings
    // require the same visible subject and alphabetic predicate-shaped atom.
    let marker = first.strip_suffix(',').unwrap_or(first);
    if is(
        marker,
        &[
            "then",
            "now",
            "next",
            "today",
            "afterwards",
            "после",
            "затем",
            "теперь",
            "yesterday",
            "tomorrow",
            "вчера",
            "завтра",
        ],
    ) {
        return w.next().is_some_and(pronoun)
            && w.next().is_some_and(|v| v.chars().all(char::is_alphabetic));
    }
    if pronoun(first) {
        return w.next().is_some();
    }
    is(
        first,
        &[
            "enter",
            "type",
            "paste",
            "provide",
            "введите",
            "вставьте",
            "password",
            "pin",
            "verification",
        ],
    )
}

// A passive literal has one owner. Its opener records whether the legacy
// mention policy masks labels and sentence punctuation; all literals contain
// semicolons, even when their contents remain visible to those other rules.
#[derive(Clone, Copy)]
struct Literal {
    close: char,
    mention: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PassiveRole {
    Text,
    EscapeLead,
    Escaped,
    Open,
    Inside,
    Close,
    Annotation,
    SepTop,
    SepContained,
}

struct PassiveEvent {
    role: PassiveRole,
    mentioned_before: bool,
    mentioned_after: bool,
}

#[derive(Default)]
struct PassiveLex {
    literal: Option<Literal>,
    escape_next: bool,
    round: usize,
    square: usize,
}

impl PassiveLex {
    fn in_mention(&self) -> bool {
        self.literal.is_some_and(|literal| literal.mention)
    }

    fn step(&mut self, Event { c, prev, next, .. }: Event) -> PassiveEvent {
        use PassiveRole::*;
        let mentioned_before = self.in_mention();
        let role = if self.escape_next {
            self.escape_next = false;
            Escaped
        } else if c == '\\' {
            self.escape_next = true;
            EscapeLead
        } else if let Some(literal) = self.literal {
            let word_apostrophe = matches!(c, '\'' | '\u{2019}')
                && prev.is_some_and(char::is_alphanumeric)
                && next.is_some_and(char::is_alphanumeric);
            if c == literal.close && !word_apostrophe {
                self.literal = None;
                Close
            } else if c == ';' {
                SepContained
            } else {
                Inside
            }
        } else {
            let close = match c {
                '\u{201c}' | '\u{00ab}' | '\u{2018}' => wrapper(c),
                '"' | '\'' | '\u{0060}' if !prev.is_some_and(char::is_alphanumeric) => Some(c),
                _ => None,
            };
            if let Some(close) = close {
                self.literal = Some(Literal {
                    close,
                    mention: c != '\u{0060}' && prev.is_none_or(char::is_whitespace),
                });
                Open
            } else {
                match c {
                    '(' | ')' | '[' | ']' => {
                        match c {
                            '(' => self.round += 1,
                            ')' => self.round = self.round.saturating_sub(1),
                            '[' => self.square += 1,
                            _ => self.square = self.square.saturating_sub(1),
                        }
                        Annotation
                    }
                    ';' if self.round == 0 && self.square == 0 => SepTop,
                    ';' => SepContained,
                    _ => Text,
                }
            }
        };
        PassiveEvent {
            role,
            mentioned_before,
            mentioned_after: self.in_mention(),
        }
    }
}

#[cfg(test)]
#[path = "guard_ordinary_roles.rs"]
mod ordinary_roles;

#[derive(Default)]
struct Response {
    passive: PassiveLex,
    start: usize,
    anchor: Anchor,
    active: bool,
    stack: [char; 4],
    depth: usize,
    active_escape: bool,
    terminal: bool,
    pending: bool,
    opaque: bool,
}
impl Response {
    fn observe(&mut self, line: &str, event @ Event { i, c, prev, next }: Event) {
        if self.opaque {
            return;
        }
        let separated = prev.is_none_or(char::is_whitespace);
        if self.active && self.depth == 0 && self.pending && separated && !c.is_whitespace() {
            if clause(&line[i..]) {
                self.active = false;
                self.passive = PassiveLex::default();
                self.start = i;
                self.anchor = Anchor::Root;
            }
            self.pending = false;
            self.terminal = false;
        }
        if self.active {
            if self.active_escape {
                self.active_escape = false;
                self.terminal = false;
            } else if c == '\\' {
                self.active_escape = true;
                self.terminal = false;
            } else if self.depth > 0
                && c == self.stack[self.depth - 1]
                && !(matches!(c, '\'' | '’')
                    && prev.is_some_and(char::is_alphanumeric)
                    && next.is_some_and(char::is_alphanumeric))
            {
                self.depth -= 1;
                if self.depth == 0 {
                    self.pending = self.terminal;
                }
            } else if let Some(end) =
                wrapper(c).filter(|_| separated || i == self.start || prev == Some('('))
            {
                if self.depth == self.stack.len() {
                    self.opaque = true;
                    return;
                }
                self.stack[self.depth] = end;
                self.depth += 1;
                self.terminal = false;
            } else if stop(c) {
                self.terminal = true;
                self.pending = self.depth == 0;
            } else if !c.is_whitespace() {
                self.terminal = false;
                self.pending = false;
            }
        } else {
            let observed = self.passive.step(event);
            if self.start == i && c.is_whitespace() {
                self.start += c.len_utf8();
                return;
            }
            if observed.mentioned_before || observed.mentioned_after {
                return;
            }
            self.passive_punctuation(line, event, observed.role);
        }
    }

    fn passive_punctuation(
        &mut self,
        line: &str,
        Event { i, c, next, .. }: Event,
        role: PassiveRole,
    ) {
        if role == PassiveRole::SepTop {
            // A preface licenses an independent imperative, not a bare noun.
            self.start = i + c.len_utf8();
            self.anchor = Anchor::Imperative;
        } else if matches!(c, ':' | '：' | '>') {
            let chunk = &line[self.start..i];
            if label(chunk, self.anchor, true) {
                self.active = true;
                self.active_escape = false;
                self.terminal = false;
                self.pending = false;
            } else {
                self.anchor = if c == '>' {
                    Anchor::Closed
                } else if self.anchor == Anchor::Root && greeting(chunk) {
                    Anchor::Greeting
                } else {
                    Anchor::Imperative
                };
            }
            self.start = i + c.len_utf8();
        } else if matches!(c, '.' | '!' | '?' | '…') && next.is_some_and(char::is_whitespace) {
            let abbr = c == '.'
                && line[self.start..i]
                    .split_whitespace()
                    .next_back()
                    .is_some_and(|w| {
                        ["inc", "ltd", "corp"]
                            .iter()
                            .any(|v| w.eq_ignore_ascii_case(v))
                    });
            if !abbr {
                self.anchor = Anchor::Root;
                self.start = i + c.len_utf8();
            }
        }
    }
    fn finish(&self, line: &str) -> Field {
        if self.active {
            Field::Active
        } else if label(&line[self.start..], self.anchor, false) {
            Field::Weak
        } else {
            Field::None
        }
    }
}

fn lexical_facts(line: &str) -> (CliFacts, Field) {
    let mut argv = Argv::default();
    let mut field = Response::default();
    let mut it = line.char_indices().peekable();
    let mut prev = None;
    while let Some((i, c)) = it.next() {
        let event = Event {
            i,
            c,
            prev,
            next: it.peek().map(|(_, n)| *n),
        };
        argv.observe(line, event);
        field.observe(line, event);
        if argv.retired == i + c.len_utf8() && !field.active && !field.passive.in_mention() {
            field.start = argv.retired;
            field.anchor = Anchor::Root;
        }
        prev = Some(c);
    }
    (argv.finish(line), field.finish(line))
}
fn has_cue(fragment: &str, cues: &[&str]) -> bool {
    word_tokens(fragment).any(|word| cues.iter().any(|cue| word.starts_with(cue)))
}

fn sentence_fragment(context_before: &str) -> &str {
    let start = context::last_sentence_boundary(context_before);
    &context_before[start..]
}

fn active_sentence(context_before: &str) -> &str {
    let line_start = context_before
        .char_indices()
        .rev()
        .find(|&(_, c)| crate::context::physical_break(c))
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    let line = &context_before[line_start..];
    let first = context::last_sentence_boundary(line);
    let tail = &line[first..];
    if tail.chars().any(|c| c.is_alphanumeric()) || first == 0 {
        return tail;
    }
    // Sentence-initial token after punctuation (e.g. "Привет... "): use the
    // preceding fragment for a casual-address/social cue.
    &line[..first]
}

/// Last few complete words before the caret, for local command-context checks.
fn recent_words(line: &str, limit: usize) -> Vec<String> {
    let mut words: Vec<String> = word_tokens(line).collect();
    if words.len() > limit {
        words.drain(0..words.len() - limit);
    }
    words
}

const LOCAL_COMMAND_WINDOW: usize = 2;

fn recent_shell_cue(context_before: &str) -> bool {
    let line = current_line(context_before);
    let recent = recent_words(line, LOCAL_COMMAND_WINDOW);
    if recent.iter().any(|word| {
        SHELL_CUE_STEMS
            .iter()
            .any(|cue| word.starts_with(cue))
    }) {
        return true;
    }
    let active_low = active_sentence(context_before).to_lowercase();
    has_cue(&active_low, STRONG_SHELL_CONTEXT_STEMS)
}

fn is_casual_address_word(word: &str) -> bool {
    CASUAL_ADDRESS_WORDS.contains(&word)
        || CASUAL_ADDRESS_STEMS
            .iter()
            .any(|stem| word.starts_with(stem))
}

/// True when the immediately preceding social/casual address or greeting
/// context supports a short slang target (e.g. greeting + abbreviation).
/// Recognition is lexical/social-word based (with productive greeting stems)
/// rather than punctuation-shape-only, so imperative or ordinary prose with
/// commas/dashes/exclamations does not become a casual cue.
pub(crate) fn casual_address_cue(context_before: &str) -> bool {
    if context_before.is_empty() {
        return false;
    }
    let active = active_sentence(context_before);
    let recent = recent_words(active, 2);
    if recent.len() >= 2
        && recent[recent.len() - 2] == "как"
        && CASUAL_GREETING_COMPLEMENTS.contains(&recent[recent.len() - 1].as_str())
    {
        return true;
    }
    recent
        .last()
        .is_some_and(|last| is_casual_address_word(last))
}

/// True when the caret is immediately after an unclosed opening quote (a
/// quoted literal starts here, e.g. `Он написал « |`). Quotes that already
/// contain dialogue words are not treated as literal wrappers.
pub(crate) fn at_open_quote_boundary(line: &str) -> bool {
    let chars: Vec<char> = line.chars().collect();
    let mut open: Option<usize> = None;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '"' => {
                let escaped = i > 0 && chars[i - 1] == '\\';
                if !escaped {
                    open = if open.is_some() { None } else { Some(i) };
                }
            }
            '«' => open = Some(i),
            '»' => open = None,
            '“' => open = Some(i),
            '”' => open = None,
            _ => {}
        }
    }
    let Some(pos) = open else {
        return false;
    };
    !chars[pos + 1..].iter().any(|c| c.is_alphanumeric())
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GuardFacts {
    pub reasons: [Option<&'static str>; 2],
    pub command: bool,
    pub technical: bool,
    pub sentence_technical: bool,
    pub opening_quote: bool,
    pub casual: bool,
}
pub(crate) fn direction_slot(dir: Direction) -> usize {
    match dir {
        Direction::ToRu => 0,
        Direction::ToEn => 1,
    }
}
pub(crate) fn guard_facts(line: &str) -> GuardFacts {
    if line.trim().is_empty() {
        return GuardFacts::default();
    }
    let (cli, field) = lexical_facts(line);
    // The shell prompt and open credential own the physical line. Only after
    // a confirmed completed command and an independently narrative segment
    // may its old path, keyword or option stop influencing the prose.
    let prompt = line_starts_shell_prompt(line);
    let line = &line[cli.guard_start..];
    let active = active_sentence(line);
    let sentence = sentence_fragment(line);
    let keywords = [
        has_code_keyword(line, Direction::ToRu),
        has_code_keyword(line, Direction::ToEn),
    ];
    let argv = [
        has_command_identifier_before(line, Direction::ToRu),
        has_command_identifier_before(line, Direction::ToEn),
    ];
    let meta = has_cue(sentence, META_CUE_STEMS);
    let recent = recent_shell_cue(line);
    let common = if prompt {
        Some("guard_shell_prompt")
    } else if field == Field::Active || cli.cue == CliCue::PositionalArguments {
        Some("guard_context_structure")
    } else if line_has_url_or_path(line) {
        Some("guard_url_or_path_context")
    } else if cli.assignment || line_has_code_punctuation(line) {
        Some("guard_code_punctuation")
    } else if line_has_sql_statement(line) {
        Some("guard_sql_context")
    } else if cli.proven_syntax
        || added_command_shape(line)
        || declaration_shape(line)
        || expression_shape(line)
    {
        Some("guard_context_structure")
    } else {
        None
    };
    let reasons = std::array::from_fn(|i| {
        common.or_else(|| {
            if keywords[i] {
                Some("guard_code_keyword")
            } else if argv[i] {
                Some("guard_command_argument")
            } else if meta {
                Some("guard_meta_language_context")
            } else if recent {
                Some("guard_shell_domain_cue")
            } else {
                None
            }
        })
    });
    GuardFacts {
        reasons,
        command: argv.contains(&true),
        technical: has_cue(sentence, CONFIG_CUE_STEMS),
        casual: casual_address_cue(line),
        opening_quote: at_open_quote_boundary(line),
        sentence_technical: common.is_some()
            || keywords.contains(&true)
            || argv.contains(&true)
            || cli.cue != CliCue::None
            || field != Field::None
            || has_cue(active, CONFIG_CUE_STEMS)
            || has_cue(active, SHELL_CUE_STEMS)
            || has_cue(active, META_CUE_STEMS)
            || word_tokens(active)
                .any(|w| CODE_KEYWORDS.contains(&w.as_str()) || SQL_KEYWORDS.contains(&w.as_str())),
    }
}
