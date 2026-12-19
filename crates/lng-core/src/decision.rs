//! Structured decision API for LNG v10.
//!
//! The engine is authoritative at word-boundary completion (space/pause):
//! callers pass the complete typed token (plus text before the caret) and
//! receive a [`Decision`] explaining whether to replace it and why. The
//! legacy helpers (`correction`, `correction_context`, `decide_with_context`)
//! are thin adapters over the same pipeline.
//!
//! Prefix probes (while the token is still being typed) are supported by
//! [`decide_prefix`], which never emits [`Action::Replace`].

use crate::context::ContextInfo;
use crate::{Direction, Lang};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Replace,
    Keep,
}

/// When a decision is allowed to take effect. The engine only mutates a
/// completed token at a boundary; prefix probes are informational only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Token completed by Space/Pause; replacement is authoritative.
    Boundary,
    /// Informational probe while the user is still typing; never replaces.
    PrefixProbe,
}

/// Bounded confidence calibration derived from layout margin, language
/// evidence, and guards (never from raw lexicon constants alone).
pub(crate) fn replace_confidence(
    support: f64,
    current_support: f64,
    margin: f64,
    typo: bool,
) -> f32 {
    let evidence = support.clamp(-1.0, 1.0);
    let current = current_support.clamp(-1.0, 1.0);
    let margin_term = (margin.max(0.0) / 6.0).min(1.5);
    let logit = -0.15 + 0.75 * evidence + 0.85 * current + 0.42 * margin_term
        - if typo { 0.35 } else { 0.0 };
    logistic(logit).clamp(0.35, 0.995)
}

pub(crate) fn keep_confidence(guarded: bool, evidence: f64) -> f32 {
    let logit = 0.15 + if guarded { 2.4 } else { 0.0 } + 0.9 * evidence.abs().min(1.0);
    logistic(logit).clamp(0.35, 0.995)
}

fn logistic(x: f64) -> f32 {
    (1.0 / (1.0 + (-x).exp())) as f32
}

/// Prefix probes never replace; confidence reflects the boundary-blocking
/// guard plus available language evidence.
fn decision_keep_prefix_confidence(support: f64) -> f32 {
    keep_confidence(true, support).max(0.9)
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecisionFeatures {
    /// Effective language support in the flip direction (-1..=1).
    pub support: f32,
    /// Current-sentence support only (no previous-sentence/session fallback).
    pub current_support: f32,
    /// True when evidence came from the previous sentence fallback.
    pub previous_sentence_fallback: bool,
    /// Lexicon/model log10 margin between target and source readings.
    pub margin: f32,
    /// True when the correction came from bounded typo search.
    pub typo_corrected: bool,
    /// Token length (mapped characters) considered by the engine.
    pub length: usize,
    /// Source language of the active flip.
    pub source: Lang,
    /// Target language of the active flip.
    pub target: Lang,
}

#[derive(Clone, Debug)]
pub struct Decision {
    pub action: Action,
    /// Full token output: replacement when replacing, original token when kept.
    pub output: String,
    /// Bounded 0..=1 confidence for the chosen action.
    pub confidence: f32,
    pub trigger: Trigger,
    /// Stable machine-readable reason (e.g. `layout_exact_target`,
    /// `typo_damerau1`, `guard_code_shell`, `short_ambiguous_isolated`).
    pub reason: &'static str,
    pub features: DecisionFeatures,
}

impl Decision {
    pub fn replacement(&self) -> Option<&str> {
        match self.action {
            Action::Replace => Some(&self.output),
            Action::Keep => None,
        }
    }
}

/// Authoritative boundary decision for a completed token.
pub fn decide_context(
    token: &str,
    dir: Direction,
    context_before: &str,
    session_prior: f32,
) -> Decision {
    crate::engine::decide_context_impl(token, dir, context_before, session_prior)
}

/// Context-free convenience decision (equivalent to empty context, prior 0).
pub fn decide(token: &str, dir: Direction) -> Decision {
    decide_context(token, dir, "", 0.0)
}

/// Decision using precomputed context information. Raw text is not retained by
/// [`ContextInfo`]: token-level guards and structural summary flags (code/
/// shell/prompt/URL/meta, technical domain, open-quote boundary, command
/// argument, casual-address cue) are shared with the context-aware pipeline,
/// but token-specific wrappers or exact identifier characters that depend on
/// raw context/spelling require [`decide_context`].
pub fn decide_with_info(
    token: &str,
    dir: Direction,
    info: &ContextInfo,
    session_prior: f32,
) -> Decision {
    crate::engine::decide_with_info_impl(token, dir, info, session_prior)
}

/// Prefix probe while the user is still typing. Never emits Replace; the
/// engine remains authoritative only at the complete-token boundary.
pub fn decide_prefix(
    token: &str,
    dir: Direction,
    context_before: &str,
    session_prior: f32,
) -> Decision {
    let info = crate::context::analyze_context(context_before);
    let support = crate::engine::effective_support(&info, session_prior, dir);
    Decision {
        action: Action::Keep,
        output: token.to_string(),
        confidence: decision_keep_prefix_confidence(support),
        trigger: Trigger::PrefixProbe,
        reason: "prefix_probe_incomplete_token",
        features: DecisionFeatures {
            support: support as f32,
            current_support: crate::engine::current_evidence_support(&info, dir) as f32,
            previous_sentence_fallback: info.sentence_reset && !info.current_words,
            margin: 0.0,
            typo_corrected: false,
            length: token.chars().count(),
            source: dir.source(),
            target: dir.target(),
        },
    }
}
