//! Offline-only instrumentation. Diagnostic shortlist entries are not permissions.
//! No goals, labels, after-context, evaluation identities or post-selection
//! decision features are inputs to this collector. Absent fields stay absent.
use crate::{layout::Mapping, score::Analysis, typo::TypoCandidate};
use std::cell::RefCell;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub text: String,
    pub kind: &'static str,
    pub src_score: f64,
    pub literal_score: f64,
    pub candidate_score: f64,
    pub rank_score: Option<f64>,
    pub src_model: Option<f64>,
    pub literal_model: Option<f64>,
    pub support: f64,
    pub current_support: f64,
}

#[derive(Default)]
struct Sink {
    entries: Vec<Entry>,
    active: bool,
    mappings: Vec<(Mapping, Entry)>,
    mapping: Option<Mapping>,
    literal: Option<Entry>,
}
thread_local! {static SINK: RefCell<Option<Sink>> = const { RefCell::new(None) };}

/// Capture one synchronous simulated boundary; no raw data is held after return or unwind.
pub fn capture<T>(f: impl FnOnce() -> T) -> (T, Vec<Entry>) {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            SINK.with(|s| {
                s.borrow_mut().take();
            });
        }
    }
    SINK.with(|s| {
        let mut s = s.borrow_mut();
        assert!(s.is_none(), "nested capture");
        *s = Some(Sink {
            active: true,
            ..Default::default()
        });
    });
    let _clear = Clear;
    let result = f();
    let entries = SINK.with(|s| s.borrow_mut().take().unwrap().entries);
    (result, entries)
}
fn with_active(f: impl FnOnce(&mut Sink)) {
    SINK.with(|s| {
        if let Some(s) = s.borrow_mut().as_mut().filter(|s| s.active) {
            f(s)
        }
    });
}
pub(crate) fn literal(m: &Mapping, raw: &Analysis, alt: &Analysis, support: f64, current: f64) {
    with_active(|s| {
        let e = Entry {
            text: m.cased_alt.clone() + &m.suffix,
            kind: "literal",
            src_score: raw.score,
            literal_score: alt.score,
            candidate_score: alt.score,
            rank_score: None,
            src_model: raw.model,
            literal_model: alt.model,
            support,
            current_support: current,
        };
        s.mappings.push((m.clone(), e.clone()));
        s.entries.push(e.clone());
        s.literal = Some(e);
        s.mapping = Some(m.clone());
    });
}
pub(crate) fn restore_mapping(m: &Mapping) {
    with_active(|s| {
        s.literal = s
            .mappings
            .iter()
            .rev()
            .find(|(prior, _)| prior == m)
            .map(|(_, e)| e.clone());
        s.mapping = Some(m.clone());
    });
}
pub(crate) fn hit(c: &TypoCandidate) {
    with_active(|s| {
        if let (Some(m), Some(l)) = (&s.mapping, &s.literal) {
            s.entries.push(Entry {
                text: crate::engine::apply_candidate_case(&c.word, m) + &m.suffix,
                kind: c.op.reason(),
                candidate_score: c.lex_score,
                rank_score: Some(c.adjusted),
                ..l.clone()
            });
        }
    });
}
/// A window may replay historical receipts while validating a retro transaction;
/// those nested candidates are not direct candidates on the current token.
pub(crate) fn end_direct() {
    with_active(|s| s.active = false);
}
