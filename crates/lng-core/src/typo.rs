//! Bounded Damerau-Levenshtein distance-1 candidate search.
//!
//! Search only runs after physical layout mapping produced a target string
//! that is not an exact lexicon word (or only a normalized stretched form),
//! and only with strong current target-language evidence. Candidates are
//! generated over the target language alphabet, bounded in length and count,
//! and verified against the embedded lexicon hashes. Same-layout typos,
//! names, slang, elongations and valid source words never enter this path.

use crate::{tables, Lang};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TypoOp {
    Insertion,
    Deletion,
    Transposition,
    Substitution,
}

impl TypoOp {
    pub(crate) fn reason(self) -> &'static str {
        match self {
            TypoOp::Insertion => "typo_damerau1_omission",
            TypoOp::Deletion => "typo_damerau1_extra_letter",
            TypoOp::Transposition => "typo_damerau1_transposition",
            TypoOp::Substitution => "typo_damerau1_substitution",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TypoCandidate {
    pub(crate) word: String,
    pub(crate) lex_score: f64,
    pub(crate) adjusted: f64,
    pub(crate) op: TypoOp,
}

const MAX_LITERAL_LEN: usize = 20;
const MIN_LITERAL_LEN: usize = 4;
const MIN_CANDIDATE_LEN: usize = 4;
const MAX_GENERATED: usize = 4096;
const MIN_CANDIDATE_SCORE: f64 = -5.0;
const MIN_TRUNCATION_COMPLETION_SCORE: f64 = -4.5;
const MIN_SECOND_MARGIN: f64 = 0.25;
const REPEATED_LETTER_BONUS: f64 = 2.0;
const INSERTION_BONUS: f64 = 0.15;
const TRANSPOSITION_BONUS: f64 = 0.30;

fn alphabet(lang: Lang) -> Vec<char> {
    match lang {
        Lang::En => tables::EN_ALPHA.chars().collect(),
        Lang::Ru => tables::RU_ALPHA.chars().collect(),
    }
}

fn offer(
    found: &mut Vec<TypoCandidate>,
    candidate: String,
    bonus: f64,
    op: TypoOp,
    lang: Lang,
    min_score: f64,
) {
    if candidate.chars().count() < MIN_CANDIDATE_LEN {
        return;
    }
    if found.iter().any(|c| c.word == candidate) {
        // Keep the better-scoring generation of the same spelling.
        let lex = tables::lexicon(lang).lookup(&candidate);
        if let Some(score) = lex {
            if let Some(existing) = found.iter_mut().find(|c| c.word == candidate) {
                let adjusted = score + bonus;
                if adjusted > existing.adjusted {
                    existing.adjusted = adjusted;
                    existing.lex_score = score;
                    existing.op = op;
                }
            }
        }
        return;
    }
    if let Some(score) = tables::lexicon(lang).lookup(&candidate) {
        if score >= min_score {
            found.push(TypoCandidate {
                word: candidate,
                lex_score: score,
                adjusted: score + bonus,
                op,
            });
        }
    }
}

/// Find the best bounded DL1 known-target candidate for `literal_lower`.
/// Returns None when no candidate passes the frequency floor or when the top
/// two candidates are not clearly separated.
pub(crate) fn find_typo_candidate(lang: Lang, literal_lower: &str) -> Option<TypoCandidate> {
    let chars: Vec<char> = literal_lower.chars().collect();
    let n = chars.len();
    if !(MIN_LITERAL_LEN..=MAX_LITERAL_LEN).contains(&n) {
        return None;
    }
    let alpha = alphabet(lang);
    if !chars.iter().all(|c| alpha.contains(c)) {
        return None;
    }
    let mut found: Vec<TypoCandidate> = Vec::new();
    let mut generated = 0usize;

    // Deletion (literal contains one extra letter).
    if n - 1 >= MIN_LITERAL_LEN {
        for i in 0..n {
            if generated >= MAX_GENERATED {
                break;
            }
            let mut cand: String = chars[..i].iter().collect();
            cand.extend(chars[i + 1..].iter());
            offer(
                &mut found,
                cand,
                0.15,
                TypoOp::Deletion,
                lang,
                MIN_CANDIDATE_SCORE,
            );
            generated += 1;
        }
    }

    // Insertion (literal omitted one internal letter). Appending at the start
    // or end changes a different word/prefix and is handled by caret/prefix
    // guards instead, never as an internal typo. Inserting a copy next to the
    // same letter restores a doubled letter, a common typing omission, and is
    // weighted accordingly.
    for pos in 1..n {
        for &c in &alpha {
            if generated >= MAX_GENERATED {
                break;
            }
            let doubles = (pos > 0 && chars[pos - 1] == c) || (pos < n && chars[pos] == c);
            let bonus = if doubles {
                REPEATED_LETTER_BONUS
            } else {
                INSERTION_BONUS
            };
            let mut cand: String = chars[..pos].iter().collect();
            cand.push(c);
            cand.extend(chars[pos..].iter());
            offer(
                &mut found,
                cand,
                bonus,
                TypoOp::Insertion,
                lang,
                MIN_CANDIDATE_SCORE,
            );
            generated += 1;
        }
    }

    // Substitution.
    for i in 0..n {
        for &c in &alpha {
            if generated >= MAX_GENERATED {
                break;
            }
            if c == chars[i] {
                continue;
            }
            let mut cand: String = chars[..i].iter().collect();
            cand.push(c);
            cand.extend(chars[i + 1..].iter());
            offer(
                &mut found,
                cand,
                0.0,
                TypoOp::Substitution,
                lang,
                MIN_CANDIDATE_SCORE,
            );
            generated += 1;
        }
    }

    // Adjacent transposition.
    for i in 0..n.saturating_sub(1) {
        if generated >= MAX_GENERATED {
            break;
        }
        if chars[i] == chars[i + 1] {
            continue;
        }
        let mut cand: String = chars[..i].iter().collect();
        cand.push(chars[i + 1]);
        cand.push(chars[i]);
        cand.extend(chars[i + 2..].iter());
        offer(
            &mut found,
            cand,
            TRANSPOSITION_BONUS,
            TypoOp::Transposition,
            lang,
            MIN_CANDIDATE_SCORE,
        );
        generated += 1;
    }

    if found.is_empty() {
        return None;
    }
    found.sort_by(|a, b| {
        b.adjusted
            .partial_cmp(&a.adjusted)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.word.cmp(&b.word))
    });
    if found.len() >= 2 && found[0].adjusted - found[1].adjusted < MIN_SECOND_MARGIN {
        return None;
    }
    Some(found.remove(0))
}

/// True when `literal_lower` is a strict prefix of a known exact word formed
/// by appending one target-alphabet character. Such a token is likely a
/// caret-truncated/incomplete word, not a literal unknown target.
pub(crate) fn is_truncated_prefix(lang: Lang, literal_lower: &str) -> bool {
    let n = literal_lower.chars().count();
    if !(4..=MAX_LITERAL_LEN).contains(&n) {
        return false;
    }
    for c in alphabet(lang) {
        let mut cand = String::with_capacity(literal_lower.len() + c.len_utf8());
        cand.push_str(literal_lower);
        cand.push(c);
        if tables::lexicon(lang)
            .lookup(&cand)
            .is_some_and(|s| s >= MIN_TRUNCATION_COMPLETION_SCORE)
        {
            return true;
        }
    }
    false
}

/// True when a one-character append yields a known word that is nearly as
/// frequent as `target_score` (so the token may be a caret-truncated prefix
/// rather than a complete word; much rarer extensions do not trigger).
pub(crate) fn has_close_append_completion(lang: Lang, word: &str, target_score: f64) -> bool {
    let n = word.chars().count();
    if !(4..MAX_LITERAL_LEN).contains(&n) {
        return false;
    }
    for c in alphabet(lang) {
        if lang == Lang::En && c == 's' {
            // English -s inflection is not a caret truncation signal.
            continue;
        }
        let mut cand = String::with_capacity(word.len() + c.len_utf8());
        cand.push_str(word);
        cand.push(c);
        if tables::lexicon(lang)
            .lookup(&cand)
            .is_some_and(|s| {
                s >= target_score - 0.12 && s <= target_score + 0.05 && s >= MIN_CANDIDATE_SCORE
            })
        {
            return true;
        }
    }
    false
}
