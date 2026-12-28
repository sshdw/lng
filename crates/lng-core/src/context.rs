//! Layout-aware surrounding-language estimation.
//!
//! Context is read from the text immediately before the current token. Each
//! neighbouring word contributes evidence for English (negative) or Russian
//! (positive), including wrong-layout words whose mapped form is a known word
//! in the other language. Raw context text is never stored.

use crate::layout;
use crate::score;
use crate::Lang;

#[derive(Clone, Copy, Debug, Default)]
pub struct ContextInfo {
    /// -1.0 = clearly English, +1.0 = clearly Russian, 0.0 = unknown.
    /// Includes reduced-weight previous-sentence fallback when the current
    /// sentence fragment has no words yet.
    pub bias: f32,
    /// Weighted amount of language evidence observed.
    pub confidence: f32,
    /// True when a sentence boundary precedes the current sentence.
    pub sentence_reset: bool,
    /// Evidence from the current sentence only (no previous-sentence fallback
    /// and no session prior).
    pub current_bias: f32,
    pub current_confidence: f32,
    pub current_words: bool,
    /// Structural code/shell/URL/meta language context detected from raw text
    /// (lets `decide_with_context`/`decide_with_info` enforce the same guards
    /// as context-aware calls without retaining raw text).
    pub code_or_shell_context: bool,
    /// Generic config/technical domain cue in the current sentence.
    pub technical_domain_cue: bool,
    /// Caret is at an unclosed opening-quote boundary in the current line.
    pub open_quote_boundary: bool,
    /// Previous token is a command/identifier argument context.
    pub command_argument: bool,
    /// Immediate social/casual address or greeting cue preceding the caret.
    pub casual_address_cue: bool,
    /// Current sentence carries a technical/code/config/identifier cue.
    pub sentence_technical_cue: bool,
}

/// Tighter threshold for treating an unknown Latin word's physical Russian
/// flip as Russian context evidence. Wrong-layout prose words like "ghbdtn"
/// (привет, -4.08) and "rfr" (как, -2.20) pass; rare accidental flips and
/// acronyms do not.
const RU_FLIP_FREQUENT_MIN_SCORE: f64 = -5.2;

/// One token extracted from context. `capitalized` lets Latin proper nouns
/// and unlexiconed loanwords be downweighted instead of dominating a
/// Cyrillic-dominant sentence.
#[derive(Clone, Debug)]
struct ContextWord {
    text: String,
    capitalized: bool,
}

fn flip_word(word: &str, dir: crate::Direction) -> Option<String> {
    let mut s = String::with_capacity(word.len());
    for c in word.chars() {
        s.push(super::layout::map_char(c, dir)?);
    }
    Some(s)
}

fn model_avg(model: Option<f64>, chars: usize) -> Option<f64> {
    model.map(|m| m / (chars as f64 + 1.0))
}

