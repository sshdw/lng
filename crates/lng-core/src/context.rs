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
    pub bias: f32,
    /// Weighted amount of language evidence observed.
    pub confidence: f32,
    /// True when a sentence boundary precedes the current sentence.
    pub sentence_reset: bool,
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

fn word_evidence(word: &str) -> Option<(f32, f32)> {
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
    // Latin word
    let en = score::analyze(Lang::En, word);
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
    if ru_flipped_known {
        let alt = ru_alt.unwrap();
        if alt.score > -6.5 {
            return Some((0.9, weight));
        }
    }
    let en_avg = model_avg(en.model, chars).unwrap_or(-5.0);
    let ru_avg = ru_alt
        .as_ref()
        .and_then(|a| model_avg(a.model, chars))
        .unwrap_or(-5.0);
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

fn context_words(fragment: &str) -> Vec<String> {
    let mut out = Vec::new();
    for chunk in fragment.split_whitespace() {
        let trimmed =
            chunk.trim_matches(|c: char| !(c.is_alphabetic() || CONTEXT_KEY_CHARS.contains(c)));
        if trimmed.is_empty() {
            continue;
        }
        let low = trimmed.to_lowercase();
        let has_key = low.chars().any(|c| CONTEXT_KEY_CHARS.contains(c));
        let has_latin = low.chars().any(|c| c.is_ascii_alphabetic());
        if has_key && has_latin {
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
                    if a.known || (has_internal_key(&low) && avg.is_some_and(|v| v >= -1.75)) {
                        out.push(m);
                        continue;
                    }
                }
            }
        }
        for w in low.split(|c: char| !(c.is_alphabetic() || c == '\'')) {
            if !w.is_empty() {
                out.push(w.to_string());
            }
        }
    }
    out
}

/// Find the byte offset just after the last real sentence boundary. A `.`
/// between letters is a wrong-layout ю key, and a trailing `.` on a chunk that
/// physically maps to a known Russian word (e.g. "hj,jnf." -> "работаю") is
/// also treated as part of that word rather than a sentence end.
fn last_sentence_boundary(s: &str) -> usize {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    for idx in (0..chars.len()).rev() {
        let (i, c) = chars[idx];
        if matches!(c, '!' | '?' | '\n' | '\r') {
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

/// Inspect text already present before the caret.
pub fn analyze_context(context: &str) -> ContextInfo {
    // Use the sentence fragment after the last sentence boundary. If it has
    // no complete word yet, fall back to the preceding fragment.
    let tail_start = last_sentence_boundary(context);
    let tail = &context[tail_start..];
    let mut words: Vec<String> = context_words(tail);
    let mut sentence_reset = tail_start > 0;
    let mut used_prev = false;
    if words.is_empty() && tail_start > 0 {
        // Token is the first word of a new sentence: look at the previous
        // sentence at reduced weight. Strip the trailing boundary/whitespace
        // characters (including CRLF) before locating that sentence's start.
        let prev = &context[..tail_start];
        let prev_text = prev.trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, '.' | '!' | '?' | '"' | '\'' | '»' | '”' | ')' | ']')
        });
        let prev_tail_start = last_sentence_boundary(prev_text);
        words = context_words(&prev_text[prev_tail_start..]);
        sentence_reset = true;
        used_prev = true;
    }
    // Walk newest first.
    let mut num = 0.0f32;
    let mut den = 0.0f32;
    for (i, w) in words.iter().rev().take(12).enumerate() {
        let weight = 0.72f32.powi(i as i32) * if used_prev { 0.5 } else { 1.0 };
        if let Some((ev, ww)) = word_evidence(w) {
            num += ev * weight * ww;
            den += weight * ww;
        }
    }
    if den <= 0.0001 {
        return ContextInfo::default();
    }
    ContextInfo {
        bias: (num / den).clamp(-1.0, 1.0),
        confidence: den.min(4.0),
        sentence_reset,
    }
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
}
