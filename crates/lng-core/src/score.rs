//! Word plausibility scoring for English and Russian.

use crate::tables;
use crate::Lang;

/// Penalty applied to words outside the frequency lexicon. Calibrated so a
/// known word almost always outscores an unknown one of the same length.
pub const UNKNOWN_PENALTY: f64 = 2.0;
/// Penalty applied when a lexicon hit required collapsing stretched letters.
pub const NORMALIZED_PENALTY: f64 = 1.2;
/// Score for strings that cannot be evaluated at all (e.g. punctuation inside).
pub const UNSCORABLE: f64 = -30.0;

#[derive(Clone, Copy, Debug)]
pub struct Analysis {
    /// Combined log10 plausibility (higher is more plausible).
    pub score: f64,
    /// True when the word is in the lexicon (exact or normalized).
    pub known: bool,
    /// True when the exact lowercase form is in the lexicon.
    pub exact: bool,
    /// True when the lexicon hit required collapsing repeated letters.
    pub normalized: bool,
    /// Raw character trigram log10 probability when the string is scorable.
    pub model: Option<f64>,
    /// True when the string contains characters outside the language model.
    pub unscorable: bool,
}

pub fn collapse_runs(word: &str, min_run: usize) -> String {
    limit_runs(word, min_run, 1)
}

fn limit_runs(word: &str, min_run: usize, retained: usize) -> String {
    let chars: Vec<char> = word.chars().collect();
    let mut out = String::with_capacity(word.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let mut j = i + 1;
        while j < chars.len() && chars[j] == c {
            j += 1;
        }
        let count = if j - i < min_run { j - i } else { retained };
        for _ in 0..count {
            out.push(c);
        }
        i = j;
    }
    out
}

pub fn analyze(lang: Lang, word: &str) -> Analysis {
    let lex = tables::lexicon(lang);
    if let Some(score) = lex.lookup(word) {
        let model = tables::trigram(lang).score(word);
        return Analysis {
            score,
            known: true,
            exact: true,
            normalized: false,
            model,
            unscorable: false,
        };
    }
    // Normalized lookups preserve source-word protection for stretched words
    // such as "привееет", "норммм" or "brooo".
    let mut norm_best: Option<f64> = None;
    for min_run in [3usize, 2usize] {
        let v = collapse_runs(word, min_run);
        if v != word && v.chars().count() >= 2 {
            if let Some(score) = lex.lookup(&v) {
                let s = score - NORMALIZED_PENALTY;
                if norm_best.is_none_or(|b| s > b) {
                    norm_best = Some(s);
                }
            }
        }
    }
    if let Some(score) = norm_best {
        let model = tables::trigram(lang).score(&collapse_runs(word, 3));
        return Analysis {
            score,
            known: true,
            exact: false,
            normalized: true,
            model,
            unscorable: false,
        };
    }
    match tables::trigram(lang).score(word) {
        Some(model) => Analysis {
            score: model - UNKNOWN_PENALTY,
            known: false,
            exact: false,
            normalized: false,
            model: Some(model),
            unscorable: false,
        },
        None => Analysis {
            score: UNSCORABLE,
            known: false,
            exact: false,
            normalized: false,
            model: None,
            unscorable: true,
        },
    }
}

/// Evidence for an expressive run on an underlying double ("sleeep").
/// Keep this out of general word and context scoring. Only the engine can
/// establish whether a mapped target is eligible for this interpretation.
pub(crate) fn paired_stretch(lang: Lang, word: &str) -> Option<Analysis> {
    let paired = limit_runs(word, 3, 2);
    if paired == word {
        return None;
    }
    let score = tables::lexicon(lang)
        .lookup(&paired)
        .filter(|&s| s >= -6.0)?;
    Some(Analysis {
        score: score - NORMALIZED_PENALTY,
        known: true,
        exact: false,
        normalized: true,
        model: tables::trigram(lang).score(&paired),
        unscorable: false,
    })
}

