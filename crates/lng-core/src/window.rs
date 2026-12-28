//! Detached synthetic experiment. No host hooks, callbacks, text storage outside
//! this fixed-size value, or authority to perform an edit on a real document.
use crate::engine::{burst_observe, BurstEvidence};
use crate::{layout, Decision, Direction};

/// Supplied by a closed, gap-free synthetic stream. Incarnations are exact
/// identities, not hashes; a field/line, capability or layout change is a barrier.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(C)]
pub struct Epoch {
    pub serial: u64,
    pub root: u64,
    pub input: u64,
    pub layout: u64,
    pub caps: u64,
    pub field: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Policy {
    SyntheticEditableNoPersonal,
    Unknown,
    Personalized,
    Protected,
}
#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    pub epoch: Epoch,
    pub seq: u64,
    pub ms: u64,
    pub policy: Policy,
}
#[derive(Clone, Copy, Debug)]
pub enum Origin {
    LineStart,
    AfterPhysicalSpace,
    Unknown,
}
/// Every unclassified event, including own injections and all kinds of
/// backspace, must be submitted as a barrier. A tick is not typing.
#[derive(Clone, Copy, Debug)]
pub enum Event {
    Start { byte: u64, origin: Origin },
    Position { before: u64, bytes: u8 },
    Tick,
    Barrier,
    Invalidate(Invalidation),
}
/// Closed vocabulary for synthetic invalidation fixtures. Every variant clears
/// immediately, even a move with no click or a backspace inside the current word.
#[derive(Clone, Copy, Debug)]
pub enum Invalidation {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
    Enter,
    Tab,
    Escape,
    BackspaceWithin,
    BackspaceAcross,
    Control,
    Alt,
    Win,
    MouseMove,
    MouseButton,
    MouseWheel,
    Focus,
    Layout,
    Caps,
    Selection,
    Caret,
    Line,
    Paste,
    ForeignInjection,
    OwnInjection,
    Ime,
    DeadKey,
    Touch,
    AutoFill,
    AutoCorrect,
    Programmatic,
    Undo,
    Redo,
    Pause,
    Disabled,
    Unknown,
}
/// A bounded, immutable pre-edit view, ending with the current physical Space.
/// byte_base is its absolute UTF-8 offset. The caller attests append-only field
/// provenance: unchanged bytes elsewhere cannot authenticate a live document.
pub struct Frame<'a> {
    pub byte_base: u64,
    pub snapshot: &'a str,
    pub token: &'a str,
    pub direction: Direction,
    pub prior: f32,
}
/// Data preview only, never an editable native range or a delayed permit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RetroPlan {
    pub count: u8,
    pub old_span_chars: usize,
    pub replacement_span: String,
    pub target_dir: Direction,
}
/// Non-cloneable, synchronous transaction for this immutable synthetic frame.
/// Its private lifetime cannot escape the higher-ranked callback.
pub struct BoundaryTxn<'a> {
    decision: &'a Decision,
    plan: Option<&'a RetroPlan>,
    snapshot: &'a str,
    token: &'a str,
}
impl BoundaryTxn<'_> {
    pub fn decision(&self) -> &Decision {
        self.decision
    }
    pub fn preview(&self) -> Option<&RetroPlan> {
        self.plan
    }
    /// Consume once and materialize exactly one action, never both. No host
    /// callback or external mutable document participates in this operation.
    pub fn commit(self) -> String {
        let end = self.snapshot.len() - 1;
        let (start, replacement) = if let Some(p) = self.plan {
            let start = self.snapshot[..end]
                .char_indices()
                .rev()
                .nth(p.old_span_chars - 1)
                .expect("range validated on the same borrowed snapshot")
                .0;
            (start, p.replacement_span.as_str())
        } else {
            (end - self.token.len(), self.decision.output.as_str())
        };
        let mut out = String::with_capacity(start + replacement.len() + 1);
        out.push_str(&self.snapshot[..start]);
        out.push_str(replacement);
        out.push(' ');
        out
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Receipt {
    prior: u32,
    left: u16,
    len: u8,
    gain: u8,
}
#[repr(C)]
#[derive(Default)]
pub struct Window {
    // All unbounded identities stay full-width. Only the two admitted layout
    // values can ever match an incoming valid epoch (neither matches UNKNOWN).
    identity: [u64; 5],
    widths: u64, // 2 bits per scalar for positions 0..31
    seq: u64,
    ms: u64,
    start: u64,
    // Phase, receipt count, arena used, current scalar length, current byte length.
    state: [u8; 5],
    // Low 2 bits: layout tag; next 2: width of scalar 32; bit 4: line start.
    meta: u8,
    age: u16,
    receipts: [Receipt; 2],
    arena: [u8; 32],
}
const _: () = assert!(std::mem::size_of::<Window>() == 128);
const _: () = assert!(std::mem::size_of::<Receipt>() == 8);
const IDLE: u8 = 0;
const AFTER: u8 = 1;
const TYPING: u8 = 2;
fn enough(numerator: u32) -> bool {
    numerator >= 765
}
fn direction(layout: u64) -> Option<Direction> {
    match layout {
        0x409 => Some(Direction::ToRu),
        0x419 => Some(Direction::ToEn),
        _ => None,
    }
}
const LAYOUT_MASK: u8 = 0b11;
const LINE_START: u8 = 1 << 4;
fn layout_tag(layout: u64) -> u8 {
    match direction(layout) {
        Some(Direction::ToRu) => 1,
        Some(Direction::ToEn) => 2,
        None => 0,
    }
}
impl Window {
    // Keep the last forward epoch even when a bad event scrubs everything
    // else: the first stamp of a new epoch is a barrier, not a word start.
    fn clear_word(&mut self) {
        self.widths = 0;
        self.meta &= LAYOUT_MASK;
        self.state[3..5].fill(0);
    }
    fn width(&self, index: u8) -> u8 {
        let bits = if index < 32 {
            (self.widths >> (2 * index)) as u8
        } else {
            self.meta >> 2
        };
        (bits & 3) + 1
    }
    fn scrub(&mut self) {
        self.clear_word();
        self.state = [0; 5];
        self.age = 0;
        self.receipts = [Receipt::default(); 2];
        self.arena.fill(0);
        self.start = 0;
    }
    fn check(&mut self, s: Stamp) -> bool {
        let e = s.epoch;
        let next = self.seq.checked_add(1) == Some(s.seq);
        let forward = s.seq > self.seq;
        let clock = s.ms >= self.ms;
        let last_physical = self.ms.checked_sub(u64::from(self.age));
        let gap = last_physical.and_then(|v| s.ms.checked_sub(v));
        let identity = [e.serial, e.root, e.input, e.caps, e.field];
        let tag = layout_tag(e.layout);
        let same = self.seq == 0 || (self.identity == identity && self.meta & LAYOUT_MASK == tag);
        self.seq = self.seq.max(s.seq);
        self.ms = self.ms.max(s.ms);
        if forward {
            self.identity = identity;
            self.meta = (self.meta & !LAYOUT_MASK) | tag;
        }
        if !(next
            && clock
            && same
            && s.seq != u64::MAX
            && s.ms != u64::MAX
            && s.policy == Policy::SyntheticEditableNoPersonal
            && e.serial != 0
            && e.root != 0
            && e.input != 0
            && e.caps != 0
            && e.field != 0
            && tag != 0
            && (self.state[0] == IDLE || gap.is_some_and(|v| v <= 1500)))
        {
            self.scrub();
            return false;
        }
        if self.state[0] != IDLE {
            self.age = gap.unwrap() as u16;
        }
        true
    }
    fn physical(&mut self) {
        self.age = 0;
    }
    pub fn event(&mut self, s: Stamp, event: Event) {
        if !self.check(s) {
            return;
        }
        match event {
            Event::Start { byte, origin }
                if !matches!(origin, Origin::Unknown)
                    && byte != u64::MAX
                    && (byte != 0 || matches!(origin, Origin::LineStart))
                    && self.state[0] != TYPING
                    && (self.state[0] != AFTER
                        || (self.start == byte
                            && matches!(origin, Origin::AfterPhysicalSpace))) =>
            {
                self.state[0] = TYPING;
                self.clear_word();
                if matches!(origin, Origin::LineStart) {
                    self.meta |= LINE_START;
                }
                self.start = byte;
                self.physical();
            }
            Event::Position { before, bytes }
                if self.state[0] == TYPING
                    && (1..=4).contains(&bytes)
                    && self.state[3] < 33
                    && before.checked_add(u64::from(bytes)).is_some()
                    && self.start.checked_add(u64::from(self.state[4])) == Some(before) =>
            {
                let index = self.state[3];
                if index < 32 {
                    self.widths |= u64::from(bytes - 1) << (2 * index);
                } else {
                    self.meta |= (bytes - 1) << 2;
                }
                self.state[3] += 1;
                self.state[4] += bytes;
                self.physical();
            }
            Event::Tick => {}
            _ => self.scrub(),
        }
    }
    /// One callback on a proven current frame. A returned clone of its preview
    /// is inert. The stream serial is spent before callback; there is no apply
    /// method or independently supplied decision. A callback declining a plan
    /// cannot retry it. Invalid frames do not evaluate or perform any action.
    pub fn boundary<T>(
        &mut self,
        s: Stamp,
        f: Frame<'_>,
        consume: impl for<'a> FnOnce(BoundaryTxn<'a>) -> T,
    ) -> Option<T> {
        if !self.check(s) {
            return None;
        }
        let left_offset = self
            .start
            .checked_sub(f.byte_base)
            .and_then(|n| usize::try_from(n).ok());
        let parts = left_offset.and_then(|n| Some((f.snapshot.get(..n)?, f.snapshot.get(n..)?)));
        let Some((left, rest)) = parts else {
            self.scrub();
            return None;
        };
        let end = self
            .start
            .checked_add(f.token.len() as u64)
            .and_then(|v| v.checked_add(1));
        if self.state[0] != TYPING
            || self.state[3] == 0
            || !(-1.0..=1.0).contains(&f.prior)
            || left.len() > u16::MAX as usize
            || self.state[4] as usize != f.token.len()
            || !(0..self.state[3])
                .map(|i| self.width(i) as usize)
                .eq(f.token.chars().map(char::len_utf8))
            || direction(s.epoch.layout) != Some(f.direction)
            || rest.strip_suffix(' ') != Some(f.token)
            || end.is_none()
            || f.token.chars().any(char::is_whitespace)
            || (!left.is_empty()
                && !(if self.meta & LINE_START != 0 {
                    left.ends_with(['\n', '\r'])
                } else {
                    left.ends_with(' ')
                }))
        {
            self.scrub();
            return None;
        }
        let (d, ev) = burst_observe(f.token, f.direction, left, f.prior);
        #[cfg(feature = "wp4-trace")]
        crate::wp4_trace::end_direct();
        let plan = match self.plan(&f, left, ev) {
            Ok(p) => p,
            Err(()) => {
                self.scrub();
                return Some(consume(BoundaryTxn {
                    decision: &d,
                    plan: None,
                    snapshot: f.snapshot,
                    token: f.token,
                }));
            }
        };
        if plan.is_some() {
            self.scrub();
        } else if let BurstEvidence::Await(g) = ev {
            self.remember(left, f.token, f.prior, g);
            self.state[0] = AFTER;
            self.start = end.unwrap();
            self.clear_word();
            self.physical();
        } else {
            self.scrub();
        }
        Some(consume(BoundaryTxn {
            decision: &d,
            plan: plan.as_ref(),
            snapshot: f.snapshot,
            token: f.token,
        }))
    }
    fn remove_first(&mut self) {
        let n = self.receipts[0].len as usize;
        let used = self.state[2] as usize;
        self.arena.copy_within(n..used, 0);
        self.arena[used - n..].fill(0);
        self.receipts[0] = self.receipts[1];
        self.receipts[1] = Receipt::default();
        self.state[1] -= 1;
        self.state[2] -= n as u8;
    }
    fn remember(&mut self, left: &str, token: &str, prior: f32, g: u8) {
        if token.len() > 32 || left.len() > u16::MAX as usize {
            self.scrub();
            return;
        }
        while self.state[1] >= 2 || usize::from(self.state[2]) + token.len() > 32 {
            self.remove_first();
        }
        let i = self.state[1] as usize;
        let offset = self.state[2] as usize;
        self.receipts[i] = Receipt {
            prior: prior.to_bits(),
            left: left.len() as u16,
            len: token.len() as u8,
            gain: g,
        };
        self.arena[offset..offset + token.len()].copy_from_slice(token.as_bytes());
        self.state[2] += token.len() as u8;
        self.state[1] += 1;
    }
    fn plan(
        &mut self,
        f: &Frame<'_>,
        left: &str,
        ev: BurstEvidence,
    ) -> Result<Option<RetroPlan>, ()> {
        if self.state[1] == 0 {
            return Ok(None);
        }
        let n = self.state[1] as usize;
        let mut pos = left.len();
        let mut arena_end = self.state[2] as usize;
        let mut starts = [0; 2];
        let mut first = n;
        for i in (0..n).rev() {
            let r = self.receipts[i];
            let len = r.len as usize;
            let Some(end) = pos.checked_sub(1) else { break };
            let Some(start) = end.checked_sub(len) else {
                break;
            };
            // Local clipping can invalidate only the oldest prefix, never justify
            // skipping a failed middle. A byte mismatch contradicts provenance.
            if left.as_bytes().get(end) != Some(&b' ')
                || left.as_bytes().get(start..end) != Some(&self.arena[arena_end - len..arena_end])
            {
                return Err(());
            }
            let Some(old_left) = start.checked_sub(usize::from(r.left)) else {
                break;
            };
            if left.get(old_left..start).is_none() {
                break;
            }
            // With the documented append-only event premise these operands
            // are byte-identical to the original call: same source, original
            // bounds/prior, direction, immutable tables and disabled personal.
            #[cfg(test)]
            {
                let (d, replayed) = burst_observe(
                    &left[start..end],
                    f.direction,
                    &left[old_left..start],
                    f32::from_bits(r.prior),
                );
                if replayed != BurstEvidence::Await(r.gain) || d.reason != "no_confident_correction"
                {
                    return Err(());
                }
            }
            if !licensed(&left[start..end], f.direction, BurstEvidence::Await(r.gain)) { return Err(()); }
            starts[i] = start;
            first = i;
            pos = start;
            arena_end -= len;
        }
        if ev == BurstEvidence::None {
            return Ok(None);
        }
        if ev == BurstEvidence::Await(0) {
            // This token may start a new prefix, but its zero gain cannot
            // certify a terminal or revive an older clipped receipt.
            self.expire_prefix(first);
            return Ok(None);
        }
        if !licensed(f.token,f.direction,ev) {return Err(());}
        for i in first..n {
            let old = &left[starts[i]..];
            if let BurstEvidence::Await(g) = ev {
                let sum = self.receipts[i..n]
                    .iter()
                    .map(|r| u32::from(r.gain))
                    .sum::<u32>()
                    + u32::from(g);
                if !enough(8 * sum)
                    || !old
                        .split_terminator(' ')
                        .chain(std::iter::once(f.token))
                        .any(|t| t.chars().count() > 1)
                    || !old.split_terminator(' ').any(|t| t != f.token)
                {
                    continue;
                }
            }
            let mut replacement_span = String::new();
            for ch in old.chars().chain(f.token.chars()) {
                if ch == ' ' {
                    replacement_span.push(ch);
                } else {
                    replacement_span.push(layout::map_char(ch, f.direction).ok_or(())?);
                }
            }
            return Ok(Some(RetroPlan {
                count: (n - i + 1) as u8,
                old_span_chars: old.chars().count() + f.token.chars().count(),
                replacement_span,
                target_dir: f.direction,
            }));
        }
        // A prior whose complete original view was lost can never reappear
        // just because a later caller supplies a wider slice.
        self.expire_prefix(first);
        Ok(None)
    }

    fn expire_prefix(&mut self, count: usize) {
        for _ in 0..count {
            self.remove_first();
        }
    }
}