fn word_evidence(word: &str, capitalized: bool) -> Option<(f32, f32)> {
    let chars = word.chars().count();
    if chars == 0 || chars > 32 {
        return None;
    }
    let has_latin = word.chars().all(|c| c.is_ascii_alphabetic() || c == '\'');
    let has_cyr = word.chars().all(|c| c.is_alphabetic() && !c.is_ascii());
    if !has_latin && !has_cyr {
        return None;
    }
    let weight = match chars {
        1 => 0.35,
        2 => 0.55,
        3 => 0.8,
        _ => 1.0,
    };
    // Isolated Latin letters are not language evidence (e.g. "c" must not
    // score as Russian just because c→с is a known Russian preposition).
    if has_latin && chars == 1 {
        return Some((0.0, 0.05));
    }
    if has_cyr {
        let ru = score::analyze(Lang::Ru, word);
        let flipped = flip_word(word, crate::Direction::ToEn);
        let flipped_en = flipped.as_deref().map(|f| score::analyze(Lang::En, f));
        let en_flipped_known = flipped_en.as_ref().is_some_and(|a| a.known);
        if ru.known {
            if en_flipped_known {
                let alt = flipped_en.unwrap();
                if alt.score - ru.score > 1.5 {
                    return Some((-0.8, weight));
                }
            }
            return Some((1.0, weight));
        }
        if ru.unscorable {
            return None;
        }
        let ru_avg = model_avg(ru.model, chars).unwrap_or(-5.0);
        if en_flipped_known {
            return Some((-0.9, weight));
        }
        let en_avg = flipped_en
            .as_ref()
            .and_then(|a| model_avg(a.model, chars))
            .unwrap_or(-5.0);
        let diff = ru_avg - en_avg;
        let e = (diff / 1.2).clamp(-1.0, 1.0) as f32;
        return Some((e * 0.85, weight));
    }
    // Latin word: known contractions/words keep their lexicon evidence.
    let en = score::analyze(Lang::En, word);
    if !en.known && word.contains('\'') {
        if let Some(stem) = word.strip_suffix("'s") {
            if !stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphabetic()) {
                if score::analyze(Lang::En, stem).known {
                    return Some((-1.0, weight));
                }
                // Unknown possessive name (Kato's, Satoyama's): skip rather
                // than flipping it into pseudo-Russian.
                return None;
            }
        }
        // Unlexiconed apostrophe word (not a known contraction): do not let
        // its Cyrillic flip become positive Russian evidence.
        return None;
    }
    let flipped = flip_word(word, crate::Direction::ToRu);
    let ru_alt = flipped.as_deref().map(|f| score::analyze(Lang::Ru, f));
    let ru_flipped_known = ru_alt.as_ref().is_some_and(|a| a.known);
    if en.known {
        if ru_flipped_known {
            let alt = ru_alt.unwrap();
            if alt.score >= en.score + 0.8 {
                return Some((0.5, weight));
            }
            if en.score >= alt.score + 1.5 {
                return Some((-0.7, weight));
            }
            // Both languages have a comparably likely word ("tv"/"ем").
            return Some((0.0, weight));
        }
        return Some((-1.0, weight));
    }
    // Unlexiconed capitalized Latin names/loanwords are neutral unless their
    // physical flip is a reasonably frequent known Russian word or clearly
    // better under the Russian trigram model (which indicates wrong-layout
    // Russian prose at sentence start, e.g. "Reybrj" -> "Кунико").
    let en_avg = model_avg(en.model, chars).unwrap_or(-5.0);
    let ru_avg = ru_alt
        .as_ref()
        .and_then(|a| model_avg(a.model, chars))
        .unwrap_or(-5.0);
    if capitalized {
        if ru_flipped_known {
            let alt = ru_alt.unwrap();
            if alt.score >= RU_FLIP_FREQUENT_MIN_SCORE {
                return Some((0.9, weight));
            }
            return Some((0.0, weight * 0.4));
        }
        if ru_avg - en_avg >= 1.0 {
            return Some((0.9, weight));
        }
        return Some((0.0, weight * 0.4));
    }
    if ru_flipped_known {
        let alt = ru_alt.unwrap();
        if alt.score >= RU_FLIP_FREQUENT_MIN_SCORE {
            return Some((0.9, weight));
        }
    }
    if en_avg <= -4.5 && ru_avg <= -4.5 {
        return None;
    }
    let diff = ru_avg - en_avg;
    let e = (diff / 1.2).clamp(-1.0, 1.0) as f32;
    Some((e * 0.7, weight))
}

const CONTEXT_KEY_CHARS: &str = ".,;[]'`{}:<>~\"";

/// Split a context fragment into lowercase words. Latin chunks containing
/// punctuation-key letters (e.g. wrong-layout "gjcnfhf.cm" -> "постараюсь")
/// are recognized as one physically mapped word when that mapping is a known
/// Russian word; otherwise punctuation is treated as ordinary separators.
/// True when a Latin chunk has a punctuation key followed by a letter, as in
/// wrong-layout "gjcnfhf.cm" -> "постараюсь" or "hf,jnf." -> "работаю".
/// Trailing punctuation alone ("Note:", "Hence,", "here,") is not an internal
/// key, so those chunks must be classified as ordinary English words.
fn has_internal_key(chunk: &str) -> bool {
    let chars: Vec<char> = chunk.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if CONTEXT_KEY_CHARS.contains(c) && chars[i + 1..].iter().any(|x| x.is_alphabetic()) {
            return true;
        }
    }
    false
}

fn is_url_or_path_chunk(chunk: &str) -> bool {
    let low = chunk.to_lowercase();
    if low.contains("://")
        || low.contains('@')
        || low.contains('/')
        || low.contains('\\')
        || low.contains('_')
        || low.starts_with("www.")
    {
        return true;
    }
    // Any internal dot with alphanumeric on both sides looks like a domain,
    // file extension or decimal number, not prose or a wrong-layout word.
    let chars: Vec<char> = low.chars().collect();
    for i in 0..chars.len() {
        if chars[i] == '.'
            && i > 0
            && i + 1 < chars.len()
            && chars[i - 1].is_alphanumeric()
            && chars[i + 1].is_alphanumeric()
        {
            return true;
        }
    }
    false
}