/// Explicit project, product and code identifiers that must never be rewritten,
/// even when they are missing from the frequency lexicon.
const PROTECTED: &[&str] = &[
    "android",
    "ansible",
    "apache",
    "api",
    "apt",
    "args",
    "ascii",
    "async",
    "await",
    "awk",
    "bash",
    "bitbucket",
    "bool",
    "brew",
    "bun",
    "cargo",
    "cd",
    "chatgpt",
    "chmod",
    "choco",
    "chown",
    "chrome",
    "chromium",
    "ci",
    "clang",
    "cli",
    "cloudflare",
    "cmake",
    "code",
    "codex",
    "const",
    "cors",
    "cpu",
    "crlf",
    "csrf",
    "css",
    "csv",
    "curl",
    "d2d",
    "db",
    "deno",
    "discord",
    "dll",
    "dns",
    "docker",
    "dwm",
    "dxgi",
    "emacs",
    "enum",
    "env",
    "eof",
    "eol",
    "err",
    "exe",
    "false",
    "fd",
    "firebase",
    "firefox",
    "fps",
    "gb",
    "gcc",
    "gh",
    "gif",
    "git",
    "github",
    "gitlab",
    "gpu",
    "grep",
    "gui",
    "hdd",
    "helm",
    "hr",
    "html",
    "htop",
    "http",
    "https",
    "ide",
    "impl",
    "ini",
    "intellij",
    "ios",
    "javascript",
    "jc",
    "jetbrains",
    "journalctl",
    "jpeg",
    "jq",
    "json",
    "jwt",
    "kb",
    "kubectl",
    "kubernetes",
    "linux",
    "lng",
    "lng-core",
    "lngs",
    "localhost",
    "log",
    "macos",
    "make",
    "mkdir",
    "mongodb",
    "mp3",
    "mp4",
    "mysql",
    "neovim",
    "netlify",
    "nexora",
    "nginx",
    "ninja",
    "node",
    "nodejs",
    "npm",
    "null",
    "nvim",
    "openai",
    "pdf",
    "pip",
    "png",
    "pnpm",
    "podman",
    "postgres",
    "postgresql",
    "powershell",
    "printenv",
    "pwsh",
    "pycharm",
    "python",
    "ram",
    "readme",
    "redis",
    "rg",
    "rmdir",
    "rom",
    "rsync",
    "rustc",
    "scp",
    "scss",
    "sdk",
    "sed",
    "sql",
    "sqlite",
    "src",
    "ssd",
    "ssh",
    "ssl",
    "std",
    "struct",
    "sudo",
    "supabase",
    "svg",
    "systemctl",
    "tailwind",
    "tar",
    "tcp",
    "telegram",
    "terraform",
    "tls",
    "tmp",
    "tmux",
    "toml",
    "trait",
    "true",
    "tsf",
    "tsv",
    "txt",
    "typescript",
    "ubuntu",
    "udp",
    "uia",
    "uname",
    "unicode",
    "uri",
    "url",
    "usb",
    "utf8",
    "vercel",
    "vim",
    "void",
    "vscode",
    "wav",
    "webp",
    "webstorm",
    "wget",
    "whoami",
    "windows",
    "winget",
    "www",
    "xfce",
    "xml",
    "xss",
    "yaml",
    "yarn",
    "yq",
    "zip",
    "zsh",
];

pub fn protected_identifier(raw_lower: &str) -> bool {
    PROTECTED.binary_search(&raw_lower).is_ok()
}

/// Curated common Russian abbreviations and initialisms (lowercase) that must
/// never be rewritten when their physical Latin mapping happens to look like a
/// known or plausible English word (e.g. "ндфл" -> "ylak", "мгу" -> "vue").
const RU_ABBREVIATIONS: &[&str] = &[
    "ао",
    "ввс",
    "вкс",
    "вмф",
    "втб",
    "вто",
    "вуз",
    "вшэ",
    "гаи",
    "гиа",
    "гибдд",
    "гк",
    "дтп",
    "егэ",
    "жкх",
    "зао",
    "инн",
    "ип",
    "кнр",
    "кпп",
    "кфу",
    "мвд",
    "мвф",
    "мгту",
    "мгу",
    "мифи",
    "мрот",
    "мфти",
    "мфц",
    "мчс",
    "нато",
    "ндс",
    "ндфл",
    "оао",
    "оаэ",
    "огрн",
    "огэ",
    "оквэд",
    "окпо",
    "омс",
    "оон",
    "ооо",
    "пао",
    "пво",
    "пдд",
    "пф",
    "ржд",
    "рсфср",
    "рф",
    "сбер",
    "снг",
    "снилс",
    "спбгу",
    "сср",
    "ссср",
    "сша",
    "ук",
    "фгуп",
    "фз",
    "фнс",
    "фрг",
    "фсб",
    "фсин",
    "фсо",
    "фссп",
    "цб",
    "цбр",
    "чп",
    "чс",
    "юнеско",
];

