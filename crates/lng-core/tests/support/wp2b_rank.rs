//! Synthetic, thread-local score tables for exercising the actual ranking
//! and veto code at otherwise unrepresentable quantized cutoffs. Without
//! a fixture all lookups delegate directly to the shipped tables.
pub(super) use crate::tables::{EN_ALPHA, RU_ALPHA};
use crate::{tables as real, Lang};
use std::cell::Cell;
#[derive(Clone, Copy)]
struct Fixture {
    words: &'static [(&'static str, f64)],
    literal: &'static str,
    worst: f64,
    gain: f64,
}
thread_local! { static FIX: Cell<Option<Fixture>> = const { Cell::new(None) }; }
struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        FIX.set(None);
    }
}
fn with<T>(f: Fixture, run: impl FnOnce() -> T) -> T {
    assert!(FIX.replace(Some(f)).is_none());
    let _reset = Reset;
    run()
}
pub(super) struct Scores(Lang);
pub(super) fn lexicon(lang: Lang) -> Scores {
    Scores(lang)
}
pub(super) fn trigram(lang: Lang) -> Scores {
    Scores(lang)
}
impl Scores {
    pub(super) fn lookup(&self, word: &str) -> Option<f64> {
        match FIX.get() {
            None => real::lexicon(self.0).lookup(word),
            Some(f) => f.words.iter().find(|(w, _)| *w == word).map(|x| x.1),
        }
    }
    pub(super) fn score(&self, word: &str) -> Option<f64> {
        match FIX.get() {
            None => real::trigram(self.0).score(word),
            Some(f) => Some(if word == f.literal { -f.gain } else { 0.0 }),
        }
    }
    pub(super) fn min_step_logp(&self, word: &str) -> Option<f64> {
        match FIX.get() {
            None => real::trigram(self.0).min_step_logp(word),
            Some(f) => Some(f.worst),
        }
    }
}
use super::{refine_extended, refine_literal, search, Search, TypoOp};
fn probe(
    literal: &'static str,
    words: &'static [(&'static str, f64)],
    worst: f64,
    gain: f64,
) -> Option<TypoOp> {
    with(
        Fixture {
            literal,
            words,
            worst,
            gain,
        },
        || refine_extended(Lang::En, literal, true).map(|c| c.op),
    )
}
#[test]
fn same_spelling_dedup_and_exact_runner_gap() {
    for (words, expected) in [
        (&[("gater", -2.0), ("jater", -4.0)][..], Some("gater")),
        (&[("gater", -2.0), ("jater", -3.999)][..], None),
        (&[("gater", -2.0), ("jater", -2.0)][..], None),
    ] {
        with(
            Fixture {
                literal: "hater",
                words,
                worst: -4.5,
                gain: 4.0,
            },
            || {
                assert_eq!(
                    search(Lang::En, "hater", Search::Extended)
                        .as_ref()
                        .map(|x| x.word.as_str()),
                    expected
                );
            },
        );
    }
    // Two insertion positions produce the same adjacent double spelling.
    with(
        Fixture {
            literal: "cater",
            words: &[("catter", -3.0)],
            worst: -4.5,
            gain: 4.0,
        },
        || {
            assert_eq!(
                search(Lang::En, "cater", Search::Refine).unwrap().word,
                "catter"
            );
        },
    );
}
#[test]
fn old_unique_repair_survives_new_rival_and_no_runner_after_veto() {
    with(
        Fixture {
            literal: "garnden",
            words: &[("garndden", -3.0), ("garden", -1.0)],
            worst: -4.5,
            gain: 4.0,
        },
        || {
            assert_eq!(
                refine_literal(Lang::En, "garnden", true).unwrap().word,
                "garndden"
            );
            assert!(refine_extended(Lang::En, "garnden", true).is_none());
        },
    );
    // The top insertion fails its -4 floor. Its lower-ranked swap would
    // pass alone in this band, but may not become a fallback.
    assert_eq!(
        probe("gadrens", &[("gardens", -4.0)], -3.0, 4.0),
        Some(TypoOp::Transposition)
    );
    assert_eq!(
        probe(
            "gadrens",
            &[("gaddrens", -2.0), ("gardens", -4.0)],
            -3.0,
            4.0
        ),
        None
    );
}
#[test]
fn operation_specific_inclusive_floors() {
    for (lit, words, worst, gain, op) in [
        (
            "garnden",
            &[("garden", -3.0)][..],
            -3.5,
            2.5,
            TypoOp::Deletion,
        ),
        (
            "gadrens",
            &[("gardens", -3.0)][..],
            -1.8,
            1.5,
            TypoOp::Transposition,
        ),
        (
            "gardns",
            &[("gardens", -3.0)][..],
            -4.0,
            3.0,
            TypoOp::Insertion,
        ),
        (
            "gargens",
            &[("garhens", -3.0)][..],
            -2.5,
            3.0,
            TypoOp::Substitution,
        ),
    ] {
        assert_eq!(probe(lit, words, worst, gain), Some(op), "{lit}");
        assert_eq!(probe(lit, words, worst + 0.001, gain), None, "{lit}");
        assert_eq!(probe(lit, words, worst, gain - 0.001), None, "{lit}");
    }
}

#[test]
fn r3_context_floor_does_not_discard_raw_duplicates_for_later_modes() {
    with(
        Fixture {
            literal: "cater",
            words: &[("catter", -5.75)],
            worst: -5.0,
            gain: 5.0,
        },
        || {
            let mut pool = super::HitPool::default();
            assert!(pool.search(Lang::En, "cater", Search::Context).is_none());
            assert_eq!(
                pool.hits
                    .iter()
                    .filter(|h| h.candidate.word == "catter")
                    .count(),
                2
            );
            for mode in [Search::Refine, Search::Extended] {
                let x = pool.search(Lang::En, "cater", mode).unwrap();
                assert_eq!(
                    (x.word.as_str(), x.index, x.op),
                    ("catter", 2, TypoOp::Insertion)
                );
            }
            assert_eq!(&pool.lookups[1..], &[0, 0]);
        },
    );
}
