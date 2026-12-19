//! Portable EN/RU keyboard-layout correction engine for LNG.
//!
//! This crate contains no Windows dependencies so it can be compiled and
//! benchmarked on any platform. The Windows binary in the parent package adds
//! keyboard-layout discovery, UI Automation and replacement.

pub mod context;
pub mod engine;
pub mod kazakh;
pub mod layout;
pub mod personal;
pub mod score;
pub mod tables;
pub mod translit;
pub mod v81;

pub use engine::{correction, correction_context, decide_with_context, Run, Session};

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