fn is_possessive_latin(low: &str) -> bool {
    low.strip_suffix("'s")
        .is_some_and(|stem| !stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphabetic()))
}

fn context_words(fragment: &str) -> Vec<ContextWord> {
    let mut out = Vec::new();
    // Return newest first, in exactly the order consumed by word_stats.
    // Older classified words never enter the fixed twelve-word evidence horizon.
    for chunk in fragment.split_whitespace().rev() {
        if out.len() == 12 {
            break;
        }
        if chunk.chars().all(char::is_alphabetic) {
            out.push(ContextWord {
                text: chunk.to_lowercase(),
                capitalized: chunk.chars().next().is_some_and(char::is_uppercase),
            });
            continue;
        }
        // Strong URL/email/path markers skip the whole chunk before any
        // splitting or layout analysis.
        let raw_low = chunk.to_lowercase();
        if raw_low.contains("://")
            || raw_low.contains('@')
            || raw_low.contains('/')
            || raw_low.contains('\\')
            || raw_low.contains('_')
            || raw_low.starts_with("www.")
        {
            continue;
        }
        let trimmed =
            chunk.trim_matches(|c: char| !(c.is_alphabetic() || CONTEXT_KEY_CHARS.contains(c)));
        if trimmed.is_empty() {
            continue;
        }
        // Skip pure numbers / numeric punctuation chunks.
        if !trimmed.chars().any(|c| c.is_alphabetic()) {
            continue;
        }
        let low = trimmed.to_lowercase();
        let has_key = low.chars().any(|c| CONTEXT_KEY_CHARS.contains(c));
        let has_latin = low.chars().any(|c| c.is_ascii_alphabetic());
        if has_key && has_latin {
            // Known English contractions/possessives are kept for the English
            // word classifier instead of being physically remapped.
            let en_known = score::analyze(Lang::En, &low).known;
            if !en_known && !is_possessive_latin(&low) {
                let mapped: Option<String> = low
                    .chars()
                    .map(|c| layout::map_char(c, crate::Direction::ToRu))
                    .collect();
                if let Some(m) = mapped {
                    let m = m.to_lowercase();
                    if m.chars().all(|c| c.is_alphabetic()) {
                        let a = score::analyze(Lang::Ru, &m);
                        let chars = m.chars().count();
                        let avg = model_avg(a.model, chars);
                        let url_like = is_url_or_path_chunk(trimmed);
                        if a.known
                            || (!url_like
                                && has_internal_key(&low)
                                && avg.is_some_and(|v| v >= -1.75))
                        {
                            out.push(ContextWord {
                                text: m,
                                capitalized: false,
                            });
                            continue;
                        }
                    }
                }
            }
        }
        // Domain/file chunks (internal dot followed by alphanumeric) are not
        // language evidence; trailing sentence punctuation like "word." is
        // still split normally below.
        if is_url_or_path_chunk(trimmed) {
            continue;
        }
        for w in trimmed.rsplit(|c: char| !(c.is_alphabetic() || c == '\'')) {
            if out.len() == 12 {
                break;
            }
            if w.is_empty() {
                continue;
            }
            let lower = w.to_lowercase();
            let capitalized = w.chars().next().is_some_and(|c| c.is_uppercase());
            out.push(ContextWord {
                text: lower,
                capitalized,
            });
        }
    }
    out
}

