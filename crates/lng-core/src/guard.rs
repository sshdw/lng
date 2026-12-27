//! Context, structure and domain guards shared by every public entry point.
//! Pure std; all checks are generic features (punctuation shape, keyword and
//! domain cues, prompts, URLs/paths, quote spans), never acceptance fixtures.

use std::borrow::Cow;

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

fn known_cli_program(program: &str) -> bool {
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

fn is_cli_option(token: &str) -> bool {
    let long = token.starts_with("--");
    let Some(option) = token.strip_prefix(if long { "--" } else { "-" }) else {
        return false;
    };
    let name = option.split('=').next().unwrap_or_default();
    // Short options need a letter or underscore so negative numbers and
    // standalone prose dashes don't count as options.
    name.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_' || (long && c.is_ascii_digit()))
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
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

fn shell_argument(raw: &str) -> Cow<'_, str> {
    if !raw.contains(['\'', '"', '\\']) {
        return Cow::Borrowed(raw);
    }
    let mut quote = None;
    let mut argument = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(open) if open == c => quote = None,
            None if matches!(c, '\'' | '"') => quote = Some(c),
            _ if c == '\\'
                && chars
                    .peek()
                    .is_some_and(|&next| is_shell_escape(quote, next)) =>
            {
                argument.extend(chars.next());
            }
            _ => argument.push(c),
        }
    }
    Cow::Owned(argument)
}

#[derive(Default)]
struct CommandSegment {
    has_head: bool,
    plausible_head: bool,
    known_head: bool,
    confirmed_head: bool,
    lexical_head: bool,
    first_argument: bool,
    prose_object: bool,
    wrapper: bool,
    named_option: bool,
    terminator: bool,
    check_continuation: bool,
    prose_continuation: bool,
}

impl CommandSegment {
    fn push(&mut self, raw: &str) {
        if self.terminator {
            if self.check_continuation {
                self.prose_continuation =
                    matches!(raw, "then" | "but" | "so" | "and" | "or" | "now");
                self.check_continuation = false;
            }
            return;
        }
        let arg = shell_argument(raw);
        let arg = arg.as_ref();
        if arg == "--" {
            self.terminator = true;
            self.check_continuation = self.prose_object && raw == "--" && !self.named_option;
            return;
        }
        // An ambiguous verb followed by a noun phrase ("curl the ribbons")
        // is not a command without independent option syntax.
        if self.first_argument && self.lexical_head {
            self.prose_object = matches!(
                arg,
                "the"
                    | "a"
                    | "an"
                    | "my"
                    | "your"
                    | "his"
                    | "her"
                    | "our"
                    | "their"
                    | "this"
                    | "that"
                    | "these"
                    | "those"
            ) && arg == raw;
        }
        self.first_argument = !self.has_head;
        if !self.has_head || self.wrapper {
            let known = known_cli_program(arg);
            self.known_head |= known;
            self.lexical_head = known
                && crate::tables::lexicon(crate::Lang::En)
                    .lookup(arg)
                    .is_some();
            // These executable names are also ordinary English words.
            // A spoken dash after one of them is not a hard CLI boundary.
            self.confirmed_head |= known && !matches!(arg, "cargo" | "curl" | "fish" | "pip");
        }
        self.wrapper = !self.has_head && matches!(arg, "command" | "time");
        if !self.has_head {
            const PROSE_HEADS: &[&str] = &[
                "a", "an", "and", "he", "her", "his", "i", "it", "my", "our", "she", "so", "that",
                "the", "their", "these", "they", "this", "those", "we", "well", "you", "your",
            ];
            self.plausible_head = arg.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && arg
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
                && !PROSE_HEADS
                    .iter()
                    .any(|word| arg.eq_ignore_ascii_case(word));
            self.has_head = true;
        }
        self.named_option |= is_cli_option(arg);
    }

