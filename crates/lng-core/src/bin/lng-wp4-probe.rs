//! Observed input only: each line resets the actor; hex(initial document), then
//! layout:hex(word) pairs. The driver itself types scalars and an explicit Space.
//! No candidate, goal, label, permission override or intention accepted.
use lng_core::{
    boundary::BoundaryEvidence as Evidence,
    window::{Epoch, Event, Frame, Origin, Policy, Stamp, Window},
    wp4_trace, Action, Direction, Session,
};
use std::io::{self, BufRead, Write};
fn dec(s: &str) -> String {
    assert!(s.len().is_multiple_of(2));
    String::from_utf8(
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect(),
    )
    .unwrap()
}
fn hex(s: &str) -> String {
    let mut v = String::with_capacity(2 * s.len());
    for b in s.bytes() {
        use std::fmt::Write;
        write!(&mut v, "{b:02x}").unwrap();
    }
    v
}
#[derive(Clone, Copy, PartialEq)]
struct Target {
    field: u64,
    caret: usize,
    selection: usize,
    right_known: bool,
}
fn classify(
    pre: &str,
    post: &str,
    before: Target,
    after: Target,
    key: char,
    start: usize,
    word: &str,
) -> Evidence {
    if !before.right_known
        || !after.right_known
        || before.field != after.field
        || before.caret != before.selection
        || after.caret != after.selection
        || key != ' '
        || after.caret != before.caret + 1
        || word.is_empty()
        || word.chars().any(char::is_whitespace)
    {
        return Evidence::Unknown;
    }
    let Some((left, right)) = pre.split_at_checked(before.caret) else {
        return Evidence::Unknown;
    };
    if right.chars().next().is_some_and(|c| !c.is_whitespace()) {
        return Evidence::Partial;
    }
    if left.get(start..) != Some(word)
        || !(start == 0 || left.get(..start).is_some_and(|s| s.ends_with(' ')))
        || post.get(..before.caret) != Some(left)
        || post.get(before.caret..after.caret) != Some(" ")
        || post.get(after.caret..) != Some(right)
    {
        return Evidence::Unknown;
    }
    Evidence::VerifiedCompleted
}
fn run(line: &str, capture: bool) -> Vec<String> {
    run_mode(line, capture, false).0
}
fn run_mode(line: &str, capture: bool, audit: bool) -> (Vec<String>, Vec<u128>) {
    let mut times = Vec::new();
    let mut it = line.split('\t');
    let mut doc = dec(it.next().unwrap());
    let mut window = Window::default();
    let mut ses = Session::default();
    let mut seq = 0;
    let mut last = 0;
    let mut serial = 1;
    let mut results = vec![];
    for unit in it {
        let (ds, word) = unit.split_once(':').unwrap();
        let dir = match ds {
            "E" => Direction::ToRu,
            "R" => Direction::ToEn,
            _ => panic!("unknown layout"),
        };
        let layout = if dir == Direction::ToRu { 0x409 } else { 0x419 };
        let tok = dec(word);
        assert!(
            !tok.is_empty() && tok.chars().count() <= 33 && !tok.chars().any(char::is_whitespace)
        );
        if last != 0 && last != layout {
            serial += 1;
            ses = Session::default();
        }
        let epoch = Epoch {
            serial,
            root: 1,
            input: 1,
            caps: 1,
            field: 1,
            layout,
        };
        let mut stamp = || {
            seq += 1;
            Stamp {
                epoch,
                seq,
                ms: seq * 2,
                policy: Policy::SyntheticEditableNoPersonal,
            }
        };
        if last != 0 && last != layout {
            window.event(stamp(), Event::Barrier)
        }
        last = layout;
        let tm = std::time::Instant::now();
        let start = doc.len();
        let left = doc.clone();
        assert!(left.is_empty() || left.ends_with(' '));
        window.event(
            stamp(),
            Event::Start {
                byte: start as u64,
                origin: if start == 0 {
                    Origin::LineStart
                } else {
                    Origin::AfterPhysicalSpace
                },
            },
        );
        for ch in tok.chars() {
            let before = doc.len();
            doc.push(ch);
            window.event(
                stamp(),
                Event::Position {
                    before: before as u64,
                    bytes: ch.len_utf8() as u8,
                },
            );
        }
        let pre = doc.clone();
        let before = Target {
            field: epoch.field,
            caret: doc.len(),
            selection: doc.len(),
            right_known: true,
        };
        doc.insert(before.caret, ' ');
        let after = Target {
            caret: before.caret + 1,
            selection: before.caret + 1,
            ..before
        };
        let ev = classify(&pre, &doc, before, after, ' ', start, &tok);
        let prior = ses.prior();
        let mut step = || {
            window.boundary_checked(
                ev,
                stamp(),
                Frame {
                    byte_base: 0,
                    snapshot: &doc,
                    token: &tok,
                    direction: dir,
                    prior,
                },
                |tx| {
                    let d = tx.decision();
                    let direct = d.output.clone();
                    let replace = d.action == Action::Replace;
                    let guarded = matches!(
                        d.reason,
                        "kazakh_guard" | "protected_identifier" | "identifier_structure"
                    ) || d.reason.starts_with("guard_");
                    let retro = tx
                        .preview()
                        .map(|p| (p.count, p.replacement_span.clone(), p.old_span_chars));
                    (
                        direct,
                        replace,
                        guarded,
                        retro,
                        if audit {
                            format!("{d:?}")
                        } else {
                            String::new()
                        },
                        tx.commit(),
                    )
                },
            )
        };
        let (out, seen) = if capture {
            wp4_trace::capture(step)
        } else {
            (step(), vec![])
        };
        let (direct, replace, guarded, retro, details, next) =
            out.expect("independently verified frame rejected");
        let (cnt, span, old) = retro.unwrap_or_default();
        let body = next.strip_suffix(' ').unwrap();
        let split = body.rfind(' ').map_or(0, |p| p + 1);
        ses.observe_checked(ev, &body[..split], &body[split..]);
        doc = next;
        times.push(tm.elapsed().as_nanos());
        if audit {
            results.push(format!(
                "{}:{}:{}:{}:{}:{}",
                hex(&details),
                cnt,
                old,
                hex(&span),
                hex(&doc),
                ses.prior().to_bits()
            ));
            continue;
        }
        let mut candidates = Vec::new();
        for c in seen {
            assert!(
                c.src_score.is_finite()
                    && c.literal_score.is_finite()
                    && c.candidate_score.is_finite()
                    && c.support.is_finite()
            );
            let s = hex(&c.text);
            if !candidates.contains(&s) {
                candidates.push(s)
            }
        }
        results.push(format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            hex(&left),
            hex(&tok),
            if replace { 1 } else { 0 },
            hex(&direct),
            guarded as u8,
            cnt,
            hex(&span),
            old,
            candidates.join(","),
            prior.to_bits()
        ));
    }
    (results, times)
}
fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    assert!(matches!(
        mode.as_str(),
        "" | "--audit-actor-on" | "--audit-actor-off"
    ));
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut times = vec![];
    for l in io::stdin().lock().lines() {
        let l = l.unwrap();
        if mode.is_empty() {
            for r in run(&l, true) {
                writeln!(out, "{r}").unwrap();
            }
        } else {
            let (v, t) = run_mode(&l, mode == "--audit-actor-on", true);
            times.extend(t);
            for r in v {
                writeln!(out, "{r}").unwrap();
            }
        }
    }
    if !times.is_empty() {
        times.sort_unstable();
        eprintln!(
            "{} {} {} {}",
            times.len(),
            times[times.len() / 2],
            times[(95 * times.len()).div_ceil(100) - 1],
            times[(99 * times.len()).div_ceil(100) - 1]
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_is_observational_and_absent_across_independent_actors() {
        let x = format!(
            "{}\tE:{}\tE:{}\tR:{}",
            hex(""),
            hex("foo"),
            hex("world"),
            hex("\u{43c}\u{438}\u{440}")
        );
        let a = run(&x, true);
        let b = run(&x, false);
        assert_eq!(a.len(), 3);
        let mut n = 0;
        for (x, y) in a.iter().zip(b.iter()) {
            let mut v: Vec<_> = x.split('\t').collect();
            let mut w: Vec<_> = y.split('\t').collect();
            n += usize::from(!v.remove(8).is_empty());
            w.remove(8);
            assert_eq!(v, w);
        }
        assert!(n > 0);
        assert_eq!(a, run(&x, true));
    }
    #[test]
    fn editor_authority_is_not_derived_from_label_or_empty_suffix() {
        let b = Target {
            field: 1,
            caret: 3,
            selection: 3,
            right_known: true,
        };
        let a = Target {
            caret: 4,
            selection: 4,
            ..b
        };
        assert_eq!(
            classify("cat", "cat ", b, a, ' ', 0, "cat"),
            Evidence::VerifiedCompleted
        );
        assert_eq!(
            classify("cats", "cat s", b, a, ' ', 0, "cat"),
            Evidence::Partial
        );
        assert_eq!(
            classify(
                "cat",
                "cat ",
                Target {
                    right_known: false,
                    ..b
                },
                a,
                ' ',
                0,
                "cat"
            ),
            Evidence::Unknown
        );
        assert_eq!(
            classify("cat", "cat ", b, Target { field: 2, ..a }, ' ', 0, "cat"),
            Evidence::Unknown
        );
        assert_eq!(
            classify("cat", "cat ", b, a, 'x', 0, "cat"),
            Evidence::Unknown
        );
    }
}