pub(crate) fn physical_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// Find the byte offset just after the last real sentence boundary. A `.`
/// between letters is a wrong-layout ю key, and a trailing `.` on a chunk that
/// physically maps to a known Russian word (e.g. "hj,jnf." -> "работаю") is
/// also treated as part of that word rather than a sentence end.
pub(crate) fn last_sentence_boundary(s: &str) -> usize {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    for idx in (0..chars.len()).rev() {
        let (i, c) = chars[idx];
        if physical_break(c) || matches!(c, '!' | '?') {
            return i + c.len_utf8();
        }
        if c != '.' {
            continue;
        }
        let prev_alpha = idx > 0 && chars[idx - 1].1.is_alphabetic();
        let next_alpha = idx + 1 < chars.len() && chars[idx + 1].1.is_alphabetic();
        if prev_alpha && next_alpha {
            continue;
        }
        // Decimal numbers (3.14) are not sentence boundaries.
        let prev_digit = idx > 0 && chars[idx - 1].1.is_ascii_digit();
        let next_digit = idx + 1 < chars.len() && chars[idx + 1].1.is_ascii_digit();
        if prev_digit && next_digit {
            continue;
        }
        // Look at the whitespace-delimited chunk containing this dot.
        let mut start = idx;
        while start > 0 && !chars[start - 1].1.is_whitespace() {
            start -= 1;
        }
        let mut end = idx + 1;
        while end < chars.len() && !chars[end].1.is_whitespace() {
            end += 1;
        }
        let chunk: String = chars[start..end]
            .iter()
            .map(|&(_, c)| c)
            .collect::<String>()
            .trim_matches(|c: char| !(c.is_alphabetic() || CONTEXT_KEY_CHARS.contains(c)))
            .to_lowercase();
        let has_latin = chunk.chars().any(|x| x.is_ascii_alphabetic());
        let has_key = chunk.chars().any(|x| CONTEXT_KEY_CHARS.contains(x));
        if has_latin && has_key {
            let letters: String = chunk.chars().filter(|x| x.is_ascii_alphabetic()).collect();
            if !letters.is_empty() && score::analyze(Lang::En, &letters).known {
                return i + 1;
            }
            let mapped: Option<String> = chunk
                .chars()
                .map(|x| layout::map_char(x, crate::Direction::ToRu))
                .collect();
            if let Some(m) = mapped {
                let m = m.to_lowercase();
                let mchars = m.chars().count();
                let a = score::analyze(Lang::Ru, &m);
                if m.chars().all(|x| x.is_alphabetic())
                    && (a.known || model_avg(a.model, mchars).is_some_and(|v| v >= -1.75))
                {
                    continue;
                }
            }
        }
        return i + 1;
    }
    0
}

/// Fixed-size decision evidence from one supplied prefix. Contains no caller text.
#[derive(Clone, Copy, Debug)]
pub struct PreparedContext {
    pub(crate) info: ContextInfo,
    pub(crate) guards: crate::guard::GuardFacts,
    pub(crate) other_cyrillic: bool,
}
/// Prepare both directions once, retaining no input text.
pub fn prepare_context(context: &str) -> PreparedContext {
    let guards = crate::guard::guard_facts(crate::guard::current_line(context));
    let normalized = context.replace(['’', '‘'], "'");
    let tail_start = last_sentence_boundary(&normalized);
    let info = ContextInfo {
        code_or_shell_context: guards.reasons.iter().any(Option::is_some),
        technical_domain_cue: guards.technical,
        open_quote_boundary: guards.opening_quote,
        command_argument: guards.command,
        casual_address_cue: guards.casual,
        sentence_technical_cue: guards.sentence_technical,
        ..summarize_language(&normalized, tail_start)
    };
    PreparedContext {
        info,
        guards,
        other_cyrillic: crate::kazakh::contains_context_marker(&normalized[tail_start..]),
    }
}
/// Legacy direction-aggregated summary. This carrier cannot encode non-Russian
/// sentence evidence or distinguish directional structural guards. Use
/// [prepare_context] for reusable full-evidence decisions.
pub fn analyze_context(context: &str) -> ContextInfo {
    prepare_context(context).info
}
/// Postcommit prior consumes only these numbers. Pre-edit callers still use
/// prepare_context, including the original directional and structural facts.
pub(crate) fn session_language(context: &str) -> (f32, f32) {
    let normalized = context.replace(['’', '‘'], "'");
    let info = summarize_language(&normalized, last_sentence_boundary(&normalized));
    (info.bias, info.confidence)
}

fn summarize_language(context: &str, tail_start: usize) -> ContextInfo {
    let tail = &context[tail_start..];
    let current = context_words(tail);
    let current_has_words = !current.is_empty();
    let (cur_num, cur_den) = word_stats(&current, 1.0);

    let mut sentence_reset = tail_start > 0;
    let mut used_prev = false;
    let mut prev_words: Vec<ContextWord> = Vec::new();
    if current.is_empty() && tail_start > 0 {
        // Token is the first word of a new sentence: look at the previous
        // sentence at reduced weight. Strip the trailing boundary/whitespace
        // characters (including CRLF) before locating that sentence's start.
        let prev = &context[..tail_start];
        let prev_text = prev.trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, '.' | '!' | '?' | '"' | '\'' | '»' | '”' | ')' | ']')
        });
        let prev_tail_start = last_sentence_boundary(prev_text);
        prev_words = context_words(&prev_text[prev_tail_start..]);
        sentence_reset = true;
        used_prev = true;
    }
    let (num, den) = if used_prev {
        word_stats(&prev_words, 0.5)
    } else {
        (cur_num, cur_den)
    };
    let cur_bias = if cur_den > 0.0001 {
        (cur_num / cur_den).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let cur_conf = cur_den.min(4.0);
    if den <= 0.0001 {
        return ContextInfo {
            bias: 0.0,
            confidence: 0.0,
            sentence_reset,
            current_bias: cur_bias,
            current_confidence: cur_conf,
            current_words: current_has_words,
            ..ContextInfo::default()
        };
    }
    ContextInfo {
        bias: (num / den).clamp(-1.0, 1.0),
        confidence: den.min(4.0),
        sentence_reset,
        current_bias: cur_bias,
        current_confidence: cur_conf,
        current_words: current_has_words,
        ..ContextInfo::default()
    }
}

