//! Detection of intentional Latin transliteration of Russian words.
//!
//! A Latin token such as "privet", "kak" or "spasibo" is legitimate
//! transliterated Russian; it must not be rewritten as if it were a
//! wrong-layout Russian word. Layout-gibberish strings ("ghbdtn", "lf", "ytn")
//! do not transliterate to known Russian words and pass through untouched.

use crate::tables;

const TOKENS: &[(&str, &[&str])] = &[
    ("shch", &["щ"]),
    ("sch", &["щ"]),
    ("zh", &["ж"]),
    ("kh", &["х"]),
    ("ts", &["ц"]),
    ("ch", &["ч"]),
    ("sh", &["ш"]),
    ("ya", &["я"]),
    ("yu", &["ю"]),
    ("ye", &["е"]),
    ("yo", &["ё"]),
    ("yi", &["йи"]),
    ("a", &["а"]),
    ("b", &["б"]),
    ("v", &["в"]),
    ("w", &["в"]),
    ("g", &["г"]),
    ("d", &["д"]),
    ("e", &["е", "э"]),
    ("z", &["з"]),
    ("i", &["и"]),
    ("j", &["дж", "ж"]),
    ("k", &["к"]),
    ("q", &["к"]),
    ("l", &["л"]),
    ("m", &["м"]),
    ("n", &["н"]),
    ("o", &["о"]),
    ("p", &["п"]),
    ("r", &["р"]),
    ("s", &["с"]),
    ("c", &["к", "с", "ц"]),
    ("t", &["т"]),
    ("u", &["у"]),
    ("f", &["ф"]),
    ("h", &["х"]),
    ("x", &["кс", "х"]),
    ("y", &["й", "ы"]),
    ("'", &[""]),
];

fn options(pos: usize, s: &str) -> Vec<(&'static [&'static str], usize)> {
    let mut out = Vec::new();
    for (latin, cyr) in TOKENS {
        if s[pos..].starts_with(latin) {
            if *latin == "'" {
                // A transliteration apostrophe is a soft sign: it may only
                // end a word or precede an iotated vowel (sem'ya), not sit
                // before plain y/i where it would delete and collide with
                // an unrelated layout token (cn'y -> сны).
                let rest = &s[pos + 1..];
                let ok =
                    rest.is_empty() || ["ya", "yu", "ye", "yo"].iter().any(|p| rest.starts_with(p));
                if !ok {
                    continue;
                }
            }
            out.push((*cyr, latin.len()));
        }
    }
    out
}

/// True when `raw_latin` (lowercase letters only) transliterates to a word
/// present in the Russian lexicon.
pub fn is_russian_transliteration(raw_latin: &str) -> bool {
    if !(2..=24).contains(&raw_latin.len()) {
        return false;
    }
    if !raw_latin
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b == b'\'')
    {
        return false;
    }
    // A leading apostrophe is a physical layout key for "э", not a soft sign.
    if raw_latin.starts_with('\'') {
        return false;
    }
    let lex = tables::lexicon(crate::Lang::Ru);
    let n = raw_latin.len();
    let mut layers: Vec<Vec<String>> = vec![Vec::new(); n + 1];
    layers[0].push(String::new());
    for pos in 0..n {
        if layers[pos].is_empty() {
            continue;
        }
        let bases = layers[pos].clone();
        for (cyr, step) in options(pos, raw_latin) {
            let np = pos + step;
            if np > n {
                continue;
            }
            for base in &bases {
                for cyr_str in cyr {
                    let mut candidate = String::with_capacity(base.len() + 4);
                    candidate.push_str(base);
                    candidate.push_str(cyr_str);
                    if np == n {
                        // Only protect reasonably frequent Russian words; rare
                        // interjections such as "уф" or slang "пф" collide with
                        // ordinary wrong-layout bigrams ("yf" -> "на").
                        if lex
                            .lookup(&candidate)
                            .is_some_and(|s| s >= TRANSLIT_MIN_LOGP)
                        {
                            return true;
                        }
                    } else if layers[np].len() < 64 {
                        layers[np].push(candidate);
                    }
                }
            }
        }
    }
    false
}

/// Minimum quantized word log10 probability for a transliteration match.
const TRANSLIT_MIN_LOGP: f64 = -5.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_common_transliterations_only() {
        for word in [
            "privet", "kak", "dela", "spasibo", "horosho", "poka", "lyublyu", "net", "da",
        ] {
            assert!(is_russian_transliteration(word), "{word}");
        }
        for word in [
            "ghbdtn", "lf", "ytn", "rfr", "xnj", "cgfcb", "hello", "keyboard", "world", "cn'y",
        ] {
            assert!(!is_russian_transliteration(word), "{word}");
        }
    }
}
