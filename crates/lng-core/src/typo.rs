//! Bounded Damerau-Levenshtein distance-1 candidate search.
//!
//! Search only runs after physical layout mapping produced a target string
//! that is not an exact lexicon word (or only a normalized stretched form),
//! either with strong current target-language evidence or to refine an
//! already accepted high-evidence layout conversion. Candidates are
//! generated over the target language alphabet, bounded in length and count,
//! and verified against the embedded lexicon hashes. The engine protects
//! known source words and expressive runs before entering this path.

#[cfg(not(test))]
use crate::tables;
use crate::{layout, score, Lang};
#[cfg(test)]
#[path = "../tests/support/wp2b_rank.rs"]
mod fixture_tables;
#[cfg(test)]
use fixture_tables as tables;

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
    index: usize,
    doubled: bool,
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

// Offsets into LATIN_LO and RUS_LO. Consecutive letter rows are staggered.
// The grave accent / ё key in row zero has one alphabet neighbour below.
fn key_position(lang: Lang, c: char) -> Option<(i32, i32)> {
    let keys = match lang {
        Lang::En => layout::LATIN_LO,
        Lang::Ru => layout::RUS_LO,
    };
    let i = keys.chars().position(|k| k == c)? as i32;
    Some(match i {
        0 => (0, 0),
        1..=12 => (1, i - 1),
        13..=23 => (2, i - 13),
        _ => (3, i - 24),
    })
}

fn adjacent(a: (i32, i32), b: (i32, i32)) -> bool {
    let (top, bottom) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    match bottom.0 - top.0 {
        0 => (top.1 - bottom.1).abs() == 1,
        1 => matches!(top.1 - bottom.1, 0 | 1),
        _ => false,
    }
}

/// The context path may initiate a correction and retains the common-word
/// floor and frequency ranking. Refinement is restricted to a unique hit.
#[derive(Clone, Copy, PartialEq)]
enum Search {
    Context,
    Refine,
    Extended,
}

// Context offers all three modes' spellings. The largest possible offer
// count is n deletions + (n-1)*alphabet insertions + n*(alphabet-1)
// substitutions + n-1 swaps. Even conservatively bounding alphabet size
// by UTF-8 bytes keeps this strictly below the original per-mode cap.
const fn within_cap(alpha_bytes: usize) -> bool {
    let n = MAX_LITERAL_LEN;
    n + (n - 1) * alpha_bytes + n * (alpha_bytes - 1) + n - 1 <= MAX_GENERATED
}
const _: () = assert!(within_cap(tables::EN_ALPHA.len()) && within_cap(tables::RU_ALPHA.len()));

struct Hit {
    candidate: TypoCandidate,
    refine: bool,
    extended: bool,
}

// Owned by exactly one mapping (including its direction and suffix).
// Stored with it only if it wins; never shared across decisions or splits.
#[derive(Default)]
pub(crate) struct HitPool {
    covered: Option<Search>,
    hits: Vec<Hit>,
    #[cfg(test)]
    lookups: [usize; 3],
}

impl HitPool {
    pub(crate) fn context(&mut self, lang: Lang, literal: &str) -> Option<TypoCandidate> {
        self.search(lang, literal, Search::Context)
    }

