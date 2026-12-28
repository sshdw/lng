//! Portable EN/RU keyboard-layout correction engine for LNG.
//!
//! This crate contains no Windows dependencies so it can be compiled and
//! benchmarked on any platform. The Windows binary in the parent package adds
//! keyboard-layout discovery, UI Automation and replacement.

pub mod boundary;
pub mod context;
pub mod decision;
pub mod engine;
pub mod guard;
pub mod kazakh;
pub mod layout;
pub mod personal;
pub mod score;
pub mod tables;
pub mod translit;
pub mod typo;
pub mod v81;
pub mod window;
#[cfg(feature = "wp4-trace")]
pub mod wp4_trace;

pub use context::{prepare_context, PreparedContext};
pub use decision::{
    decide, decide_context, decide_context_personal, decide_prefix, decide_prefix_personal,
    decide_prepared, decide_with_info, Action, Decision, DecisionFeatures, Trigger,
};
pub use engine::{
    correction, correction_context, correction_context_personal, decide_with_context, Run,
    Session,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Ru,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    ToRu,
    ToEn,
}
