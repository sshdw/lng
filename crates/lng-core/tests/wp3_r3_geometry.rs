//! Geometry is evidence of scalar widths, not proof of unobserved keystroke text.
use lng_core::{window::*, Direction};

const EN: u64 = 0x409;
const RU: u64 = 0x419;
fn stamp(seq: u64, layout: u64) -> Stamp {
    Stamp {
        epoch: Epoch {
            serial: 1,
            root: 2,
            input: 3,
            caps: 4,
            field: 5,
            layout,
        },
        seq,
        ms: seq,
        policy: Policy::SyntheticEditableNoPersonal,
    }
}
fn token(widths: &[u8]) -> String {
    widths
        .iter()
        .map(|n| ['a', '\u{e9}', '\u{6c34}', '\u{1f642}'][usize::from(*n - 1)])
        .collect()
}
fn type_at(w: &mut Window, next: &mut u64, base: u64, widths: &[u8], layout: u64, origin: Origin) {
    w.event(stamp(*next, layout), Event::Start { byte: base, origin });
    *next += 1;
    let mut before = base;
    for &bytes in widths {
        w.event(stamp(*next, layout), Event::Position { before, bytes });
        *next += 1;
        before += u64::from(bytes);
    }
}
fn accept(w: &mut Window, s: Stamp, snapshot: &str, token: &str, base: u64, expect: bool) {
    let mut called = false;
    let result = w.boundary(
        s,
        Frame {
            snapshot,
            token,
            byte_base: base,
            prior: 0.,
            direction: if s.epoch.layout == RU {
                Direction::ToEn
            } else {
                Direction::ToRu
            },
        },
        |_| {
            called = true;
        },
    );
    assert_eq!((called, result.is_some()), (expect, expect));
}
fn geometry(physical: &[u8], actual: &[u8], layout: u64, expect: bool) {
    let mut w = Window::default();
    let mut next = 1;
    let t = token(actual);
    type_at(&mut w, &mut next, 0, physical, layout, Origin::LineStart);
    accept(&mut w, stamp(next, layout), &format!("{t} "), &t, 0, expect);
}

#[test]
fn original_review_and_every_permutation_of_four_distinct_widths() {
    for layout in [EN, RU] {
        geometry(&[1, 2], &[1, 2], layout, true);
        geometry(&[2, 1], &[1, 2], layout, false);
        let mut permutations = vec![];
        for a in 1..=4 {
            for b in 1..=4 {
                for c in 1..=4 {
                    for d in 1..=4 {
                        let path = [a, b, c, d];
                        let mut sorted = path;
                        sorted.sort();
                        if sorted == [1, 2, 3, 4] {
                            permutations.push(path);
                        }
                    }
                }
            }
        }
        assert_eq!(permutations.len(), 24);
        for p in &permutations {
            for t in &permutations {
                geometry(p, t, layout, p == t);
            }
        }
    }
}

#[test]
fn all_33_widths_are_significant_including_last_two_bits_and_capacity() {
    for last in 1..=4 {
        let mut widths = (0..33).map(|i| 1 + (i % 4) as u8).collect::<Vec<_>>();
        widths[32] = last;
        geometry(&widths, &widths, RU, true);
        for ix in 0..32 {
            let mut incorrect = widths.clone();
            if incorrect[ix] != last {
                incorrect.swap(ix, 32);
                geometry(&incorrect, &widths, RU, false);
            }
        }
    }
    geometry(&[4; 33], &[4; 33], EN, true);
    geometry(&[1; 34], &[1; 34], EN, false);
    assert_eq!(std::mem::size_of::<Window>(), 128);
}

#[test]
fn contradiction_spends_current_input_and_scrubs_prior_receipts() {
    let mut w = Window::default();
    let mut n = 1;
    type_at(&mut w, &mut n, 0, &[1], EN, Origin::LineStart);
    accept(&mut w, stamp(n, EN), "z ", "z", 0, true);
    n += 1;
    type_at(&mut w, &mut n, 2, &[2, 1], EN, Origin::AfterPhysicalSpace);
    accept(&mut w, stamp(n, EN), "z m\u{e9} ", "m\u{e9}", 0, false);
    n += 1;
    accept(&mut w, stamp(n, EN), "z m\u{e9} ", "m\u{e9}", 0, false);
    n += 1;
    // Re-arm at the prior absolute location; the scrubbed 'z' must not contribute.
    type_at(&mut w, &mut n, 2, &[1, 1], EN, Origin::AfterPhysicalSpace);
    let plan = w.boundary(
        stamp(n, EN),
        Frame {
            snapshot: "z yt ",
            token: "yt",
            byte_base: 0,
            prior: 0.,
            direction: Direction::ToRu,
        },
        |tx| tx.preview().is_some(),
    );
    assert_eq!(plan, Some(false));
}

#[test]
fn stale_duplicate_clipped_or_changed_epoch_does_not_validate_geometry() {
    for case in 0..12 {
        let mut w = Window::default();
        let mut n = 1;
        type_at(&mut w, &mut n, 0, &[4; 33], RU, Origin::LineStart);
        let mut s = stamp(n, RU);
        let mut base = 0;
        match case {
            0 => s.seq -= 1,
            1 => s.seq -= 2,
            2 => base = 1,
            3 => s.epoch.layout = EN,
            4 => s.epoch.layout |= 1 << 63,
            5 => s.epoch.serial |= 1 << 63,
            6 => s.epoch.root |= 1 << 63,
            7 => s.epoch.input |= 1 << 63,
            8 => s.epoch.caps |= 1 << 63,
            9 => s.epoch.field |= 1 << 63,
            10 => s.policy = Policy::Unknown,
            _ => s.ms -= 2,
        }
        let t = token(&[4; 33]);
        accept(&mut w, s, &format!("{t} "), &t, base, false);
        if case <= 1 {
            n -= 1;
        }
        n += 1; // An intervening barrier synchronizes any changed identity.
        w.event(stamp(n, RU), Event::Barrier);
        n += 1;
        type_at(&mut w, &mut n, 0, &[1; 33], RU, Origin::LineStart);
        let t = "a".repeat(33);
        accept(&mut w, stamp(n, RU), &format!("{t} "), &t, 0, true);
    }
}
#[test]
fn unsupported_layout_cannot_alias_supported_on_first_restart() {
    for (old, new) in [(EN, RU), (RU, EN), (0, EN), (RU | (1 << 63), RU)] {
        let mut w = Window::default();
        w.event(stamp(1, old), Event::Tick);
        let mut n = 2;
        type_at(&mut w, &mut n, 0, &[1], new, Origin::LineStart);
        accept(&mut w, stamp(n, new), "a ", "a", 0, false);
        n += 1;
        type_at(&mut w, &mut n, 0, &[1], new, Origin::LineStart);
        accept(&mut w, stamp(n, new), "a ", "a", 0, true);
    }
}
