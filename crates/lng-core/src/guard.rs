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

/// Detect command heads or standalone options on the current line. Options
/// remain meaningful after wrappers, subcommands and positional arguments.
/// This guards spelling refinement of an already accepted layout flip.
fn line_has_cli_invocation(line: &str) -> bool {
    let mut segments = line.split([';', '|', '&', '`']);
    segments.next().is_some_and(has_cli_syntax) || segments.next_back().is_some_and(has_cli_syntax)
}

fn has_cli_syntax(segment: &str) -> bool {
    let mut words = segment.split_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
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
    // Ambiguous shell builtins only identify a wrapper when followed by
    // a recognizable command or option.
    let program = if matches!(first, "command" | "time") {
        words.clone().next().unwrap_or(first)
    } else {
        first
    };
    let program = program.trim_matches(['\'', '"']);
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
        || is_cli_option(program)
        || words.any(is_cli_option)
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

fn is_quoted_cli_option(token: &str) -> bool {
    let name = token.split('=').next().unwrap_or_default();
    if !name.contains(['\'', '"']) || !name.trim_start_matches(['\'', '"']).starts_with('-') {
        return false;
    }
    // Shell quotes group an argument or any part of it. Accept a quote
    // extending into an attached value, where the option name is complete.
    let mut quote = None;
    let mut unquoted = String::with_capacity(name.len());
    for c in name.chars() {
        match quote {
            Some(open) if open == c => quote = None,
            None if matches!(c, '\'' | '"') => quote = Some(c),
            _ => unquoted.push(c),
        }
    }
    (quote.is_none() || name.len() < token.len()) && is_cli_option(&unquoted)
}

/// A delimiter marks where a credential response begins. Without that
/// boundary even an explicit entry phrase can still be an instruction in
/// progress, so it can only veto spelling refinements.
fn line_has_credential_prompt(line: &str, require_delimiter: bool) -> bool {
    let line = line
        .trim()
        .trim_end_matches(['\'', '"', '«', '“'])
        .trim_end();
    let label = line.strip_suffix([':', '：', '>']);
    if require_delimiter && label.is_none() {
        return false;
    }
    let lower = label.unwrap_or(line).to_lowercase();
    const PROMPT_PREFIXES: &[&str] = &[
        "please",
        "please,",
        "пожалуйста",
        "пожалуйста,",
        "[sudo]",
        "[ssh]",
        "[gpg]",
    ];
    let mut words = lower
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
    } else if label.is_none() {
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
    let credential = words.by_ref().find(|word| {
        !(MODIFIERS.contains(word)
            || (label.is_some() && (word.ends_with("'s") || word.ends_with("’s"))))
    });
    let credential = match credential {
        Some(
            "password" | "passphrase" | "passcode" | "passkey" | "pin" | "otp" | "totp" | "пароль"
            | "пин" | "пин-код" | "pin-код",
        ) => true,
        Some(
            "verification" | "security" | "recovery" | "backup" | "authenticator" | "2fa" | "mfa",
        ) => words.next() == Some("code"),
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
    };
    if !credential {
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
    match words.find(|word| !SUFFIX_MODIFIERS.contains(word)) {
        None => true,
        Some("for" | "from" | "для" | "из") => words.next().is_some(),
        Some("to") => {
            matches!(words.next(), Some("continue" | "proceed")) && words.next().is_none()
        }
        _ => false,
    }
}

/// Extra evidence for the spelling-refinement veto. It does not establish
/// a structural guard or disqualify a previously accepted literal decision.
pub(crate) fn refinement_syntax_cue(context_before: &str) -> bool {
    let line = current_line(context_before);
    !line.trim().is_empty()
        && (line_has_credential_prompt(line, false)
            || line.split_whitespace().any(is_quoted_cli_option))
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
        || line_has_cli_invocation(line)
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
    if line_has_credential_prompt(line, true) {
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