    fn has_command_evidence(&self) -> bool {
        (self.known_head && !self.prose_continuation) || self.named_option
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CliCue {
    None,
    Syntax,
    PositionalArguments,
}

/// Quotes preserve whitespace and separators inside one argument. Only the
/// active command segment can establish a positional argument boundary.
fn cli_cue(line: &str) -> CliCue {
    // Canonicalize only shell syntax, not the input to legacy prose/quote guards.
    let canonical;
    let line = if line.contains(['‘', '’', '“', '”']) {
        canonical = line.replace(['‘', '’'], "'").replace(['“', '”'], "\"");
        canonical.as_str()
    } else {
        line
    };
    let mut first_command = None;
    let mut segment = CommandSegment::default();
    let mut word_start = None;
    let mut quote = None;
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let separator = matches!(c, ';' | '|' | '&' | '`');
        if quote.is_none() && (separator || c.is_whitespace()) {
            if let Some(start) = word_start.take() {
                segment.push(&line[start..i]);
            }
            if separator {
                first_command.get_or_insert_with(|| segment.has_command_evidence());
                segment = CommandSegment::default();
            }
        } else {
            word_start.get_or_insert(i);
            match quote {
                Some(open) if open == c => quote = None,
                None if matches!(c, '\'' | '"') => quote = Some(c),
                _ if c == '\\'
                    && chars
                        .peek()
                        .is_some_and(|&(_, next)| is_shell_escape(quote, next)) =>
                {
                    chars.next();
                }
                _ => {}
            }
        }
    }
    if let Some(start) = word_start {
        let partial = &line[start..];
        // Do not manufacture a positional boundary from an unfinished '--',
        // but an option name already parsed before its value remains evidence.
        if quote.is_none() || is_cli_option(&shell_argument(partial)) {
            segment.push(partial);
        }
    }
    let command_evidence = segment.has_command_evidence();
    if segment.terminator
        && ((segment.confirmed_head && !segment.prose_continuation)
            || (segment.plausible_head && segment.named_option))
    {
        CliCue::PositionalArguments
    } else if command_evidence
        || first_command == Some(true)
        || (segment.terminator
            && !segment.prose_continuation
            && (segment.plausible_head || !segment.has_head))
    {
        CliCue::Syntax
    } else {
        CliCue::None
    }
}

fn line_has_positional_cli_arguments(line: &str) -> bool {
    line.contains("--") && cli_cue(line) == CliCue::PositionalArguments
}

/// A delimiter marks where a credential response begins. Without that
/// boundary even an explicit entry phrase can still be an instruction in
/// progress, so it can only veto spelling refinements.
fn line_has_credential_prompt(line: &str, require_delimiter: bool) -> bool {
    let line = if line.contains(['‘', '’']) {
        Cow::Owned(line.replace(['‘', '’'], "'"))
    } else {
        Cow::Borrowed(line)
    };
    let line = line.trim();
    if let Some((label, response)) = line.rsplit_once([':', '：', '>']) {
        // Keep the active field while a response is being typed; do not
        // propagate this guard through a prose sentence or another field.
        if !response
            .split_whitespace()
            .any(|word| word.ends_with(['.', '!', '?', ';']))
            && credential_label(label, true)
        {
            return true;
        }
    }
    !require_delimiter && credential_label(line, false)
}

fn credential_label(label: &str, delimited: bool) -> bool {
    // A period immediately before the field delimiter can end a service
    // abbreviation ("Example Inc.:"); only earlier sentence ends reset scope.
    let label = label.trim();
    let label = if delimited {
        label.trim_end_matches('.').trim_end()
    } else {
        label
    };
    let label = &label[if label.contains(['.', '!', '?']) {
        context::last_sentence_boundary(label)
    } else {
        0
    }..];
    let lower = label.trim_start().to_lowercase();
    // A bare noun is a field label only at the start. Introductory clauses may
    // precede an *imperative*, not an arbitrary mention of a credential.
    let greeting_label = delimited
        && lower.split_once([',', '—']).is_some_and(|(lead, rest)| {
            let mut greeting = lead.split_whitespace();
            matches!(
                greeting.next(),
                Some("welcome" | "hello" | "hi" | "здравствуйте" | "привет")
            ) && greeting.take(3).count() <= 2
                && credential_request(rest.trim_start(), true)
        });
    greeting_label
        || credential_request(&lower, delimited)
        || lower
            .match_indices([',', ':', '：', '—'])
            .any(|(i, sep)| credential_request(lower[i + sep.len()..].trim_start(), false))
}

fn credential_request(body: &str, allow_bare_label: bool) -> bool {
    const PROMPT_PREFIXES: &[&str] = &[
        "please",
        "please,",
        "пожалуйста",
        "пожалуйста,",
        "[sudo]",
        "[ssh]",
        "[gpg]",
    ];
    let mut words = body
        .split_whitespace()
        .skip_while(|word| PROMPT_PREFIXES.contains(word))
        .peekable();
    const ENTRY_VERBS: &[&str] = &[
        "enter",
        "re-enter",
        "reenter",
        "type",
        "retype",
        "re-type",
        "paste",
        "input",
        "confirm",
        "repeat",
        "provide",
        "supply",
        "введите",
        "повторите",
        "подтвердите",
        "укажите",
        "вставьте",
    ];
    if words.peek().is_some_and(|word| ENTRY_VERBS.contains(word)) {
        words.next();
    } else if !allow_bare_label {
        return false;
    }
    const MODIFIERS: &[&str] = &[
        "a",
        "the",
        "your",
        "new",
        "current",
        "old",
        "ssh",
        "gpg",
        "sudo",
        "key",
        "unlock",
        "login",
        "master",
        "admin",
        "account",
        "encryption",
        "temporary",
        "ваш",
        "свой",
        "новый",
        "текущий",
        "старый",
    ];
    // Parse the credential noun phrase before its optional qualifiers. A
    // width is a modifier, not a field by itself ("6-digit tracking number").
    let width = |word: &str| {
        word.split_once('-').is_some_and(|(n, unit)| {
            !n.is_empty()
                && n.bytes().all(|c| c.is_ascii_digit())
                && matches!(unit, "digit" | "character" | "word" | "letter")
        })
    };
    let mut words = words.map(|w| w.trim_end_matches(',')).peekable();
    let mut has_width = false;
    while let Some(&word) = words.peek() {
        if width(word) {
            has_width = true;
        } else if !MODIFIERS.contains(&word) && !word.ends_with("'s") {
            break;
        }
        words.next();
    }
    let width_code = has_width && words.next_if_eq(&"code").is_some();
    if !width_code && !credential_head(&mut words) {
        return false;
    }
    const SUFFIX_MODIFIERS: &[&str] = &[
        "again",
        "(again)",
        "(otp)",
        "(totp)",
        "(required)",
        "here",
        "below",
        "now",
        "please",
        "ещё",
        "здесь",
        "ниже",
        "сейчас",
    ];
    match words.by_ref().find(|word| !SUFFIX_MODIFIERS.contains(word)) {
        None => true,
        Some("or") => credential_head(&mut words) && words.next().is_none(),
        Some(count)
            if count
                .strip_prefix('(')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit())) =>
        {
            matches!(words.next(), Some("words)" | "digits)" | "characters)"))
                && words.next().is_none()
        }
        Some("for" | "from" | "to" | "before" | "then" | "для" | "из" | "чтобы") => {
            (1..=12).contains(&words.take(13).count())
        }
        _ => false,
    }
}

