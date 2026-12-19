//! Physical US/English <-> Russian layout key mapping, case preservation and
//! token decomposition. Pure data; no Windows dependencies.

use crate::Direction;

pub const LATIN_LO: &str = "`qwertyuiop[]asdfghjkl;'zxcvbnm,.";
pub const LATIN_UP: &str = "~QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>";
pub const RUS_LO: &str = "ёйцукенгшщзхъфывапролджэячсмитьбю";
pub const RUS_UP: &str = "ЁЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮ";

pub fn map_char(c: char, dir: Direction) -> Option<char> {
    let (from_lo, from_up, to_lo, to_up) = match dir {
        Direction::ToRu => (LATIN_LO, LATIN_UP, RUS_LO, RUS_UP),
        Direction::ToEn => (RUS_LO, RUS_UP, LATIN_LO, LATIN_UP),
    };
    if let Some(idx) = from_lo.chars().position(|x| x == c) {
        return to_lo.chars().nth(idx);
    }
    if let Some(idx) = from_up.chars().position(|x| x == c) {
        return to_up.chars().nth(idx);
    }
    None
}

/// Map a lowercase/uppercase string without any case analysis (used by tools/tests).
pub fn map_string(s: &str, dir: Direction) -> Option<String> {
    s.chars().map(|c| map_char(c, dir)).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseMode {
    Lower,
    Title,
    Upper,
    /// ToEn-only pattern: one or more uppercase letters followed by lowercase
    /// letters, e.g. "СВы" -> "CDs". Used for plural acronyms.
    CapsPrefix,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    /// Lowercase source word exactly as typed (punctuation keys preserved).
    pub raw: String,
    /// Lowercase target word.
    pub alt: String,
    /// Target word with original capitalization applied, excluding suffix.
    pub cased_alt: String,
    /// Preserved trailing punctuation (empty if none).
    pub suffix: String,
    /// Number of mapped characters (letters after physical mapping).
    pub len: usize,
    pub case: CaseMode,
    /// True when the source word uses punctuation keys for target letters.
    pub punct_keys: bool,
}

/// Physically map every character of `core` without treating any trailing
/// punctuation as a suffix. Used by the engine to enumerate suffix/key-letter
/// interpretations explicitly.
pub fn map_core(core: &str, dir: Direction) -> Option<Mapping> {
    if core.is_empty() {
        return None;
    }
    let (from_lo, from_up, to_lo, to_up) = match dir {
        Direction::ToRu => (LATIN_LO, LATIN_UP, RUS_LO, RUS_UP),
        Direction::ToEn => (RUS_LO, RUS_UP, LATIN_LO, LATIN_UP),
    };
    let from_lo: Vec<char> = from_lo.chars().collect();
    let from_up: Vec<char> = from_up.chars().collect();
    let to_lo: Vec<char> = to_lo.chars().collect();
    let to_up: Vec<char> = to_up.chars().collect();

    let mut raw = String::with_capacity(core.len());
    let mut alt = String::with_capacity(core.len());
    let mut cased_alt = String::with_capacity(core.len());
    let mut upper = 0usize;
    let mut lower = 0usize;
    let mut first_upper = None;
    let mut seen_lower = false;
    let mut caps_prefix_ok = true;
    let mut len = 0usize;
    let mut punct_keys = false;
    for c in core.chars() {
        let (idx, is_upper) = if let Some(i) = from_lo.iter().position(|&x| x == c) {
            (i, false)
        } else if let Some(i) = from_up.iter().position(|&x| x == c) {
            (i, true)
        } else {
            return None;
        };
        let low = to_lo[idx];
        // Target must be a letter or (for English contractions) an apostrophe.
        let ok_target = low.is_alphabetic() || (dir == Direction::ToEn && low == '\'');
        if !ok_target {
            return None;
        }
        if is_upper {
            if seen_lower {
                caps_prefix_ok = false;
            }
            upper += 1;
            first_upper.get_or_insert(len);
        } else {
            seen_lower = true;
            lower += 1;
        }
        let src = from_lo[idx];
        if !src.is_alphabetic() {
            punct_keys = true;
        }
        raw.push(src);
        alt.push(low);
        cased_alt.push(if is_upper { to_up[idx] } else { low });
        len += 1;
    }
    if len == 0 || len > 32 {
        return None;
    }
    let case = if upper == 0 {
        CaseMode::Lower
    } else if lower == 0 {
        CaseMode::Upper
    } else if upper == 1 && first_upper == Some(0) {
        CaseMode::Title
    } else if dir == Direction::ToEn
        && !punct_keys
        && first_upper == Some(0)
        && caps_prefix_ok
        && upper >= 2
        && lower >= 1
    {
        CaseMode::CapsPrefix
    } else {
        // Mixed case is preserved only as a rejection: identifiers like
        // "ghbDtn" or "McDonald" must never be rewritten.
        return None;
    };
    // A single upper-case letter is "Upper" but carries the same output as Title.
    Some(Mapping {
        raw,
        alt,
        cased_alt,
        suffix: String::new(),
        len,
        case,
        punct_keys,
    })
}

/// Build one interpretation of a token.
///
/// `keep_trailing` selects whether a final `.` or `,` is treated as a physical
/// letter key (ю/б in Russian) instead of punctuation.
pub fn map_token(token: &str, dir: Direction, keep_trailing: bool) -> Option<Mapping> {
    if keep_trailing {
        return map_core(token, dir);
    }
    let mut core = token;
    let mut suffix = String::new();
    if let Some(last) = token.chars().last() {
        if matches!(last, '.' | ',' | '!' | '?') {
            let cut = token.len() - last.len_utf8();
            core = &token[..cut];
            suffix.push(last);
        }
    }
    if core.is_empty() {
        return None;
    }
    // Reject extra trailing punctuation such as "word.." or "word!!".
    if core
        .chars()
        .last()
        .is_some_and(|c| matches!(c, '.' | ',' | '!' | '?'))
    {
        return None;
    }
    let mut m = map_core(core, dir)?;
    m.suffix = suffix;
    Some(m)
}

pub fn apply_case(s: &str, case: CaseMode) -> String {
    match case {
        CaseMode::Lower | CaseMode::CapsPrefix => s.to_string(),
        CaseMode::Upper => s.to_uppercase(),
        CaseMode::Title => {
            let mut out = String::with_capacity(s.len());
            for (i, c) in s.chars().enumerate() {
                if i == 0 {
                    out.extend(c.to_uppercase());
                } else {
                    out.push(c);
                }
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_words_both_ways() {
        let m = map_token("Ghbdtn", Direction::ToRu, false).unwrap();
        assert_eq!(
            (m.raw.as_str(), m.alt.as_str(), m.cased_alt.as_str()),
            ("ghbdtn", "привет", "Привет")
        );
        assert_eq!(m.len, 6);
        let m = map_token("руддщ", Direction::ToEn, false).unwrap();
        assert_eq!(m.alt, "hello");
        let m = map_token("cgfcb,j", Direction::ToRu, false).unwrap();
        assert_eq!(m.alt, "спасибо");
        assert!(m.punct_keys);
        let m = map_token("GHBDTN", Direction::ToRu, false).unwrap();
        assert_eq!(m.cased_alt, "ПРИВЕТ");
        assert_eq!(m.case, CaseMode::Upper);
        assert!(map_token("ghbDtn", Direction::ToRu, false).is_none());
        assert!(map_token("ghbdtn42", Direction::ToRu, false).is_none());
        let m = map_token("ghbdtn,", Direction::ToRu, false).unwrap();
        assert_eq!(
            (m.raw.as_str(), m.alt.as_str(), m.suffix.as_str()),
            ("ghbdtn", "привет", ",")
        );
        let m = map_token("k.,k.", Direction::ToRu, true).unwrap();
        assert_eq!(m.alt, "люблю");
        let m = map_token("ghbdtn.", Direction::ToRu, true).unwrap();
        assert_eq!(m.alt, "приветю");
        let m = map_token("nt[", Direction::ToRu, false).unwrap();
        assert_eq!(m.alt, "тех");
        assert!(m.punct_keys);
        let m = map_token("t`", Direction::ToRu, false).unwrap();
        assert_eq!(m.alt, "её");
        assert_eq!(apply_case("привет", CaseMode::Title), "Привет");
        assert_eq!(apply_case("привет", CaseMode::Upper), "ПРИВЕТ");
        let m = map_token("СВы", Direction::ToEn, false).unwrap();
        assert_eq!(m.alt, "cds");
        assert_eq!(m.cased_alt, "CDs");
        assert_eq!(m.case, CaseMode::CapsPrefix);
        assert!(map_token("СВы", Direction::ToRu, false).is_none());
        assert!(map_token("СвЫ", Direction::ToEn, false).is_none());
        assert!(map_core(&"a".repeat(32), Direction::ToRu).is_some());
        assert!(map_core(&"a".repeat(33), Direction::ToRu).is_none());
    }

    #[test]
    fn handles_contractions_and_rejects_extra_punctuation() {
        let m = map_token("don't", Direction::ToRu, false).unwrap();
        assert_eq!(m.raw, "don't");
        assert_eq!(m.alt, "вщтэе");
        // map_token is pure physical mapping and accepts dotted tokens such as
        // domains; the engine is responsible for rejecting them as unreadable.
        let m = map_token("ghbdtn.com", Direction::ToRu, false).unwrap();
        assert_eq!(m.alt, "приветюсщь");
        assert!(m.punct_keys);
    }
}