    fn fill(&mut self, lang: Lang, literal: &str, mode: Search) -> Option<()> {
        let additional = match (self.covered, mode) {
            (Some(Search::Context), _)
            | (Some(Search::Extended), Search::Extended | Search::Refine)
            | (Some(Search::Refine), Search::Refine) => return Some(()),
            (Some(Search::Refine), Search::Extended) => true,
            (None, _) => false,
            _ => unreachable!("Context precedes refinement for a single mapping"),
        };
        let chars: Vec<_> = literal.chars().take(MAX_LITERAL_LEN + 1).collect();
        let n = chars.len();
        if !(MIN_LITERAL_LEN..=MAX_LITERAL_LEN).contains(&n) {
            return None;
        }
        let alpha = alphabet(lang);
        if !chars.iter().all(|c| alpha.contains(c)) {
            return None;
        }
        let mut scratch = String::with_capacity(literal.len() + 2);
        let mut offer = |pos: usize, skip: usize, replacement: &[char], bonus: f64, op| {
            #[cfg(test)]
            {
                self.lookups[mode as usize] += 1;
            }
            scratch.clear();
            scratch.extend(&chars[..pos]);
            scratch.extend(replacement);
            scratch.extend(&chars[pos + skip..]);
            let Some(score) = tables::lexicon(lang).lookup(&scratch) else {
                return;
            };
            let doubled = op == TypoOp::Deletion && pos > 0 && chars[pos - 1] == chars[pos];
            let refine = match op {
                TypoOp::Deletion => doubled,
                TypoOp::Substitution if mode == Search::Context => {
                    matches!((key_position(lang, chars[pos]), key_position(lang, replacement[0])),
                        (Some(a), Some(b)) if adjacent(a,b))
                }
                _ => true,
            };
            let extended = refine
                || (op == TypoOp::Deletion
                    && n >= 6
                    && pos > 0
                    && pos + 1 < n
                    && chars[pos - 1] != chars[pos]
                    && chars[pos + 1] != chars[pos]);
            let hit = Hit {
                candidate: TypoCandidate {
                    word: scratch.clone(),
                    lex_score: score,
                    adjusted: score + bonus,
                    op,
                    index: pos,
                    doubled,
                },
                refine,
                extended,
            };
            if additional {
                // Only new internal deletions; restore their original index
                // among doubled deletions, before insertions and all later ops.
                let i = self.hits.partition_point(|h| {
                    h.candidate.op == TypoOp::Deletion && h.candidate.index < pos
                });
                self.hits.insert(i, hit);
            } else {
                self.hits.push(hit);
            }
        };
        if n > MIN_CANDIDATE_LEN {
            for i in 0..n {
                let doubled = i > 0 && chars[i - 1] == chars[i];
                let internal = n >= 6 && i > 0 && i + 1 < n && !doubled && chars[i + 1] != chars[i];
                if mode == Search::Context
                    || (!additional && doubled)
                    || (mode == Search::Extended && internal)
                {
                    offer(i, 1, &[], 0.15, TypoOp::Deletion);
                }
            }
        }
        if !additional {
            for pos in 1..n {
                for &c in &alpha {
                    let bonus = if chars[pos - 1] == c || chars[pos] == c {
                        REPEATED_LETTER_BONUS
                    } else {
                        INSERTION_BONUS
                    };
                    offer(pos, 0, &[c], bonus, TypoOp::Insertion);
                }
            }
            for (i, &ch) in chars.iter().enumerate() {
                let key = key_position(lang, ch)?;
                for &c in &alpha {
                    if c != ch && (mode == Search::Context || adjacent(key, key_position(lang, c)?))
                    {
                        offer(i, 1, &[c], 0.0, TypoOp::Substitution);
                    }
                }
            }
            for (i, pair) in chars.windows(2).enumerate() {
                if pair[0] != pair[1] {
                    offer(
                        i,
                        2,
                        &[pair[1], pair[0]],
                        TRANSPOSITION_BONUS,
                        TypoOp::Transposition,
                    );
                }
            }
        }
        self.covered = Some(mode);
        Some(())
    }

    fn search(&mut self, lang: Lang, literal: &str, mode: Search) -> Option<TypoCandidate> {
        #[cfg(test)]
        if r3_reference::LEGACY.get() {
            return r3_reference::legacy(lang, literal, mode);
        }
        #[cfg(test)]
        let before = self.lookups[mode as usize];
        self.fill(lang, literal, mode)?;
        #[cfg(test)]
        r3_reference::trace(mode, self.lookups[mode as usize] - before);
        let floor = if mode == Search::Context {
            MIN_CANDIDATE_SCORE
        } else {
            -6.5
        };
        let mut found: Vec<&TypoCandidate> = Vec::new();
        for h in &self.hits {
            let c = &h.candidate;
            if c.lex_score < floor
                || mode == Search::Refine && !h.refine
                || mode == Search::Extended && !h.extended
            {
                continue;
            }
            if let Some(old) = found.iter_mut().find(|v| v.word == c.word) {
                if c.adjusted > old.adjusted {
                    *old = c;
                }
            } else {
                found.push(c);
            }
        }
        #[cfg(feature = "wp4-trace")]
        for candidate in &found { crate::wp4_trace::hit(candidate); }
        if found.is_empty() || mode == Search::Refine && found.len() != 1 {
            return None;
        }
        found.sort_by(|a, b| {
            b.adjusted
                .partial_cmp(&a.adjusted)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.word.cmp(&b.word))
        });
        if found.len() >= 2
            && found[0].adjusted - found[1].adjusted
                < if mode == Search::Extended {
                    2.0
                } else {
                    MIN_SECOND_MARGIN
                }
        {
            return None;
        }
        // A protected competitor still participates in ambiguity checks: never
        // promote the runner-up merely by deleting a forbidden winner.
        (!crate::tables::roles::forbidden_word(&found[0].word)).then(|| found[0].clone())
    }
}

