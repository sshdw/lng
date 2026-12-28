//! Caller-attested token completion. This portable API cannot certify a live host.
//! A correction score, lexical membership, corpus flags, or an absent right
//! field is never completion evidence. Existing completed-token APIs are unchanged.
use crate::window::{BoundaryTxn, Event, Frame, Stamp, Window};
use crate::{
    decide_context, decide_context_personal, Action, Decision, DecisionFeatures, Direction,
    Session, Trigger,
};

/// Evidence for this exact token, target, caret and event, not a reusable edit permit.
/// A caller may assert VerifiedCompleted only after independently validating a
/// genuine commit, stable target/selection/caret and the token span, including
/// the right edge. An ongoing keystroke at end-of-document is not a commit.
/// Unknown includes stale, clipped, unavailable and ambiguous observations.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BoundaryEvidence {
    VerifiedCompleted,
    Partial,
    #[default]
    Unknown,
}

fn abstain(token: &str, dir: Direction, evidence: BoundaryEvidence) -> Decision {
    Decision {
        action: Action::Keep,
        output: token.to_owned(),
        confidence: 1.0,
        trigger: Trigger::PrefixProbe,
        reason: match evidence {
            BoundaryEvidence::Partial => "boundary_partial",
            _ => "boundary_unverified",
        },
        features: DecisionFeatures {
            support: 0.0,
            current_support: 0.0,
            previous_sentence_fallback: false,
            margin: 0.0,
            typo_corrected: false,
            length: token.chars().count(),
            source: dir.source(),
            target: dir.target(),
            personal_bias_applied: 0.0,
        },
    }
}

/// Untrusted entry point: unknown or partial input abstains before scoring.
pub fn decide_observed(
    evidence: BoundaryEvidence,
    token: &str,
    dir: Direction,
    left: &str,
    prior: f32,
) -> Decision {
    if evidence == BoundaryEvidence::VerifiedCompleted {
        decide_context(token, dir, left, prior)
    } else {
        abstain(token, dir, evidence)
    }
}

/// As [decide_observed]; never consults the callback on an unverified event.
pub fn decide_observed_personal<F: Fn(&str) -> Option<f64>>(
    evidence: BoundaryEvidence,
    token: &str,
    dir: Direction,
    left: &str,
    prior: f32,
    bias: F,
) -> Decision {
    if evidence == BoundaryEvidence::VerifiedCompleted {
        decide_context_personal(token, dir, left, prior, bias)
    } else {
        abstain(token, dir, evidence)
    }
}

impl Session {
    /// Observe only the committed output of the same independently verified event.
    pub fn observe_checked(&mut self, evidence: BoundaryEvidence, left: &str, output: &str) {
        if evidence == BoundaryEvidence::VerifiedCompleted {
            self.observe(left, output);
        }
    }
}