pub fn protected_russian_abbreviation(raw_lower: &str) -> bool {
    RU_ABBREVIATIONS.binary_search(&raw_lower).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_list_contains_brands() {
        assert!(protected_identifier("nexora"));
        assert!(protected_identifier("github"));
        assert!(!protected_identifier("ghbdtn"));
    }

    #[test]
    fn protected_list_contains_tech_identifiers() {
        for word in [
            "jq",
            "yq",
            "ci",
            "cd",
            "csv",
            "tsv",
            "eof",
            "eol",
            "crlf",
            "rg",
            "fd",
            "gh",
            "kubectl",
            "helm",
            "terraform",
            "ansible",
            "tmux",
            "htop",
            "curl",
            "wget",
            "grep",
            "sed",
            "awk",
            "sudo",
            "apt",
            "brew",
            "winget",
            "choco",
            "pip",
            "npm",
            "pnpm",
            "yarn",
            "bun",
            "deno",
            "node",
            "nodejs",
            "rustc",
            "cargo",
            "gcc",
            "clang",
            "cmake",
            "ninja",
            "make",
            "bash",
            "zsh",
            "pwsh",
            "powershell",
            "vim",
            "nvim",
            "emacs",
            "code",
            "git",
            "docker",
            "podman",
            "nginx",
            "apache",
            "systemctl",
            "journalctl",
            "uname",
            "whoami",
            "printenv",
            "chmod",
            "chown",
            "mkdir",
            "rmdir",
            "rsync",
            "scp",
            "jetbrains",
            "intellij",
            "pycharm",
            "webstorm",
            "bitbucket",
            "firebase",
            "mysql",
            "redis",
            "xml",
            "scss",
            "sql",
        ] {
            assert!(protected_identifier(word), "{word}");
        }
        // Short-word correction tokens must stay unprotected.
        for word in [
            "vs", "ns", "yt", "lf", "ytn", "z", "d", "r", "c", "e", "b", "f", "j", "ok", "hi",
        ] {
            assert!(!protected_identifier(word), "{word}");
        }
        // List must remain sorted and duplicate-free for binary search.
        assert!(PROTECTED.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn protected_list_contains_russian_abbreviations() {
        for word in [
            "ндфл",
            "ндс",
            "рсфср",
            "ссср",
            "сср",
            "рф",
            "фз",
            "мгу",
            "мгту",
            "вуз",
            "егэ",
            "огэ",
            "гиа",
            "огрн",
            "инн",
            "кпп",
            "оквэд",
            "окпо",
            "снилс",
            "ип",
            "ооо",
            "ао",
            "пао",
            "зао",
            "фгуп",
            "мчс",
            "мвд",
            "фсб",
            "фсо",
            "ржд",
            "гк",
            "ук",
            "пф",
            "омс",
            "втб",
            "сбер",
            "цб",
            "цбр",
            "мрот",
            "жкх",
            "дтп",
            "гибдд",
            "гаи",
            "пдд",
            "чс",
            "чп",
            "пво",
            "вкс",
            "вмф",
            "ввс",
            "фсин",
            "фссп",
            "фнс",
            "вшэ",
            "мфти",
            "мифи",
            "спбгу",
            "кфу",
            "мфц",
        ] {
            assert!(protected_russian_abbreviation(word), "{word}");
        }
        for word in [
            "привет",
            "работа",
            "мир",
            "дом",
            "дело",
            "нет",
            "да",
            "как",
            "это",
            "ос",
            "ад",
        ] {
            assert!(!protected_russian_abbreviation(word), "{word}");
        }
        assert!(RU_ABBREVIATIONS.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn collapse_only_long_runs() {
        assert_eq!(collapse_runs("привееет", 3), "привет");
        assert_eq!(collapse_runs("привееет", 2), "привет");
        assert_eq!(collapse_runs("hello", 3), "hello");
        assert_eq!(collapse_runs("hello", 2), "helo");
        assert_eq!(collapse_runs("норммм", 3), "норм");
    }

    #[test]
    fn known_and_normalized_words() {
        let a = analyze(Lang::Ru, "привет");
        assert!(a.exact && a.known);
        assert!(a.score > -5.0);
        let a = analyze(Lang::Ru, "привееет");
        assert!(a.known && a.normalized && !a.exact);
        let a = analyze(Lang::En, "ghbdtn");
        assert!(!a.known);
        assert!(a.model.unwrap() < -8.0);
        let a = analyze(Lang::En, "don't");
        assert!(a.exact);
    }
}
