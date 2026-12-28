//! Frozen R2 enumeration and ranking for the ordinary differential.
use super::*;
fn legacy_search(
    lang: Lang,
    literal_lower: &str,
    mode: Search,
    raw_hits: &mut Vec<TypoCandidate>,
) -> Option<TypoCandidate> {
    let chars: Vec<_> = literal_lower.chars().take(MAX_LITERAL_LEN + 1).collect();
    let n = chars.len();
    if !(MIN_LITERAL_LEN..=MAX_LITERAL_LEN).contains(&n) {
        return None;
    }
    let alpha = alphabet(lang);
    if !chars.iter().all(|c| alpha.contains(c)) {
        return None;
    }
    let refine = mode != Search::Context;
    let extended = mode == Search::Extended;
    let min_score = if refine { -6.5 } else { MIN_CANDIDATE_SCORE };
    let mut found: Vec<TypoCandidate> = Vec::new();
    let mut generated = 0;
    // Reuse one spelling buffer across all misses, including the full
    // internal-insertion alphabet. Deduplicate alternate edits of a run.
    let mut scratch = String::with_capacity(literal_lower.len() + 2);
    let mut offer = |pos: usize, skip: usize, replacement: &[char], bonus: f64, op| {
        if generated >= MAX_GENERATED {
            return;
        }
        generated += 1;
        scratch.clear();
        scratch.extend(&chars[..pos]);
        scratch.extend(replacement);
        scratch.extend(&chars[pos + skip..]);
        let Some(score) = tables::lexicon(lang).lookup(&scratch) else {
            return;
        };
        raw_hits.push(TypoCandidate {
            word: scratch.clone(),
            lex_score: score,
            adjusted: score + bonus,
            op,
            index: pos,
            doubled: op == TypoOp::Deletion && pos > 0 && chars[pos - 1] == chars[pos],
        });
        if score < min_score {
            return;
        }
        if let Some(existing) = found.iter_mut().find(|c| c.word == scratch) {
            if score + bonus > existing.adjusted {
                existing.adjusted = score + bonus;
                existing.op = op;
                existing.index = pos;
                existing.doubled =
                    op == TypoOp::Deletion && pos > 0 && chars[pos - 1] == chars[pos];
            }
            return;
        }
        found.push(TypoCandidate {
            word: scratch.clone(),
            lex_score: score,
            adjusted: score + bonus,
            op,
            index: pos,
            doubled: op == TypoOp::Deletion && pos > 0 && chars[pos - 1] == chars[pos],
        });
    };

    if n > MIN_CANDIDATE_LEN {
        for i in 0..n {
            if !refine
                || (i > 0 && chars[i - 1] == chars[i])
                || (extended
                    && n >= 6
                    && i > 0
                    && i + 1 < n
                    && chars[i - 1] != chars[i]
                    && chars[i + 1] != chars[i])
            {
                offer(i, 1, &[], 0.15, TypoOp::Deletion);
            }
        }
    }
    // Internal omissions only. Never complete an unfinished token.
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
    // Context retains general substitutions. Refinement can only
    // substitute a physically adjacent key on the same keyboard.
    for (i, &ch) in chars.iter().enumerate() {
        let key = key_position(lang, ch)?;
        for &c in &alpha {
            if c != ch && (!refine || adjacent(key, key_position(lang, c)?)) {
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

    if found.is_empty() || (mode == Search::Refine && found.len() != 1) {
        return None;
    }
    found.sort_by(|a, b| {
        b.adjusted
            .partial_cmp(&a.adjusted)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.word.cmp(&b.word))
    });
    if found.len() >= 2
        && found[0].adjusted - found[1].adjusted < if extended { 2.0 } else { MIN_SECOND_MARGIN }
    {
        return None;
    }
    Some(found.remove(0))
}

use std::cell::Cell;
thread_local! { pub(super) static LEGACY: Cell<bool> = const { Cell::new(false) }; }
pub(super) fn legacy(lang: Lang, literal: &str, mode: Search) -> Option<TypoCandidate> {
    legacy_search(lang, literal, mode, &mut Vec::new())
}
fn signature(c: &TypoCandidate) -> (&str, u64, u64, TypoOp, usize, bool) {
    (
        &c.word,
        c.lex_score.to_bits(),
        c.adjusted.to_bits(),
        c.op,
        c.index,
        c.doubled,
    )
}

#[test]
fn raw_order_and_independent_ranking_equal_unshared_r2() {
    for (lang, examples) in [
        (
            Lang::En,
            &[
                "abcd",
                "btter",
                "cater",
                "garnden",
                "committeee",
                "conversatoin",
                "comfortableness",
                "uncharacteristically",
                "abcdefghijklmnopqrstu",
                "buil_ding",
            ][..],
        ),
        (
            Lang::Ru,
            &[
                "весной",
                "соседдка",
                "каниуклы",
                "прмвет",
                "абвг",
                "необыкновенный",
                "ёжик",
                "лошадбная",
            ][..],
        ),
    ] {
        for c in alphabet(lang) {
            assert!(key_position(lang, c).is_some());
        }
        for &literal in examples {
            for modes in [
                &[Search::Context, Search::Refine, Search::Extended][..],
                &[Search::Refine, Search::Extended],
                &[Search::Extended],
            ] {
                let mut pool = HitPool::default();
                for &mode in modes {
                    let mut raw = Vec::new();
                    let old = legacy_search(lang, literal, mode, &mut raw);
                    let new = pool.search(lang, literal, mode);
                    let projected: Vec<_> = pool
                        .hits
                        .iter()
                        .filter(|h| match mode {
                            Search::Context => true,
                            Search::Refine => h.refine,
                            Search::Extended => h.extended,
                        })
                        .map(|h| signature(&h.candidate))
                        .collect();
                    assert_eq!(
                        projected,
                        raw.iter().map(signature).collect::<Vec<_>>(),
                        "{literal}"
                    );
                    assert_eq!(
                        old.as_ref().map(signature),
                        new.as_ref().map(signature),
                        "{literal}"
                    );
                }
            }
        }
    }
}
#[test]
fn exact_ordinary_overlap_counts() {
    for (literal, context, old, ext) in [
        ("uncharacteristically", 1032, None, 611),
        ("comfortableness", 767, Some(442), 454),
    ] {
        let mut shared = HitPool::default();
        shared.search(Lang::En, literal, Search::Context);
        if let Some(n) = old {
            let mut standalone = HitPool::default();
            standalone.search(Lang::En, literal, Search::Refine);
            assert_eq!(standalone.lookups[1], n);
            shared.search(Lang::En, literal, Search::Refine);
        }
        shared.search(Lang::En, literal, Search::Extended);
        let mut solo = HitPool::default();
        solo.search(Lang::En, literal, Search::Extended);
        assert_eq!(solo.lookups[2], ext);
        assert_eq!(shared.lookups, [context, 0, 0]);
    }
}
#[test]
fn complete_ordinary_decisions_match_r2_search() {
    use crate::{
        decide_context,
        Direction::{ToEn, ToRu},
    };
    for (dir, ctx, tokens) in [
        (
            ToEn,
            "I think today will be ",
            &[
                "руддщ",
                "пфктвут",
                "сщььшеуу",
                "ощгкфтд",
                "гтсрфкфсеукшышсфддн",
                "пфктвут!",
                "руддщ??",
            ][..],
        ),
        (ToEn, "", &["руддщ", "пфктвут", "ощгкфтд!", "фывапролд"][..]),
        (
            ToRu,
            "Я думаю что сегодня будет ",
            &[
                "gjucjlf", "[jkljyj?", "ghvdtn", "crjh,k.", "rhf,", "k.,k.", "ckflcjnb",
                "rfybrrks", "cjctllrf",
            ][..],
        ),
        (ToRu, "", &["gjucjlf", "ghbdtn", "rfybrrks", "cjctllrf"][..]),
    ] {
        for &t in tokens {
            for prior in [-1.0, 0.0, 1.0] {
                LEGACY.set(true);
                let old = decide_context(t, dir, ctx, prior);
                LEGACY.set(false);
                let new = decide_context(t, dir, ctx, prior);
                assert_eq!(
                    (
                        old.action,
                        old.output,
                        old.reason,
                        old.trigger,
                        old.confidence.to_bits(),
                        &old.features
                    ),
                    (
                        new.action,
                        new.output,
                        new.reason,
                        new.trigger,
                        new.confidence.to_bits(),
                        &new.features
                    ),
                    "{t} {prior}"
                );
                assert_eq!(old.features.margin.to_bits(), new.features.margin.to_bits());
            }
        }
    }
}
thread_local! { static TRACE: Cell<Option<[(usize,usize);3]>> = const { Cell::new(None) }; }
pub(super) fn trace(mode: Search, lookups: usize) {
    if let Some(mut counts) = TRACE.get() {
        counts[mode as usize].0 += 1;
        counts[mode as usize].1 += lookups;
        TRACE.set(Some(counts));
    }
}
#[test]
fn decision_phase_counters_and_lazy_controls() {
    use crate::{
        decide_context,
        Direction::{ToEn, ToRu},
    };
    let pattern = "I think today will be ".repeat(12);
    let ctx = format!("{} ", &pattern[..159]);
    for (literal, context, expected) in [
        (
            "uncharacteristically",
            ctx.as_str(),
            [(1, 1032), (0, 0), (1, 0)],
        ),
        ("comfortableness", ctx.as_str(), [(1, 767), (1, 0), (1, 0)]),
        ("conversation", ctx.as_str(), [(0, 0); 3]),
        ("uncharacteristically", " ", [(0, 0); 3]),
    ] {
        let token = layout::map_string(literal, ToRu).unwrap();
        TRACE.set(Some([(0, 0); 3]));
        let _ = decide_context(&token, ToEn, context, 0.0);
        assert_eq!(TRACE.replace(None).unwrap(), expected, "{literal}");
    }
}

#[test]
fn r3_ordinary_membership_controls_lookup_work_without_legacy_counts() {
    use crate::{
        decide_context,
        Direction::{ToEn, ToRu},
        Lang::En,
    };
    let ctx = "Today we will write some familiar words ";
    for (spelling, exact) in [("garden", true), ("gadrens", false)] {
        assert_eq!(crate::tables::lexicon(En).lookup(spelling).is_some(), exact);
        let token = layout::map_string(spelling, ToRu).unwrap();
        for (context, allow_search) in [
            (ctx, !exact),
            ("password: ", false),
            ("git checkout -- ", false),
        ] {
            TRACE.set(Some([(0, 0); 3]));
            let d = decide_context(&token, ToEn, context, 0.0);
            let counts = TRACE.replace(None).unwrap();
            if context != ctx {
                assert_eq!(d.action, crate::decision::Action::Keep);
                assert_eq!(d.output, token);
            }
            if allow_search {
                let n = spelling.len();
                // Per-literal deletions + swaps + insertion/substitution using the real
                // alphabet. Once Context covered the set, no second enumeration.
                let bound = n + (n - 1) + (n + 1) * 26 + n * 26;
                assert_eq!(counts[0].0, 1);
                assert!((1..=bound).contains(&counts[0].1));
                assert_eq!((counts[1].1, counts[2].1), (0, 0));
            } else {
                assert_eq!(counts, [(0, 0); 3]);
            }
        }
    }
}
