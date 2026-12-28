use lng_core::{window::*, Direction, Session};
#[derive(Default)]
struct Driver {
    w: Window,
    seq: u64,
    t: u64,
    doc: String,
    session: Session,
}
fn epoch(d: Direction) -> Epoch {
    Epoch {
        serial: 1,
        root: 1,
        input: 2,
        layout: if d == Direction::ToRu { 0x409 } else { 0x419 },
        caps: 1,
        field: 1,
    }
}
impl Driver {
    fn stamp(&mut self, d: Direction) -> Stamp {
        self.seq += 1;
        self.t += 1;
        Stamp {
            epoch: epoch(d),
            seq: self.seq,
            ms: self.t,
            policy: Policy::SyntheticEditableNoPersonal,
        }
    }
    fn word(&mut self, t: &str, d: Direction) -> (String, Option<RetroPlan>) {
        let start = self.doc.len();
        let s = self.stamp(d);
        self.w.event(
            s,
            Event::Start {
                byte: start as u64,
                origin: if start == 0 {
                    Origin::LineStart
                } else {
                    Origin::AfterPhysicalSpace
                },
            },
        );
        for ch in t.chars() {
            let s = self.stamp(d);
            self.w.event(
                s,
                Event::Position {
                    before: self.doc.len() as u64,
                    bytes: ch.len_utf8() as u8,
                },
            );
            self.doc.push(ch);
        }
        self.doc.push(' ');
        let s = self.stamp(d);
        let (reason, plan, doc) = self
            .w
            .boundary(
                s,
                Frame {
                    byte_base: 0,
                    snapshot: &self.doc,
                    token: t,
                    direction: d,
                    prior: self.session.prior(),
                },
                |txn| {
                    let r = txn.decision().reason.to_owned();
                    let p = txn.preview().cloned();
                    (r, p, txn.commit())
                },
            )
            .unwrap();
        self.doc = doc;
        let end = self.doc.len() - 1;
        let last = self.doc[..end].rfind(' ').map_or(0, |i| i + 1);
        self.session
            .observe(&self.doc[..last], &self.doc[last..end]);
        (reason, plan)
    }
}
#[test]
fn causal_positive_and_exact_span() {
    for (words, goal, anchor) in [
        ("z yt", "я не ", false),
        ("z b ns", "я и ты ", false),
        ("z yfgbcfk", "я написал ", true),
        ("z b jy", "я и он ", true),
        ("ру лтщцы", "he knows ", true),
    ] {
        let dir = if words.starts_with('р') {
            Direction::ToEn
        } else {
            Direction::ToRu
        };
        let mut a = Driver::default();
        let n = words.split_whitespace().count();
        for (i, t) in words.split_whitespace().enumerate() {
            let (r, p) = a.word(t, dir);
            if i + 1 < n {
                assert_eq!(r, "no_confident_correction");
                assert!(p.is_none());
            } else {
                assert_eq!(
                    r,
                    if anchor {
                        "layout_exact_target"
                    } else {
                        "no_confident_correction"
                    }
                );
                let p = p.unwrap();
                assert_eq!(usize::from(p.count), n);
                assert_eq!(p.old_span_chars, words.chars().count());
                assert_eq!(p.target_dir, dir);
            }
        }
        assert_eq!(a.doc, goal);
    }
}
#[test]
fn cap() {
    assert_eq!(std::mem::size_of::<Window>(), 128);
    assert!(!std::mem::needs_drop::<Window>());
}
#[test]
fn reverse_joint_and_anchor_real_prefixes() {
    for (prefix, words, goal, branch) in [
        ("tv tv tv", "ща гы", "of us", "no_confident_correction"),
        (
            "tv tv tv",
            "ру ру лтщцы",
            "he he knows",
            "layout_exact_target",
        ),
        (
            "day день house дом forest лес garden сад bridge мост озеро lake",
            "ща ща гы",
            "of of us",
            "no_confident_correction",
        ),
    ] {
        let mut a = Driver::default();
        for t in prefix.split_whitespace() {
            a.word(t, Direction::ToEn);
        }
        let before = a.doc.clone();
        let n = words.split_whitespace().count();
        for (i, t) in words.split_whitespace().enumerate() {
            let (r, p) = a.word(t, Direction::ToEn);
            if i + 1 < n {
                assert_eq!(r, "no_confident_correction", "{prefix}/{words}/{t}");
                assert!(p.is_none());
            } else {
                assert_eq!(r, branch);
                let p = p.expect(words);
                assert_eq!(p.old_span_chars, words.chars().count());
                assert_eq!(p.count as usize, n);
                assert_eq!(p.replacement_span, goal);
            }
        }
        assert_eq!(a.doc, format!("{before}{goal} "));
    }
}
#[test]
fn vetoes_do_not_bridge_and_unrelated_anchor_stays_single() {
    for (prefix, words) in [
        ("sudo", "z yt"),
        ("Yesterday we read", "z yt"),
        ("", "z z"),
        ("", "z. b"),
        ("", "z git yt"),
        ("", "z ASCII yt"),
        ("", "z 😂 yt"),
        ("", "z е\u{301} yt"),
    ] {
        let mut a = Driver::default();
        for p in prefix.split_whitespace() {
            a.word(p, Direction::ToRu);
        }
        for t in words.split_whitespace() {
            let (_, plan) = a.word(t, Direction::ToRu);
            assert!(plan.is_none(), "{prefix}/{words}/{t}");
        }
    }
}
