//! Closed synthetic editor. Nothing here authenticates a native input or editor.
use lng_core::{
    boundary::BoundaryEvidence as Edge,
    window::{Epoch, Event, Frame, Origin, Policy, Stamp, Window},
    Action, Direction, Session,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    Us,
    Ru,
}
impl Layout {
    fn id(self) -> u64 {
        match self {
            Self::Us => 0x409,
            Self::Ru => 0x419,
        }
    }
    fn dir(self) -> Direction {
        match self {
            Self::Us => Direction::ToRu,
            Self::Ru => Direction::ToEn,
        }
    }
}
/// ANSI position IDs, explicitly fixed standard US / RU winkeys, base and Shift only.
pub fn glyph(layout: Layout, id: &str, shift: bool) -> Option<char> {
    if id == "Space" {
        return (!shift).then_some(' ');
    }
    const KEYS: [&str; 47] = [
        "Backquote",
        "Digit1",
        "Digit2",
        "Digit3",
        "Digit4",
        "Digit5",
        "Digit6",
        "Digit7",
        "Digit8",
        "Digit9",
        "Digit0",
        "Minus",
        "Equal",
        "KeyQ",
        "KeyW",
        "KeyE",
        "KeyR",
        "KeyT",
        "KeyY",
        "KeyU",
        "KeyI",
        "KeyO",
        "KeyP",
        "BracketLeft",
        "BracketRight",
        "Backslash",
        "KeyA",
        "KeyS",
        "KeyD",
        "KeyF",
        "KeyG",
        "KeyH",
        "KeyJ",
        "KeyK",
        "KeyL",
        "Semicolon",
        "Quote",
        "KeyZ",
        "KeyX",
        "KeyC",
        "KeyV",
        "KeyB",
        "KeyN",
        "KeyM",
        "Comma",
        "Period",
        "Slash",
    ];
    let idx = KEYS.iter().position(|k| *k == id)?;
    (match (layout, shift) {
        (Layout::Us, false) => r#"`1234567890-=qwertyuiop[]\asdfghjkl;'zxcvbnm,./"#,
        (Layout::Us, true) => r##"~!@#$%^&*()_+QWERTYUIOP{}|ASDFGHJKL:"ZXCVBNM<>?"##,
        (Layout::Ru, false) => r#"ё1234567890-=йцукенгшщзхъ\фывапролджэячсмитьбю."#,
        (Layout::Ru, true) => r##"Ё!"№;%:?*()_+ЙЦУКЕНГШЩЗХЪ/ФЫВАПРОЛДЖЭЯЧСМИТЬБЮ,"##,
    })
    .chars()
    .nth(idx)
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct View {
    pub text: String,
    pub lo: usize,
    pub hi: usize,
    pub field_start: bool,
    pub field_end: bool,
}
impl View {
    pub fn valid(&self) -> bool {
        self.lo <= self.hi
            && self.text.is_char_boundary(self.lo)
            && self.text.is_char_boundary(self.hi)
    }
    pub fn insert(&self, c: char) -> Self {
        let mut n = self.clone();
        n.text.insert(self.lo, c);
        n.lo += c.len_utf8();
        n.hi = n.lo;
        n
    }
    fn right(&self) -> Edge {
        match self.text[self.lo..].chars().next() {
            Some(' ') => Edge::VerifiedCompleted,
            None if self.field_end => Edge::VerifiedCompleted,
            Some(c) if letter(c) => Edge::Partial,
            _ => Edge::Unknown,
        }
    }
}
fn letter(c: char) -> bool {
    c.is_ascii_alphabetic() || ('А'..='я').contains(&c) || matches!(c, 'Ё' | 'ё')
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Anchor {
    Start,
    Space,
    Unknown,
}
#[derive(Debug)]
pub struct Ticket {
    epoch: u64,
    rev: u64,
    pre: View,
    ch: char,
    layout: Layout,
}
pub type Id = Rc<Ticket>;
pub struct Outcome {
    pub epoch: u64,
    pub anchor: Anchor,
    pub edge: Edge,
    pub reason: &'static str,
    pub layout: Layout,
    pub pre: View,
    pub typed: Option<(usize, usize)>,
    pub post_key: View,
    pub after: View,
    pub decision: String,
    pub direct: String,
    pub why: &'static str,
    pub replace: bool,
    pub retro: u8,
    pub edits: Option<(usize, usize, String)>,
    pub callbacks: u8,
    pub observations: u8,
    pub prior: u32,
    pub next_prior: u32,
    pub candidates: Vec<String>,
}
pub struct Actor {
    pub view: View,
    pub layout: Option<Layout>,
    pub epoch: u64,
    rev: u64,
    seq: u64,
    suspended: bool,
    ime: bool,
    // Last snapshot is for diagnostics only while this latch is set.
    uncertain: bool,
    pub pending: Option<Id>,
    start: Option<usize>,
    anchor: Anchor,
    fresh: Option<(Anchor, usize)>,
    session: Session,
    window: Window,
    capture: bool,
}
impl Actor {
    pub fn new(v: View, layout: Layout, capture: bool) -> Self {
        assert!(v.valid());
        let fresh = (v.field_start && v.lo == 0 && v.hi == 0).then_some((Anchor::Start, 0));
        Self {
            view: v,
            layout: Some(layout),
            epoch: 1,
            rev: 0,
            seq: 0,
            suspended: false,
            ime: false,
            uncertain: false,
            pending: None,
            start: None,
            anchor: Anchor::Unknown,
            fresh,
            session: Session::default(),
            window: Window::default(),
            capture,
        }
    }
    fn stamp(&mut self) -> Stamp {
        self.seq += 1;
        Stamp {
            epoch: Epoch {
                serial: self.epoch,
                root: 1,
                input: 1,
                caps: 1,
                field: 1,
                layout: self.layout.map_or(0, Layout::id),
            },
            seq: self.seq,
            ms: self.seq * 2,
            policy: Policy::SyntheticEditableNoPersonal,
        }
    }
    fn event(&mut self, e: Event) {
        let s = self.stamp();
        self.window.event(s, e);
    }
    pub fn invalidate(&mut self) {
        self.epoch += 1;
        // Losing the dispatch is not evidence that the editor rejected it.
        // A purely causal barrier (e.g. idle) otherwise preserves known geometry.
        if self.pending.take().is_some() {
            self.uncertain = true;
        }
        self.start = None;
        self.anchor = Anchor::Unknown;
        self.fresh = None;
        self.session = Session::default();
        self.event(Event::Barrier);
    }
    pub fn external(&mut self, v: View) {
        assert!(v.valid());
        self.invalidate();
        self.rev += 1;
        self.view = v;
        self.uncertain = false; // authoritative replacement, even with identical bytes
    }
    pub fn select_layout(&mut self, l: Option<Layout>) {
        self.layout = l;
        self.invalidate();
        if self.view.lo == 0 && self.view.hi == 0 && self.view.field_start && !self.uncertain {
            self.fresh = Some((Anchor::Start, 0));
        }
    }
    pub fn focus(&mut self, on: bool) {
        self.suspended = !on;
        self.layout = None;
        self.uncertain(); // focus notifications do not carry an editor snapshot
    }
    pub fn ime(&mut self, on: bool) {
        self.ime = on;
        self.uncertain(); // composition may change text, selection or bounds
    }
    /// Unknown producer or unsupported insertion: the editor may have changed in an
    /// unobservable way. Never continue until a fresh external view is supplied.
    pub fn uncertain(&mut self) {
        self.uncertain = true;
        self.invalidate();
    }
    /// A matched disposition proves no insertion; an old wire ordinal does not.
    pub fn reject(&mut self, id: Option<Id>) -> bool {
        let matched = self
            .pending
            .take()
            .zip(id)
            .is_some_and(|(p, id)| Rc::ptr_eq(&p, &id));
        if matched {
            self.invalidate();
        } else {
            self.uncertain();
        }
        matched
    }
    pub fn down(&mut self, id: &str, shift: bool) -> Option<Id> {
        if self.pending.is_some() {
            self.uncertain();
        }
        if self.suspended || self.ime || self.uncertain || self.view.lo != self.view.hi {
            self.uncertain();
            return None;
        }
        let Some((layout, ch)) = self
            .layout
            .and_then(|l| glyph(l, id, shift).map(|c| (l, c)))
        else {
            self.uncertain();
            return None;
        };
        let t = Rc::new(Ticket {
            epoch: self.epoch,
            rev: self.rev,
            pre: self.view.clone(),
            ch,
            layout,
        });
        self.pending = Some(t.clone());
        Some(t)
    }
    pub fn ack(&mut self, id: &Id, post: View, key_source: bool) -> Option<Outcome> {
        let valid = self.pending.take().is_some_and(|p| Rc::ptr_eq(&p, id))
            && key_source
            && id.epoch == self.epoch
            && id.rev == self.rev
            && Some(id.layout) == self.layout
            && id.pre == self.view
            && post == id.pre.insert(id.ch);
        if !valid {
            self.uncertain();
            return None;
        }
        self.rev += 1;
        self.view = post;
        let pre = &id.pre;
        if id.ch != ' ' {
            if !letter(id.ch) {
                self.invalidate();
                return None;
            }
            if self.start.is_none() {
                self.start = Some(pre.lo);
                self.anchor = self
                    .fresh
                    .take()
                    .filter(|(_, at)| *at == pre.lo)
                    .map_or(Anchor::Unknown, |(a, _)| a);
                self.event(Event::Start {
                    byte: pre.lo as u64,
                    origin: match self.anchor {
                        Anchor::Start => Origin::LineStart,
                        Anchor::Space => Origin::AfterPhysicalSpace,
                        Anchor::Unknown => Origin::Unknown,
                    },
                });
            }
            self.event(Event::Position {
                before: pre.lo as u64,
                bytes: id.ch.len_utf8() as u8,
            });
            return None;
        }
        let edge = pre.right();
        let typed = self.start.take().map(|a| (a, pre.lo));
        let anchor = self.anchor;
        self.anchor = Anchor::Unknown;
        let prior = self.session.prior();
        let mut o = Outcome {
            epoch: self.epoch,
            anchor,
            edge,
            reason: "admitted",
            layout: id.layout,
            pre: pre.clone(),
            typed,
            post_key: self.view.clone(),
            after: self.view.clone(),
            decision: String::new(),
            direct: String::new(),
            why: "",
            replace: false,
            retro: 0,
            edits: None,
            callbacks: 0,
            observations: 0,
            prior: prior.to_bits(),
            next_prior: prior.to_bits(),
            candidates: vec![],
        };
        let (a, b) = typed.unwrap_or((pre.lo, pre.lo));
        let tok = &pre.text[a..b];
        o.reason = if typed.is_none() {
            "no_typed_run"
        } else if !pre.field_start {
            "clipped_left_context"
        } else if anchor == Anchor::Unknown {
            "unknown_anchor"
        } else if edge != Edge::VerifiedCompleted {
            "right_not_complete"
        } else if tok.chars().count() > 33 || a > u16::MAX as usize {
            "outside_window"
        } else {
            "admitted"
        };
        let s = self.stamp();
        let eligible = o.reason == "admitted";
        let evidence = if eligible { edge } else { Edge::Unknown };
        let prefix = &self.view.text[..self.view.lo];
        let frame = Frame {
            byte_base: 0,
            snapshot: prefix,
            token: tok,
            direction: id.layout.dir(),
            prior,
        };
        let act = || {
            self.window.boundary_checked(evidence, s, frame, |tx| {
                o.callbacks += 1;
                let d = tx.decision();
                o.decision = format!("{d:?}");
                o.direct = d.output.clone();
                o.replace = d.action == Action::Replace;
                o.why = d.reason;
                if let Some(p) = tx.preview() {
                    o.retro = p.count;
                    let start = pre.text[..b]
                        .char_indices()
                        .rev()
                        .nth(p.old_span_chars - 1)
                        .expect("checked retro span")
                        .0;
                    o.edits = Some((start, b, p.replacement_span.clone()));
                } else if o.replace {
                    o.edits = Some((a, b, d.output.clone()));
                }
                tx.commit()
            })
        };
        #[cfg(feature = "wp4-trace")]
        let (next, seen) = if self.capture {
            lng_core::wp4_trace::capture(act)
        } else {
            (act(), vec![])
        };
        #[cfg(feature = "wp4-trace")]
        for c in seen {
            assert!(
                c.src_score.is_finite()
                    && c.literal_score.is_finite()
                    && c.candidate_score.is_finite()
                    && c.support.is_finite()
            );
            if !o.candidates.contains(&c.text) {
                o.candidates.push(c.text);
            }
        }
        #[cfg(not(feature = "wp4-trace"))]
        let next = {
            assert!(!self.capture);
            act()
        };
        if let Some(next) = next {
            let body = next
                .strip_suffix(' ')
                .expect("engine commit preserves delimiter");
            let split = body.rfind(' ').map_or(0, |p| p + 1);
            self.session
                .observe_checked(evidence, &body[..split], &body[split..]);
            o.observations += 1;
            let at = next.len();
            let mut final_text = next;
            final_text.push_str(&pre.text[b..]);
            if self.view.text != final_text {
                self.rev += 1;
            }
            self.view.text = final_text;
            self.view.lo = at;
            self.view.hi = at;
        } else if eligible {
            o.reason = "window_declined";
        }
        // Spend the original physical separator as a NEW left witness. A synchronous
        // engine commit may replace only bytes strictly before that same separator.
        self.fresh = Some((Anchor::Space, self.view.lo));
        o.after = self.view.clone();
        o.next_prior = self.session.prior().to_bits();
        Some(o)
    }
    pub fn status(&self) -> &'static str {
        if self.uncertain {
            "unknown_editor"
        } else if self.pending.is_some() {
            "pending"
        } else if self.suspended {
            "unfocused"
        } else if self.ime {
            "ime"
        } else if self.layout.is_none() {
            "unbound_layout"
        } else if self.start.is_some() {
            "uncommitted_run"
        } else {
            "settled"
        }
    }
    pub fn stroke(&mut self, key: &str, shift: bool) -> Option<Outcome> {
        let id = self.down(key, shift)?;
        let post = self.view.insert(id.ch);
        self.ack(&id, post, true)
    }
    pub fn accept(&mut self, id: Option<Id>) -> Option<Outcome> {
        let Some(t) = id else {
            self.uncertain();
            return None;
        };
        let post = t.pre.insert(t.ch);
        self.ack(&t, post, true)
    }
}
#[cfg(test)]
mod tests;