fn credential_head<'a>(words: &mut impl Iterator<Item = &'a str>) -> bool {
    match words.next() {
        Some(
            "password" | "passphrase" | "passcode" | "passkey" | "pin" | "otp" | "totp" | "пароль"
            | "пин" | "пин-код" | "pin-код",
        ) => true,
        Some("verification" | "authenticator" | "2fa" | "mfa") => words.next() == Some("code"),
        Some("seed") => words.next() == Some("phrase"),
        Some("recovery" | "backup") => matches!(words.next(), Some("code" | "phrase" | "key")),
        Some("security") => matches!(words.next(), Some("code" | "answer")),
        Some("one-time" | "two-factor" | "multi-factor") => match words.next() {
            Some("code" | "password" | "passcode") => true,
            Some("authentication" | "verification" | "security") => words.next() == Some("code"),
            _ => false,
        },
        Some("one") => {
            words.next() == Some("time") && matches!(words.next(), Some("password" | "code"))
        }
        Some("access" | "api") => matches!(words.next(), Some("token" | "key")),
        Some("authentication" | "auth") => matches!(words.next(), Some("code" | "token")),
        Some("код") => matches!(words.next(), Some("подтверждения" | "доступа")),
        _ => false,
    }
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
        .find(|&(_, c)| matches!(c, '\n' | '\r'))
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

/// True when the active sentence or current structural context carries any
/// technical/config/code/identifier cue. Used to keep short ambiguous tokens
/// such as technical abbreviations out of casual slang correction.
pub(crate) fn sentence_technical_cue(context_before: &str) -> bool {
    if context_before.is_empty() {
        return false;
    }
    let line = current_line(context_before);
    if line_starts_shell_prompt(line)
        || line_has_url_or_path(line)
        || line_has_code_punctuation(line)
        || line_has_sql_statement(line)
        || has_code_keyword(line, Direction::ToRu)
        || has_code_keyword(line, Direction::ToEn)
        || has_command_identifier_before(line, Direction::ToRu)
        || has_command_identifier_before(line, Direction::ToEn)
        || cli_cue(line) != CliCue::None
        || line_has_credential_prompt(line, false)
    {
        return true;
    }
    let active = active_sentence(context_before).to_lowercase();
    has_cue(&active, CONFIG_CUE_STEMS)
        || has_cue(&active, SHELL_CUE_STEMS)
        || has_cue(&active, META_CUE_STEMS)
        || word_tokens(&active)
            .any(|w| CODE_KEYWORDS.contains(&w.as_str()) || SQL_KEYWORDS.contains(&w.as_str()))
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

/// True when the caret is at an unclosed opening-quote boundary. Stored in
/// ContextInfo so precomputed-context calls match raw context quote guards.
pub(crate) fn context_open_quote_boundary(context_before: &str) -> bool {
    if context_before.is_empty() {
        return false;
    }
    let line = current_line(context_before);
    at_open_quote_boundary(line)
}

fn token_starts_with_punct_key(token: &str) -> bool {
    token.chars().next().is_some_and(|c| !c.is_alphabetic())
}

pub(crate) fn context_command_argument(context_before: &str) -> bool {
    if context_before.is_empty() {
        return false;
    }
    let line = current_line(context_before);
    if line.trim().is_empty() {
        return false;
    }
    has_command_identifier_before(line, Direction::ToRu)
        || has_command_identifier_before(line, Direction::ToEn)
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
        || line_has_credential_prompt(line, true)
        || line_has_positional_cli_arguments(line)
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
    has_cue(&sentence_low, META_CUE_STEMS) || recent_shell_cue(context_before)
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
    if line_has_credential_prompt(line, true) || line_has_positional_cli_arguments(line) {
        return Some("guard_context_structure");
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
    if recent_shell_cue(context_before) {
        return Some("guard_shell_domain_cue");
    }
    let bare_len = token
        .trim_end_matches(|c: char| matches!(c, '.' | ',' | '!' | '?' | '…' | '—'))
        .chars()
        .count();
    // Short leading punctuation-key tokens immediately at an opening quote
    // boundary are literal quotes (e.g. `" 'n "`), not wrong-layout prose;
    // dialogue words inside quotes still correct like ordinary prose.
    if bare_len <= 2
        && token_starts_with_punct_key(token)
        && at_open_quote_boundary(line)
    {
        return Some("guard_quoted_literal");
    }
    None
}