#[cfg(test)]
fn search(lang: Lang, literal: &str, mode: Search) -> Option<TypoCandidate> {
    HitPool::default().search(lang, literal, mode)
}
/// Refine an accepted lowercase layout conversion. Compare per-transition
/// likelihoods so insertion/deletion are not rewarded for shorter strings.
#[cfg(test)]
fn refine_literal(lang: Lang, literal: &str, strong: bool) -> Option<TypoCandidate> {
    refine_literal_mode(&mut HitPool::default(), lang, literal, strong, false)
}

#[cfg(test)]
fn refine_extended(lang: Lang, literal: &str, strong: bool) -> Option<TypoCandidate> {
    refine_literal_mode(&mut HitPool::default(), lang, literal, strong, true)
}

pub(crate) fn refine_literal_mode(
    pool: &mut HitPool,
    lang: Lang,
    literal: &str,
    strong: bool,
    extended: bool,
) -> Option<TypoCandidate> {
    let n = literal.chars().count();
    let min_len = if strong { 5 } else { 6 };
    if !(min_len..=MAX_LITERAL_LEN).contains(&n) || is_truncated_prefix(lang, literal) {
        return None;
    }
    // Both alphabets fit a single bitset. Reject low-diversity key mashes.
    let mut distinct = 0u64;
    for c in literal.chars() {
        distinct |= 1 << (c as u32 % 64);
    }
    if distinct.count_ones() < 4 {
        return None;
    }
    let model = tables::trigram(lang);
    let worst = model.min_step_logp(literal)?;
    if worst > if extended { -1.8 } else { -2.5 } {
        return None;
    }
    let candidate = pool.search(
        lang,
        literal,
        if extended {
            Search::Extended
        } else {
            Search::Refine
        },
    )?;
    if extended && candidate.op != TypoOp::Transposition && worst > -2.5 {
        return None;
    }
    if score::protected_identifier(&candidate.word)
        || score::protected_russian_abbreviation(&candidate.word)
    {
        return None;
    }
    // Keep short weak-context guesses literal. Swaps conserve the exact
    // letter inventory and are stronger evidence than changing a letter.
    if !strong && n < 7 && candidate.op != TypoOp::Transposition {
        return None;
    }
    // Vowel stretches and repeated word endings are common chat emphasis.
    // Require an internal extra consonant for a new deletion.
    let new_deletion = extended && candidate.op == TypoOp::Deletion && !candidate.doubled;
    if new_deletion {
        let extra = literal.chars().nth(candidate.index)?;
        if n < 6
            || candidate.index == 0
            || candidate.index + 1 >= n
            || worst > -3.5
            || "aeiouyаеёиоуыэюя".contains(extra)
        {
            return None;
        }
    } else if candidate.op == TypoOp::Deletion {
        let (index, (extra, _)) = literal
            .chars()
            .zip(candidate.word.chars())
            .enumerate()
            .find(|(_, (a, b))| a != b)?;
        if index < 2 || "aeiouyаеёиоуыэюя".contains(extra) {
            return None;
        }
    }
    if candidate.op == TypoOp::Insertion && worst > -4.0 {
        return None;
    }
    let steps = (n + 1) as f64;
    let repaired_steps = (candidate.word.chars().count() + 1) as f64;
    let gain = model.score(&candidate.word)? * steps / repaired_steps - model.score(literal)?;
    let min_gain = match candidate.op {
        TypoOp::Deletion if new_deletion => 2.5,
        TypoOp::Transposition | TypoOp::Deletion => 1.5,
        _ => 3.0,
    };
    (gain >= min_gain).then_some(candidate)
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
        if tables::lexicon(lang).lookup(&cand).is_some_and(|s| {
            s >= target_score - 0.12 && s <= target_score + 0.05 && s >= MIN_CANDIDATE_SCORE
        }) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::analyze_context;
    use crate::Direction::{ToEn, ToRu};
    use crate::{decide_context, decide_context_personal, decide_prefix, decide_with_info, Action};

    #[test]
    fn keyboard_adjacency_respects_stagger_and_row_edges() {
        for (lang, a, b, expected) in [
            (Lang::En, 'q', 'a', true),
            (Lang::En, 'w', 'a', true),
            (Lang::En, 'q', 's', false),
            (Lang::En, 'p', 'a', false),
            (Lang::Ru, 'у', 'к', true),
            (Lang::Ru, 'ё', 'й', true),
            (Lang::Ru, 'ъ', 'ф', false),
            (Lang::Ru, 'э', 'я', false),
            (Lang::Ru, 'и', 'и', false),
        ] {
            let a = key_position(lang, a).unwrap();
            let b = key_position(lang, b).unwrap();
            assert_eq!(adjacent(a, b), expected);
            assert_eq!(adjacent(b, a), expected);
        }
    }

    #[test]
    fn refine_only_unambiguous_bounded_words() {
        // The missing vowel could give better, bitter or butter.
        assert!(search(Lang::En, "btter", Search::Refine).is_none());
        for literal in ["btter", "qxqxqxqx", "buil_ding", "abcdefghijklmnopqrstu"] {
            assert!(refine_literal(Lang::En, literal, true).is_none());
        }
        assert!(refine_literal(Lang::Ru, "псеок", false).is_none());
        assert!(refine_literal(Lang::Ru, "псеок", true).is_some());
    }

    #[test]
    fn refine_literal_layout_with_one_edit_and_preserve_suffix() {
        for (token, dir, expected, op) in [
            ("ощгкфтд!", ToEn, "journal!", TypoOp::Transposition),
            ("ckflcjnb", ToRu, "сладости", TypoOp::Transposition),
            ("rfybrrks", ToRu, "каникулы", TypoOp::Substitution),
            ("вумдщзьуте", ToEn, "development", TypoOp::Insertion),
            ("cjctllrf", ToRu, "соседка", TypoOp::Deletion),
        ] {
            let d = decide_context(token, dir, "", 0.0);
            assert_eq!(d.action, Action::Replace, "{token}");
            assert_eq!(d.output, expected);
            assert_eq!(d.reason, op.reason());
            assert!(d.features.typo_corrected);
            let unbiased = decide_context_personal(token, dir, "", 0.0, |_| None);
            assert_eq!(unbiased.output, d.output);
            assert_eq!(unbiased.confidence, d.confidence);
            assert_eq!(decide_prefix(token, dir, "", 0.0).action, Action::Keep);
        }
    }

    #[test]
    fn preserve_exact_words_and_expressive_runs_including_real_doubles() {
        for (token, dir, expected) in [
            ("ghbywtccf", ToRu, "принцесса"),
            ("ljhjujjq", ToRu, "дорогоой"),
            ("ghfplybrr", ToRu, "праздникк"),
            ("ghbdtttn", ToRu, "привееет"),
            ("нуыыы", ToEn, "yesss"),
            ("ифдддщщты", ToEn, "ballloons"),
        ] {
            let d = decide_context(token, dir, "", 0.0);
            assert_eq!(d.output, expected);
            assert!(!d.features.typo_corrected);
        }
    }

    #[test]
    fn ambiguous_stretches_keep_commands_and_configuration_values() {
        for (token, dir, ctx) in [
            ("ыдуууууз", ToEn, "git checkout "),
            ("ыдуууууз", ToEn, "git log --author "),
            ("ыдуууууз", ToEn, "docker run "),
            ("rjkkkkkktuf", ToRu, "В конфиге ключ «"),
        ] {
            let info = analyze_context(ctx);
            for d in [
                decide_context(token, dir, ctx, 0.0),
                decide_with_info(token, dir, &info, 0.0),
                decide_context_personal(token, dir, ctx, 0.0, |_| {
                    panic!("protected candidate reached personalization: {ctx:?}")
                }),
            ] {
                assert_eq!(d.action, Action::Keep, "{token} {ctx:?}");
                assert_eq!(d.output, token);
                assert!(!d.features.typo_corrected);
            }
        }
    }

    #[test]
    fn cli_arguments_do_not_receive_typo_refinement() {
        for ctx in [
            "bash -c ",
            "command -v ",
            "ls -al ",
            "ls --color auto ",
            "mkdir -p ",
            "rsync --exclude ",
            "python3 -m ",
            "report-tool --output ",
            "prepare; command -v ",
            "PowerShell -Command ",
            "tool --output_dir ",
            "tool run --output ",
            "tool run \"--output\" ",
            "tool run -- ",
            "tool run \"--\" report ",
            "tool run \\--output ",
            "tool run --output\\=report ",
            "tool run '-o' ",
            "tool run --\"output.dir\" ",
            "tool run \"--output\"=report ",
            "tool run report --format.v2 ",
            "tool run --3d_mode ",
            "env bash -c ",
            "env worker ",
            "./tool --output_dir ",
            ".\\report ",
        ] {
            let info = analyze_context(ctx);
            for (token, action, expected) in [
                ("ыдуууууз", Action::Keep, "ыдуууууз"),
                ("ощгкфтд", Action::Replace, "jouranl"),
            ] {
                for d in [
                    decide_context(token, ToEn, ctx, 0.0),
                    decide_with_info(token, ToEn, &info, 0.0),
                    decide_context_personal(token, ToEn, ctx, 0.0, |candidate| {
                        assert_eq!(candidate, "jouranl", "{ctx:?} {token}");
                        Some(0.8)
                    }),
                ] {
                    assert_eq!(d.action, action, "{ctx:?} {token} ({})", d.output);
                    assert_eq!(d.output, expected, "{ctx:?} {token}");
                    assert!(!d.features.typo_corrected);
                }
            }
        }
    }

    fn r7_outputs(ctx: &str, token: &str) -> [String; 3] {
        let info = analyze_context(ctx);
        [
            decide_context(token, ToEn, ctx, 0.0).output,
            decide_with_info(token, ToEn, &info, 0.0).output,
            decide_context_personal(token, ToEn, ctx, 0.0, |_| None).output,
        ]
    }

    #[test]
    fn r7_delimited_credential_response_and_nonprompt_controls() {
        for ctx in [
            "Enter your 6-digit verification code: ",
            "To sign in, enter your passphrase: ",
            "First, enter your passphrase: ",
            "GPG: Enter your passphrase: ",
            "Enter the seed phrase: ",
            "Enter your recovery phrase (12 words): ",
            "Enter your recovery phrase: alpha ",
            "Enter your passphrase to sign in to Example Inc.: ",
            "Enter your password or PIN: ",
            "Enter your passphrase below, then press return: ",
            "Paste your 8-character recovery key: ",
            "Welcome, password for Alice: ",
            "Enter your 8-digit code: ",
            "First, enter Alice’s passphrase: ",
        ] {
            for token in ["руддщ", "ощгкфтд"] {
                assert_eq!(r7_outputs(ctx, token), [token; 3], "{ctx}");
            }
        }
        for ctx in [
            "They explained how to enter your 6-digit verification code: ",
            "Enter your 6-digit tracking number: ",
            "The password manager: ",
            "Enter the seed phrase: alpha. Then she said ",
        ] {
            assert_eq!(r7_outputs(ctx, "руддщ"), ["hello"; 3], "{ctx}");
        }
    }

    #[test]
    fn r7_unfinished_quoted_option_is_not_an_empty_segment() {
        for ctx in [
            "tool --output='some space ",
            "tool --other=\"some; more ",
            "tool --option=‘one two ",
        ] {
            assert_eq!(r7_outputs(ctx, "ощгкфтд"), ["jouranl"; 3], "{ctx}");
        }
        // Identifier=value punctuation independently triggers the stronger code guard.
        assert_eq!(
            r7_outputs("tool run '--new-option=two words ", "ощгкфтд"),
            ["ощгкфтд"; 3]
        );
        assert_eq!(
            r7_outputs("She wrote ‘some words ", "ощгкфтд"),
            ["journal"; 3]
        );
    }

    #[test]
    fn r7_syntax_quotes_have_one_interpretation_across_apis() {
        for (q, end) in [("'", "'"), ("\"", "\""), ("‘", "’"), ("“", "”")] {
            for (arg, expected) in [("--", "руддщ"), ("one argument -- with spaces", "hello")]
            {
                let ctx = format!("ls {q}{arg}{end} ");
                assert_eq!(r7_outputs(&ctx, "руддщ"), [expected; 3], "{ctx}");
            }
        }
        assert_eq!(
            r7_outputs("She doesn’t mind: ‘then she said’ ", "руддщ"),
            ["hello"; 3]
        );
    }

    #[test]
    fn r7_ambiguous_cli_head_requires_independent_evidence() {
        for ctx in [
            "bash the tomatoes -- then add ",
            "curl the ribbons -- then add ",
        ] {
            assert_eq!(r7_outputs(ctx, "руддщ"), ["hello"; 3], "{ctx}");
            assert_eq!(r7_outputs(ctx, "ощгкфтд"), ["journal"; 3], "{ctx}");
        }
        for ctx in [
            "bash the file -- ",
            "bash the file -- argument ",
            "bash the file '--' then add ",
        ] {
            assert_eq!(r7_outputs(ctx, "руддщ"), ["руддщ"; 3], "{ctx}");
        }
        assert_eq!(r7_outputs("bash script.sh -- ", "руддщ"), ["руддщ"; 3]);
        assert_eq!(r7_outputs("bash -- ", "руддщ"), ["руддщ"; 3]);
        assert_eq!(r7_outputs("bash -s -- ", "руддщ"), ["руддщ"; 3]);
        assert_eq!(r7_outputs("./bash -- ", "руддщ"), ["руддщ"; 3]);
    }

    #[test]
    fn confirmed_cli_terminators_protect_positional_arguments() {
        for ctx in [
            "ls -- ",
            "./report '--' previous ",
            "tool run --format brief -- preceding ",
            "prepare | env bash \"--\" previous ",
        ] {
            let info = analyze_context(ctx);
            assert!(info.code_or_shell_context, "{ctx:?}");
            for (token, dir) in [("руддщ", ToEn), ("ghbdtn", ToRu), ("ощгкфтд", ToEn)] {
                for d in [
                    decide_context(token, dir, ctx, 0.0),
                    decide_with_info(token, dir, &info, 0.0),
                    decide_context_personal(token, dir, ctx, 0.0, |_| {
                        panic!("positional argument reached personalization: {ctx:?}")
                    }),
                ] {
                    assert_eq!(d.action, Action::Keep, "{ctx:?} {token}");
                    assert_eq!(d.output, token);
                }
            }
        }
    }

    #[test]
    fn credential_prompts_keep_even_exact_layout_targets() {
        for ctx in [
            "Enter the passphrase: ",
            "Enter SSH key passphrase: ",
            "Please re-enter your new password: ",
            "[sudo] password for user: ",
            "user@host’s password: ",
            "PIN: ",
            "Enter your one-time password: ",
            "Verification code: ",
            "SSH passphrase: ",
            "Please paste the verification code: ",
            "Please paste your verification code here: ",
            "Welcome back! Enter the unlock passphrase: ",
            "Hello Alex, enter your recovery phrase: ",
            "Please enter your passphrase to verify your identity: ",
            "Enter the recovery phrase: ",
            "Enter your security answer: ",
            "Enter your passphrase here, please: ",
            "Passphrase for private key: ‘",
            "Passphrase for private key: ’",
            "Paste the verification code here again: ",
            "Verification code from your device: ",
            "Enter your access token to continue: ",
            "Enter the password: \"",
            "Enter OTP: ",
            "Enter the unlock passphrase: ",
            "Retype new password: ",
            "Paste your 2FA code: ",
            "Master encryption passphrase> ",
            "API token: ",
            "One time password (OTP): ",
            "Enter your two-factor authentication code: ",
            "Пожалуйста, вставьте код подтверждения: ",
            "Введите пароль: ",
        ] {
            let info = analyze_context(ctx);
            for (token, dir) in [
                ("ыдуууууз", ToEn),
                ("ощгкфтд", ToEn),
                ("руддщ", ToEn),
                ("ghbdtn", ToRu),
            ] {
                for d in [
                    decide_context(token, dir, ctx, 0.0),
                    decide_with_info(token, dir, &info, 0.0),
                    decide_context_personal(token, dir, ctx, 0.0, |_| {
                        panic!("credential candidate reached personalization: {ctx:?}")
                    }),
                ] {
                    assert_eq!(d.action, Action::Keep, "{ctx:?} {token}");
                    assert_eq!(d.output, token);
                }
            }
        }
    }

    #[test]
    fn manual_generic_domain_cue_guards_rare_exact_words() {
        let token = "мшф";
        for domain in [false, true] {
            for sentence in [false, true] {
                let mut info = analyze_context("The delivery was sent ");
                info.technical_domain_cue = domain;
                info.sentence_technical_cue = sentence;
                let d = decide_with_info(token, ToEn, &info, 0.0);
                if domain {
                    assert_eq!(d.action, Action::Keep);
                } else {
                    assert_eq!(d.replacement(), Some("via"));
                }
            }
        }
    }

    #[test]
    fn manual_sentence_cue_still_controls_both_russian_gates() {
        for (token, ctx, expected) in [
            ("cfg", "Привет, ", "сап"),
            ("ghbdtn", "Today we read a ", "привет"),
        ] {
            let mut info = analyze_context(ctx);
            assert!(!info.sentence_technical_cue);
            assert_eq!(
                decide_with_info(token, ToRu, &info, 0.0).replacement(),
                Some(expected)
            );
            info.sentence_technical_cue = true;
            assert_eq!(
                decide_with_info(token, ToRu, &info, 0.0).action,
                Action::Keep
            );
        }
    }

    #[test]
    fn undelimited_credential_phrases_preserve_legacy_prose() {
        for (ctx, next, dir, inverse) in [
            ("Enter the passphrase ", "shown", ToEn, ToRu),
            ("Enter the passphrase ", "via", ToEn, ToRu),
            ("Paste your passphrase ", "below", ToEn, ToRu),
        ] {
            let typed = layout::map_string(next, inverse).unwrap();
            let info = analyze_context(ctx);
            for d in [
                decide_context(&typed, dir, ctx, 0.0),
                decide_with_info(&typed, dir, &info, 0.0),
                decide_context_personal(&typed, dir, ctx, 0.0, |_| None),
            ] {
                assert_eq!(d.action, Action::Replace, "{ctx:?} {next}");
                assert_eq!(d.output, next);
                assert!(!d.features.typo_corrected);
            }
        }
    }

    #[test]
    fn undelimited_entry_cue_only_narrows_mixed_russian_rescue() {
        for (ctx, expected) in [
            ("The message starts with ", Some("привет")),
            ("Enter the passphrase ", None),
        ] {
            let token = "ghbdtn";
            let info = analyze_context(ctx);
            assert!(!info.code_or_shell_context, "{ctx:?}");
            assert_eq!(info.sentence_technical_cue, expected.is_none(), "{ctx:?}");
            for d in [
                decide_context(token, ToRu, ctx, 0.0),
                decide_with_info(token, ToRu, &info, 0.0),
                decide_context_personal(token, ToRu, ctx, 0.0, |_| None),
            ] {
                assert_eq!(d.replacement(), expected, "{ctx:?}");
            }
        }
    }

    #[test]
    fn undelimited_credential_phrases_veto_refinement() {
        for ctx in [
            "Enter the passphrase ",
            "Paste your verification code here ",
        ] {
            let token = "ощгкфтд";
            let info = analyze_context(ctx);
            for d in [
                decide_context(token, ToEn, ctx, 0.0),
                decide_with_info(token, ToEn, &info, 0.0),
                decide_context_personal(token, ToEn, ctx, 0.0, |candidate| {
                    assert_eq!(candidate, "jouranl");
                    Some(0.8)
                }),
            ] {
                assert_eq!(d.output, "jouranl", "{ctx:?}");
                assert!(!d.features.typo_corrected);
            }
        }
    }

    #[test]
    fn recognize_existing_stretches_in_prose_without_promoting_unknowns() {
        for (token, dir, ctx, action, expected) in [
            ("нуыыы", ToEn, "She said ", Action::Replace, "yesss"),
            ("ghbdtttn", ToRu, "Он ответил ", Action::Replace, "привееет"),
            ("ыдуууууз", ToEn, "She tried to ", Action::Keep, "ыдуууууз"),
            (
                "rjkkkkkktuf",
                ToRu,
                "Он увидел ",
                Action::Keep,
                "rjkkkkkktuf",
            ),
        ] {
            let info = analyze_context(ctx);
            for d in [
                decide_context(token, dir, ctx, 0.0),
                decide_with_info(token, dir, &info, 0.0),
                decide_context_personal(token, dir, ctx, 0.0, |_| None),
            ] {
                assert_eq!(d.action, action, "{ctx:?} {token}");
                assert_eq!(d.output, expected, "{ctx:?} {token}");
                assert!(!d.features.typo_corrected);
            }
        }
    }

    #[test]
    fn prose_can_mention_commands_and_credentials() {
        for (token, ctx, expected, refined) in [
            (
                "ощгкфтд",
                "The command sent the entries to her ",
                "journal",
                true,
            ),
            (
                "ощгкфтд",
                "She wrote the passphrase in her ",
                "journal",
                true,
            ),
            ("куьуьиук", "The password was easy to ", "remember", false),
            (
                "руддщ",
                "The label on the envelope said password: ",
                "hello",
                false,
            ),
            (
                "руддщ",
                "When she saw --quick in the manual, she said ",
                "hello",
                false,
            ),
            (
                "ощгкфтд",
                "At -5 degrees she wrote in her ",
                "journal",
                true,
            ),
            (
                "ощгкфтд",
                "She finished the third-person draft -- now read her ",
                "journal",
                true,
            ),
            (
                "ощгкфтд",
                "she finished the draft -- now read her ",
                "journal",
                true,
            ),
            (
                "ощгкфтд",
                "tool run \"one argument -- with spaces\" ",
                "journal",
                true,
            ),
            ("ощгкфтд", "tool run -- | she read her ", "journal", true),
            ("руддщ", "fish -- then she said ", "hello", false),
            (
                "руддщ",
                "She saw '--verbose' -- then she said ",
                "hello",
                false,
            ),
            (
                "руддщ",
                "They explained to her how to enter the passphrase: ",
                "hello",
                false,
            ),
            (
                "ощгкфтд",
                "bash -c example\nToday we read a ",
                "journal",
                true,
            ),
        ] {
            let info = analyze_context(ctx);
            for d in [
                decide_context(token, ToEn, ctx, 0.0),
                decide_with_info(token, ToEn, &info, 0.0),
                decide_context_personal(token, ToEn, ctx, 0.0, |_| None),
            ] {
                assert_eq!(d.action, Action::Replace, "{ctx:?} {token}");
                assert_eq!(d.output, expected, "{ctx:?} {token}");
                assert_eq!(d.features.typo_corrected, refined);
            }
        }
    }

    #[test]
    fn refinement_cannot_rescue_abstentions_or_bypass_guards() {
        for (token, dir, context) in [
            ("здтфуе", ToEn, ""),
            ("journal", ToRu, ""),
            ("jouranl", ToRu, "Today we read a "),
            ("ballloons", ToRu, ""),
            ("соседдка", ToEn, "По дороге встретилась "),
            ("--ckflcjnb", ToRu, ""),
            ("ckflCjnb", ToRu, ""),
            ("cjctllrf_2", ToRu, ""),
            ("ощгкфтд", ToEn, "https://docs.example/"),
            ("ощгкфтд", ToEn, "const "),
            ("rfybrrks", ToRu, "git checkout "),
        ] {
            let d = decide_context_personal(token, dir, context, 0.0, |_| Some(1.0));
            assert_eq!(d.action, Action::Keep, "{token} {context:?}");
            assert_eq!(d.output, token);
            assert!(!d.features.typo_corrected);
        }
    }
}

#[cfg(test)]
#[path = "../tests/support/wp2b_r3_reference.rs"]
mod r3_reference;