impl Window {
    /// Detached synthetic window only. Noncomplete events spend the stamp and
    /// invalidate all previous receipts. No transaction or callback is issued.
    /// Concrete frames for complete events must still pass every existing check.
    pub fn boundary_checked<T>(
        &mut self,
        evidence: BoundaryEvidence,
        stamp: Stamp,
        frame: Frame<'_>,
        consume: impl for<'a> FnOnce(BoundaryTxn<'a>) -> T,
    ) -> Option<T> {
        if evidence == BoundaryEvidence::VerifiedCompleted {
            self.boundary(stamp, frame, consume)
        } else {
            self.event(stamp, Event::Barrier);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;
    use std::cell::Cell;

    // Closed-world synthetic event fixture. Derive evidence solely from the
    // pre/post document, observed physical key, target/position continuity
    // and byte offsets. A prefix buffer is not a full document snapshot.
    struct EventView<'a> {
        pre: Option<&'a str>,
        post: Option<&'a str>,
        stable_target_and_caret: bool,
        full_right: bool,
        physical_space: bool,
        caret: usize,
    }
    impl EventView<'_> {
        fn classify(&self, left: &str, token: &str) -> BoundaryEvidence {
            use BoundaryEvidence::*;
            let (Some(pre), Some(post)) = (self.pre, self.post) else {
                return Unknown;
            };
            if !self.stable_target_and_caret || !self.full_right || token.is_empty() {
                return Unknown;
            }
            let Some((a, b)) = pre.split_at_checked(self.caret) else {
                return Unknown;
            };
            if a.strip_suffix(token) != Some(left) || !left.is_empty() && !left.ends_with(' ') {
                return Unknown;
            }
            if b.chars().next().is_some_and(|x| !x.is_whitespace()) {
                return Partial;
            }
            if !self.physical_space {
                return Partial;
            }
            if post.strip_prefix(a).and_then(|s| s.strip_prefix(' ')) != Some(b) {
                return Unknown;
            }
            VerifiedCompleted
        }
    }

    fn same(actual: &Decision, legacy: &Decision) {
        assert_eq!(actual.action, legacy.action);
        assert_eq!(actual.output, legacy.output);
        assert_eq!(actual.reason, legacy.reason);
        assert_eq!(actual.trigger, legacy.trigger);
        assert_eq!(actual.confidence.to_bits(), legacy.confidence.to_bits());
        assert_eq!(actual.features, legacy.features);
    }

    #[test]
    fn identical_visible_inputs_only_a_verified_commit_enters_normal_scoring() {
        use BoundaryEvidence::*;
        for (target, dir, left, continuation) in [
            ("paint", Direction::ToEn, "They chose the ", "er"),
            ("rain", Direction::ToEn, "The report described the ", "fall"),
            (
                "ship",
                Direction::ToEn,
                "Their message mentioned the ",
                "ment",
            ),
            ("desk", Direction::ToEn, "I was looking at the ", "top"),
            ("привет", Direction::ToRu, "Сегодня мы пишем ", "ик"),
        ] {
            let opposite = if dir == Direction::ToRu {
                Direction::ToEn
            } else {
                Direction::ToRu
            };
            let raw = layout::map_string(target, opposite).unwrap();
            let tail = layout::map_string(continuation, opposite).unwrap();
            let base = format!("{left}{raw}");
            let post = format!("{base} ");
            let inner = format!("{base}{tail}");
            let inner_post = format!("{post}{tail}");
            let with_right = format!("{base} рядом");
            let with_right_post = format!("{post} рядом");
            let v = EventView {
                pre: Some(&base),
                post: Some(&post),
                stable_target_and_caret: true,
                full_right: true,
                physical_space: true,
                caret: base.len(),
            };
            for complete in [
                v.classify(left, &raw),
                EventView {
                    pre: Some(&with_right),
                    post: Some(&with_right_post),
                    ..v
                }
                .classify(left, &raw),
            ] {
                assert_eq!(complete, VerifiedCompleted);
                let got = decide_observed(complete, &raw, dir, left, 0.);
                same(&got, &decide_context(&raw, dir, left, 0.));
                assert_eq!((got.action, got.output.as_str()), (Action::Replace, target));
                let observed =
                    decide_observed_personal(complete, &raw, dir, left, 0., |_| Some(0.25));
                let legacy = decide_context_personal(&raw, dir, left, 0., |_| Some(0.25));
                same(&observed, &legacy);
            }
            let cases = [
                (
                    EventView {
                        pre: Some(&inner),
                        post: Some(&inner_post),
                        ..v
                    },
                    Partial,
                ),
                (
                    EventView {
                        physical_space: false,
                        post: Some(&base),
                        ..v
                    },
                    Partial,
                ),
                (
                    EventView {
                        full_right: false,
                        ..v
                    },
                    Unknown,
                ),
                (EventView { pre: None, ..v }, Unknown),
                (EventView { post: None, ..v }, Unknown),
                (
                    EventView {
                        stable_target_and_caret: false,
                        ..v
                    },
                    Unknown,
                ),
                (
                    EventView {
                        caret: base.len() - 1,
                        ..v
                    },
                    Unknown,
                ),
                (
                    EventView {
                        post: Some(&base),
                        ..v
                    },
                    Unknown,
                ),
            ];
            for (event, expected) in cases {
                let classified = event.classify(left, &raw);
                assert_eq!(classified, expected);
                for prior in [-1., 0., 1., f32::NAN] {
                    let d = decide_observed_personal(classified, &raw, dir, left, prior, |_| {
                        panic!("unverified callback")
                    });
                    assert_eq!(
                        (d.action, d.output.as_str(), d.trigger),
                        (Action::Keep, raw.as_str(), Trigger::PrefixProbe)
                    );
                    assert_eq!(d.features.personal_bias_applied, 0.);
                    assert_eq!(d.features.support, 0.);
                }
            }
        }
    }

    #[test]
    fn completed_guards_still_apply_and_incomplete_never_updates_session() {
        use BoundaryEvidence::*;
        for (raw, left, dir) in [
            ("vfibyf", "password: ", Direction::ToRu),
            ("машина", "These are plain words ", Direction::ToEn),
            ("stdout", "", Direction::ToRu),
        ] {
            let called = Cell::new(0);
            let base = format!("{left}{raw}");
            let post = format!("{base} ");
            let longer = format!("{base}a");
            let split = format!("{post}a");
            let marked = format!("{base},");
            let view = EventView {
                pre: Some(&base),
                post: Some(&post),
                stable_target_and_caret: true,
                full_right: true,
                physical_space: true,
                caret: base.len(),
            };
            let witnesses = [
                view.classify(left, raw),
                EventView {
                    pre: Some(&longer),
                    post: Some(&split),
                    ..view
                }
                .classify(left, raw),
                EventView {
                    post: Some(&marked),
                    ..view
                }
                .classify(left, raw),
            ];
            assert_eq!(witnesses, [VerifiedCompleted, Partial, Unknown]);
            for evidence in witnesses {
                let d = decide_observed_personal(evidence, raw, dir, left, 1., |_| {
                    called.set(called.get() + 1);
                    None
                });
                assert_eq!((d.action, d.output.as_str()), (Action::Keep, raw));
                if evidence == VerifiedCompleted {
                    same(&d, &decide_context(raw, dir, left, 1.));
                }
            }
            assert_eq!(called.get(), 0);
        }
        let mut checked = Session::default();
        let mut legacy = Session::default();
        legacy.observe("This is a complete English ", "sentence");
        checked.observe_checked(VerifiedCompleted, "This is a complete English ", "sentence");
        let original = legacy.prior().to_bits();
        assert_ne!(original, 0f32.to_bits());
        for e in [Partial, Unknown] {
            checked.observe_checked(e, "Мы написали новый ", "текст");
            assert_eq!(checked.prior().to_bits(), original);
        }
    }
}
