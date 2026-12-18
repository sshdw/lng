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
    let chars: Vec<char> = word.chars().collect();
    let mut out = String::with_capacity(word.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let mut j = i + 1;
        while j < chars.len() && chars[j] == c {
            j += 1;
        }
        out.push(c);
        if j - i < min_run {
            for _ in i + 1..j {
                out.push(c);
            }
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

/// Explicit project, product and code identifiers that must never be rewritten,
/// even when they are missing from the frequency lexicon.
const PROTECTED: &[&str] = &[
    "lng",
    "nexora",
    "codex",
    "github",
    "gitlab",
    "openai",
    "chatgpt",
    "telegram",
    "discord",
    "chrome",
    "chromium",
    "firefox",
    "windows",
    "linux",
    "ubuntu",
    "macos",
    "android",
    "ios",
    "vscode",
    "neovim",
    "typescript",
    "javascript",
    "python",
    "tailwind",
    "supabase",
    "kubernetes",
    "docker",
    "postgres",
    "postgresql",
    "sqlite",
    "mongodb",
    "cloudflare",
    "vercel",
    "netlify",
    "json",
    "yaml",
    "toml",
    "html",
    "css",
    "http",
    "https",
    "localhost",
    "www",
    "exe",
    "dll",
    "src",
    "tmp",
    "std",
    "impl",
    "const",
    "struct",
    "enum",
    "trait",
    "async",
    "await",
    "null",
    "true",
    "false",
    "void",
    "bool",
    "args",
    "cfg",
    "env",
    "err",
    "url",
    "uri",
    "api",
    "sdk",
    "cli",
    "gui",
    "ide",
    "ssh",
    "tls",
    "ssl",
    "jwt",
    "cors",
    "csrf",
    "xss",
    "usb",
    "cpu",
    "gpu",
    "ram",
    "rom",
    "ssd",
    "hdd",
    "dns",
    "tcp",
    "udp",
    "jpeg",
    "png",
    "gif",
    "svg",
    "webp",
    "mp3",
    "mp4",
    "wav",
    "pdf",
    "zip",
    "tar",
    "txt",
    "log",
    "ini",
    "utf8",
    "ascii",
    "unicode",
    "readme",
    "lngs",
    "lng-core",
    "d2d",
    "dxgi",
    "dwm",
    "uia",
    "tsf",
];

pub fn protected_identifier(raw_lower: &str) -> bool {
    PROTECTED.contains(&raw_lower)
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