fn word_stats(words: &[ContextWord], scale: f32) -> (f32, f32) {
    let mut num = 0.0f32;
    let mut den = 0.0f32;
    let mut evidence = [None; 12];
    for (i, w) in words.iter().enumerate() {
        let weight = 0.72f32.powi(i as i32) * scale;
        // Call-local exact memo; capitalization affects unknown-name evidence.
        evidence[i] = match words[..i]
            .iter()
            .position(|old| old.capitalized == w.capitalized && old.text == w.text)
        {
            Some(previous) => evidence[previous],
            None => word_evidence(&w.text, w.capitalized),
        };
        if let Some((ev, ww)) = evidence[i] {
            num += ev * weight * ww;
            den += weight * ww;
        }
    }
    (num, den)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_obvious_context_language() {
        assert!(analyze_context("Я постараюсь не мешать тебе ").bias > 0.5);
        assert!(analyze_context("I just don't know what to ").bias < -0.5);
        assert!(analyze_context("").bias.abs() < 0.001);
        // Wrong-layout Russian words still count as Russian context.
        assert!(analyze_context("ghbdtn rfr ltkf ").bias > 0.4);
    }

    #[test]
    fn sentence_boundary_limits_old_language() {
        let c = analyze_context("I love this band. Я постараюсь ");
        assert!(c.bias > 0.3, "bias={}", c.bias);
    }

    #[test]
    fn unknown_words_and_wrong_layout_context() {
        assert!(analyze_context("опровергает ").bias > 0.2);
        assert!(analyze_context("Z gjcnfhf.cm ").bias > 0.4);
        assert!(analyze_context("Вуызшеу ").bias < -0.4);
    }

    #[test]
    fn previous_sentence_fallback_uses_reduced_weight() {
        let en = analyze_context("I am at the bus stop now. ");
        assert!(en.bias < -0.4, "bias={}", en.bias);
        assert!(en.confidence > 0.0 && en.confidence < 2.0);
        let ru = analyze_context("Привет, как дела? ");
        assert!(ru.bias > 0.4, "bias={}", ru.bias);
        let crlf = analyze_context("Hello!\r\n");
        assert!(crlf.bias < -0.3, "bias={}", crlf.bias);
        let empty = analyze_context("");
        assert!(empty.bias.abs() < 0.001);
        assert_eq!(empty.confidence, 0.0);
        // Current-sentence words take precedence without previous-sentence fallback.
        let mixed = analyze_context("I love this band. Я постараюсь ");
        assert!(mixed.bias > 0.3, "bias={}", mixed.bias);
    }

    #[test]
    fn punctuation_chunks_are_not_pseudo_russian() {
        assert!(analyze_context("Note: ").bias < -0.3);
        assert!(analyze_context("Hence, ").bias < -0.3);
        assert!(analyze_context("If my brother were here, ").bias < -0.3);
        // Internal punctuation keys still map wrong-layout words as a chunk.
        assert!(analyze_context("hf,jnf. ").bias > 0.3);
        assert!(analyze_context("gjcnfhf.cm ").bias > 0.3);
    }

    #[test]
    fn h1_url_and_possessive_context() {
        let url = analyze_context("Открой https://example.com/page ");
        assert!(url.bias > 0.3, "bias={}", url.bias);
        let kato = analyze_context("Kato's ");
        assert!(kato.bias <= 0.0, "bias={}", kato.bias);
        let satoyama = analyze_context("Satoyama's ");
        assert!(satoyama.bias <= 0.0, "bias={}", satoyama.bias);
        let single = analyze_context("c ");
        assert!(single.bias <= 0.0, "bias={}", single.bias);
        let curly = analyze_context("I don’t know ");
        assert!(curly.bias < -0.5, "bias={}", curly.bias);
    }
}