// Revalidate immutable lexical roles against actual verified bytes, without allocation.
// Capture certified the original guard/context. Epoch, timing and exact arena equality
// above, plus immutable tables/grammar, bind that receipt to this same physical span.
fn licensed(raw: &str, dir: crate::Direction, ev: BurstEvidence) -> bool {
    use crate::tables::roles;
    let mut buf = [0u8; 128];
    let mut used = 0;
    for c in raw.chars() {
        let Some(ch) = layout::map_char(c, dir) else {
            return false;
        };
        let end = used + ch.len_utf8();
        if end > buf.len() {
            return false;
        }
        ch.encode_utf8(&mut buf[used..end]);
        used = end;
    }
    let Ok(alt) = std::str::from_utf8(&buf[..used]) else {
        return false;
    };
    if ev == BurstEvidence::Await(0) {
        return dir == crate::Direction::ToRu
            && matches!(
                (raw, alt),
                ("d", "в")
                    | ("r", "к")
                    | ("c", "с")
                    | ("e", "у")
                    | ("f", "а")
                    | ("b", "и")
                    | ("j", "о")
                    | ("z", "я")
            );
    }
    if roles::forbidden_word(raw) || roles::forbidden_word(alt) {
        return false;
    }
    let Some(t) = roles::evidence(dir.target(), alt) else {
        return false;
    };
    if t.denied != 0 || !t.empirical {
        return false;
    }
    match ev {
        BurstEvidence::Anchor => true,
        BurstEvidence::Await(g) => roles::evidence(dir.source(), raw)
            .is_some_and(|s| s.empirical && t.q.checked_sub(s.q) == Some(g)),
        BurstEvidence::None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stamp(seq: u64, ms: u64) -> Stamp {
        Stamp {
            seq,
            ms,
            epoch: Epoch {
                serial: 1,
                root: 2,
                input: 3,
                layout: 0x409,
                caps: 4,
                field: 5,
            },
            policy: Policy::SyntheticEditableNoPersonal,
        }
    }
    fn first() -> Window {
        let mut w = Window::default();
        w.event(
            stamp(1, 1),
            Event::Start {
                byte: 0,
                origin: Origin::LineStart,
            },
        );
        w.event(
            stamp(2, 2),
            Event::Position {
                before: 0,
                bytes: 1,
            },
        );
        w.boundary(
            stamp(3, 3),
            Frame {
                snapshot: "z ",
                token: "z",
                byte_base: 0,
                direction: Direction::ToRu,
                prior: 0.,
            },
            |t| assert!(t.preview().is_none()),
        )
        .unwrap();
        assert_eq!(w.state[1], 1);
        w
    }
    fn scrubbed(w: &Window) {
        assert_eq!(w.state, [0; 5]);
        assert_eq!(w.age, 0);
        assert_eq!(w.widths, 0);
        assert_eq!(w.meta & !LAYOUT_MASK, 0);
        assert_eq!(w.arena, [0; 32]);
        assert!(w
            .receipts
            .iter()
            .all(|r| r.prior == 0 && r.left == 0 && r.len == 0 && r.gain == 0));
    }

    #[test]
    fn unproven_completion_spends_stamp_and_erases_live_window() {
        use crate::boundary::BoundaryEvidence::*;
        for evidence in [Partial, Unknown] {
            let mut w = first();
            let frame = || Frame {
                byte_base: 0,
                snapshot: "z b ",
                token: "b",
                direction: Direction::ToRu,
                prior: 1.,
            };
            w.event(
                stamp(4, 4),
                Event::Start {
                    byte: 2,
                    origin: Origin::AfterPhysicalSpace,
                },
            );
            w.event(
                stamp(5, 5),
                Event::Position {
                    before: 2,
                    bytes: 1,
                },
            );
            assert_eq!(w.state[1], 1);
            assert!(w
                .boundary_checked(evidence, stamp(6, 6), frame(), |_| panic!(
                    "unproven transaction"
                ))
                .is_none());
            scrubbed(&w);
            assert!(w
                .boundary_checked(VerifiedCompleted, stamp(6, 6), frame(), |_| panic!(
                    "reissued spent stamp"
                ))
                .is_none());
            scrubbed(&w);
        }
    }

    #[test]
    fn all_barriers_and_identity() {
        use Invalidation::*;
        for why in [
            Left,
            Right,
            Up,
            Down,
            Home,
            End,
            PageUp,
            PageDown,
            Delete,
            Enter,
            Tab,
            Escape,
            BackspaceWithin,
            BackspaceAcross,
            Control,
            Alt,
            Win,
            MouseMove,
            MouseButton,
            MouseWheel,
            Focus,
            Layout,
            Caps,
            Selection,
            Caret,
            Line,
            Paste,
            ForeignInjection,
            OwnInjection,
            Ime,
            DeadKey,
            Touch,
            AutoFill,
            AutoCorrect,
            Programmatic,
            Undo,
            Redo,
            Pause,
            Disabled,
            Unknown,
        ] {
            let mut w = first();
            w.event(stamp(4, 4), Event::Invalidate(why));
            scrubbed(&w);
            w.event(
                stamp(5, 5),
                Event::Position {
                    before: 2,
                    bytes: 1,
                },
            );
            scrubbed(&w);
            w.event(
                stamp(6, 6),
                Event::Start {
                    byte: 2,
                    origin: Origin::AfterPhysicalSpace,
                },
            );
            assert_eq!(w.state[0], TYPING);
        }
        for field in 0..10 {
            let mut w = first();
            let mut s = stamp(4, 4);
            match field {
                0 => s.epoch.serial += 1,
                1 => s.epoch.root += 1,
                2 => s.epoch.input += 1,
                3 => s.epoch.layout = 0x419,
                4 => s.epoch.caps += 1,
                5 => s.epoch.field += 1,
                6 => s.policy = Policy::Protected,
                7 => s.policy = Policy::Unknown,
                8 => s.policy = Policy::Personalized,
                _ => s.epoch.layout = 0,
            }
            w.event(s, Event::Tick);
            scrubbed(&w);
            w.event(stamp(5, 5), Event::Tick);
            scrubbed(&w);
        }
    }
    #[test]
    fn time_sequence_geometry() {
        for (delay, clear) in [(1499, false), (1500, false), (1501, true)] {
            let mut w = first();
            w.event(stamp(4, 703), Event::Tick);
            w.event(stamp(5, 3 + delay), Event::Tick);
            assert_eq!(w.state[1] == 0, clear);
        }
        for s in [
            stamp(3, 4),
            stamp(2, 4),
            stamp(5, 4),
            stamp(u64::MAX, 4),
            stamp(4, 2),
            stamp(4, u64::MAX),
        ] {
            let mut w = first();
            w.event(s, Event::Tick);
            scrubbed(&w);
            assert!(w.seq >= 3 && w.ms >= 3);
        }
        let mut w = first();
        w.event(stamp(4, 100), Event::Tick);
        w.event(stamp(5, 80), Event::Tick);
        scrubbed(&w);
        for (byte, origin) in [
            (3, Origin::AfterPhysicalSpace),
            (2, Origin::LineStart),
            (2, Origin::Unknown),
        ] {
            let mut w = first();
            w.event(stamp(4, 4), Event::Start { byte, origin });
            scrubbed(&w);
        }
    }
    fn seed_two() -> Window {
        let mut w = first();
        w.event(
            stamp(4, 4),
            Event::Start {
                byte: 2,
                origin: Origin::AfterPhysicalSpace,
            },
        );
        w.event(
            stamp(5, 5),
            Event::Position {
                before: 2,
                bytes: 1,
            },
        );
        w.event(
            stamp(6, 6),
            Event::Position {
                before: 3,
                bytes: 1,
            },
        );
        w
    }
    #[test]
    fn authentic_replay_clipping_and_nonreissuance() {
        for (view, base, allowed) in [
            ("z yt ", 0, true),
            (" yt ", 1, false),
            ("yt ", 2, false),
            ("x yt ", 0, false),
            ("z  yt ", 0, false),
            ("z\tyt ", 0, false),
            ("z yt\u{a0}", 0, false),
        ] {
            let mut w = seed_two();
            let f = || Frame {
                snapshot: view,
                byte_base: base,
                token: "yt",
                direction: Direction::ToRu,
                prior: 0.,
            };
            let r = w.boundary(stamp(7, 7), f(), |t| t.preview().is_some());
            assert_eq!(r == Some(true), allowed, "{view}");
            assert!(w.boundary(stamp(7, 7), f(), |_| ()).is_none());
        }
        let mut w = seed_two();
        let f = Frame {
            snapshot: "z yt ",
            byte_base: 0,
            token: "yt",
            direction: Direction::ToRu,
            prior: 0.,
        };
        w.boundary(stamp(7, 7), f, |tx| {
            assert!(tx.preview().is_some());
            // Dropping the uncommitted transaction issues no edit.
        })
        .unwrap();
        scrubbed(&w);
    }
    #[test]
    fn r3_neutral_clipping_is_irreversible_but_not_a_full_reset() {
        assert_eq!(std::mem::size_of::<Window>(), 128);
        for (view, base, live, result) in [
            ("z b ", 0, "zb", "я и он "),
            (" b ", 1, "b", "z и он "),
            ("b ", 2, "b", "z и он "),
            ("x b ", 0, "", "z b он "),
        ] {
            let mut w = first();
            w.event(
                stamp(4, 4),
                Event::Start {
                    byte: 2,
                    origin: Origin::AfterPhysicalSpace,
                },
            );
            w.event(
                stamp(5, 5),
                Event::Position {
                    before: 2,
                    bytes: 1,
                },
            );
            w.boundary(
                stamp(6, 6),
                Frame {
                    snapshot: view,
                    byte_base: base,
                    token: "b",
                    direction: Direction::ToRu,
                    prior: 0.,
                },
                |tx| {
                    assert_eq!(tx.decision().reason, "no_confident_correction");
                    assert!(tx.preview().is_none());
                    assert_eq!(tx.commit(), view);
                },
            )
            .unwrap();
            assert_eq!(&w.arena[..usize::from(w.state[2])], live.as_bytes());
            assert_eq!(w.state[1] as usize, live.len());
            assert!(w.receipts[..live.len()].iter().all(|r| r.gain == 0));
            if live.is_empty() {
                scrubbed(&w);
            }
            for (i, ev) in [
                Event::Start {
                    byte: 4,
                    origin: Origin::AfterPhysicalSpace,
                },
                Event::Position {
                    before: 4,
                    bytes: 1,
                },
                Event::Position {
                    before: 5,
                    bytes: 1,
                },
            ]
            .into_iter()
            .enumerate()
            {
                let n = 7 + i as u64;
                w.event(stamp(n, n), ev);
            }
            let f = || Frame {
                snapshot: "z b jy ",
                byte_base: 0,
                token: "jy",
                direction: Direction::ToRu,
                prior: 0.,
            };
            w.boundary(stamp(10, 10), f(), |tx| {
                assert_eq!(tx.decision().reason, "layout_exact_target");
                assert_eq!(tx.decision().output, "он");
                assert_eq!(
                    tx.preview()
                        .map(|p| (p.count, p.old_span_chars, p.replacement_span.as_str())),
                    match live.len() {
                        2 => Some((3, 6, "я и он")),
                        1 => Some((2, 4, "и он")),
                        _ => None,
                    }
                );
                assert_eq!(tx.commit(), result);
            })
            .unwrap();
            scrubbed(&w);
            assert!(w.boundary(stamp(10, 10), f(), |_| ()).is_none());
        }
    }


    #[test]
    fn wider_later_view_must_not_resurrect_clipped_member() {
        let mut w = first();
        w.event(
            stamp(4, 4),
            Event::Start {
                byte: 2,
                origin: Origin::AfterPhysicalSpace,
            },
        );
        w.event(
            stamp(5, 5),
            Event::Position {
                before: 2,
                bytes: 1,
            },
        );
        w.boundary(
            stamp(6, 6),
            Frame {
                snapshot: "b ",
                byte_base: 2,
                token: "b",
                direction: Direction::ToRu,
                prior: 0.,
            },
            |tx| assert!(tx.preview().is_none()),
        )
        .unwrap();
        w.event(
            stamp(7, 7),
            Event::Start {
                byte: 4,
                origin: Origin::AfterPhysicalSpace,
            },
        );
        w.event(
            stamp(8, 8),
            Event::Position {
                before: 4,
                bytes: 1,
            },
        );
        w.event(
            stamp(9, 9),
            Event::Position {
                before: 5,
                bytes: 1,
            },
        );
        let n = w.boundary(
            stamp(10, 10),
            Frame {
                snapshot: "z b ns ",
                byte_base: 0,
                token: "ns",
                direction: Direction::ToRu,
                prior: 0.,
            },
            |tx| tx.preview().unwrap().count,
        );
        assert_eq!(n, Some(2));
    }

    #[test]
    fn retained_arena_units_and_no_surviving_gap() {
        assert!(!enough(764));
        assert!(enough(765));
        assert!(enough(766));
        assert!(!enough(8 * 95));
        assert!(enough(8 * 96));
        let mut w = Window::default();
        for n in [31, 32, 33] {
            w.remember("", &"a".repeat(n), 0., 1);
            assert_eq!(w.state[2] as usize, if n <= 32 { n } else { 0 });
        }
        w.remember("", "яя", 0., 1);
        assert_eq!(w.state[2], 4);
        w.remember("", "b", 0., 1);
        w.remember("", "cd", 0., 1);
        assert_eq!(&w.arena[..3], b"bcd");
        w.remember("", "x", 0., 1);
        assert_eq!(&w.arena[..3], b"cdx");
        w.remember(&" ".repeat(65536), "x", 0., 1);
        scrubbed(&w);
        let sample = "a е\u{301} 🙂";
        assert_eq!(
            (
                sample.chars().count(),
                sample.len(),
                sample.encode_utf16().count()
            ),
            (6, 11, 7)
        );
    }
}
