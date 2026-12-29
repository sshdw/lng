use super::*;
use crate::{execute, stream};
fn v(s: &str, at: usize) -> View {
    View {
        text: s.to_owned(),
        lo: at,
        hi: at,
        field_start: true,
        field_end: true,
    }
}
fn a(s: &str, n: usize) -> Actor {
    Actor::new(v(s, n), Layout::Us, true)
}
fn word(a: &mut Actor, keys: &str) {
    for k in keys.bytes() {
        assert!(a.stroke(&format!("Key{}", k as char), false).is_none());
    }
}
fn space(a: &mut Actor) -> Outcome {
    a.stroke("Space", false).unwrap()
}
fn inert(o: &Outcome) {
    assert_eq!((o.callbacks, o.observations, o.retro), (0, 0, 0));
    assert!(o.edits.is_none() && o.decision.is_empty() && o.candidates.is_empty());
    assert_eq!(o.prior, o.next_prior);
    assert_eq!(o.post_key, o.after);
}
#[test]
fn identical_post_bytes_different_provenance_and_no_inferred_terminal_commit() {
    let mut good = a("echo", 4);
    inert(&space(&mut good));
    word(&mut good, "GHBDTN");
    let ok = space(&mut good);
    let mut bad = a("echo ", 5);
    word(&mut bad, "GHBDTN");
    let no = space(&mut bad);
    assert_eq!(ok.pre, no.pre);
    assert_eq!(ok.post_key, no.post_key);
    assert_eq!(ok.typed, Some((5, 11)));
    assert_eq!(ok.anchor, Anchor::Space);
    assert_eq!(ok.callbacks, 1);
    assert_eq!(no.anchor, Anchor::Unknown);
    inert(&no);
    let x = execute("K2\tUS\t1\t1\t0\t0\t\tk:KeyW:0", true, true).unwrap();
    assert_eq!(x.len(), 1);
    assert!(x[0].contains("w"));
}
#[test]
fn layout_glyph_is_not_tag_plus_arbitrary_text() {
    assert_eq!(glyph(Layout::Us, "KeyP", false), Some('p'));
    assert_eq!(glyph(Layout::Ru, "KeyP", true), Some('З'));
    assert_eq!(glyph(Layout::Ru, "Digit3", true), Some('№'));
    assert_eq!(glyph(Layout::Us, "Quote", true), Some('"'));
    assert_eq!(glyph(Layout::Ru, "Space", true), None);
    assert_eq!(glyph(Layout::Us, "ф", false), None);
    let mut m = a("", 0);
    assert!(m.down("U0430", false).is_none());
    word(&mut m, "Q");
    assert!(m.stroke("Space", false).is_none());
    assert_eq!(m.view.text, "");
    assert!(execute("\tE:d184", true, true).is_err());
}
#[test]
fn right_geometry_uses_precommit_and_preserves_neighbors() {
    for (suffix, end, edge, admit) in [
        (" шалфей", false, Edge::VerifiedCompleted, true),
        ("ж", true, Edge::Partial, false),
        ("", false, Edge::Unknown, false),
        ("!", true, Edge::Unknown, false),
        ("́", true, Edge::Unknown, false),
        (" ", true, Edge::Unknown, false),
    ] {
        let mut view = v(suffix, 0);
        view.field_end = end;
        let mut x = Actor::new(view, Layout::Ru, true);
        x.stroke("KeyA", true);
        x.stroke("KeyB", false);
        let o = space(&mut x);
        assert_eq!(o.edge, edge);
        assert_eq!(o.anchor, Anchor::Start);
        assert_eq!(o.typed, Some((0, 4)));
        assert_eq!(o.pre.text, format!("Фи{suffix}"));
        assert_eq!(&o.after.text[o.after.lo..], suffix);
        if admit {
            assert_eq!((o.callbacks, o.observations), (1, 1));
        } else {
            inert(&o);
        }
    }
    let mut view = v("", 0);
    view.field_start = false;
    let mut x = Actor::new(view, Layout::Us, true);
    word(&mut x, "GO");
    let o = space(&mut x);
    assert_eq!(o.anchor, Anchor::Unknown);
    inert(&o);
}
#[test]
fn abandoned_duplicate_foreign_nonkey_and_forged_receipts_fail_closed() {
    for mode in 0..9 {
        let mut x = a("", 0);
        word(&mut x, "GHBDTN");
        let p = x.down("Space", false).unwrap();
        let valid = x.view.insert(' ');
        let mut post = valid.clone();
        let mut other = a("", 0);
        word(&mut other, "GHBDTN");
        let foreign = other.down("Space", false).unwrap();
        match mode {
            0 => {
                x.invalidate();
            }
            1 => {
                x.focus(false);
                x.focus(true);
                x.select_layout(Some(Layout::Us));
            }
            2 => {
                x.external(x.view.clone());
            }
            3 => {
                post.lo = 0;
            }
            4 => {
                post.text.push('z');
            }
            5 => {
                post.field_end = false;
            }
            6 | 7 => {}
            8 => {
                let ok = x.ack(&p, post.clone(), true).unwrap();
                assert_eq!(ok.callbacks, 1);
            }
            _ => unreachable!(),
        }
        let original = x.view.clone();
        assert!(x
            .ack(if mode == 6 { &foreign } else { &p }, post, mode != 7)
            .is_none());
        assert_eq!(original, x.view);
        assert!(x.pending.is_none());
        assert!(x.stroke("Space", false).is_none());
    }
}
#[test]
fn moving_paste_ime_idle_selection_and_layout_do_not_restore_space() {
    for mode in 0..8 {
        let mut x = a("k", 1);
        space(&mut x);
        match mode {
            0 => x.external(v("k ", 2)),
            1 => {
                x.ime(true);
                x.ime(false);
            }
            2 => x.invalidate(),
            3 => {
                x.external(v("k ", 0));
                x.external(v("k ", 2));
            }
            4 => {
                x.focus(false);
                x.focus(true);
                x.select_layout(Some(Layout::Us));
            }
            5 => {
                x.select_layout(Some(Layout::Ru));
                x.select_layout(Some(Layout::Us));
            }
            6 => {
                x.uncertain();
                x.external(v("k ", 2));
            }
            7 => {
                x.external(View {
                    hi: 2,
                    ..v("k ", 1)
                });
                assert!(x.down("KeyA", false).is_none());
                x.external(v("k ", 2));
            }
            _ => unreachable!(),
        }
        if matches!(mode, 1 | 4) {
            assert_eq!(x.status(), "unknown_editor");
            assert!(x.stroke("Space", false).is_none());
            x.external(v("k ", 2));
        }
        word(&mut x, "GHBDTN");
        let o = space(&mut x);
        assert_eq!(o.reason, "unknown_anchor");
        inert(&o);
    }
}
#[test]
fn exact_transaction_feedback_and_independent_branch_state() {
    let mut x = a("", 0);
    word(&mut x, "GHBDTN");
    let o = space(&mut x);
    assert_eq!(o.edits, Some((0, 6, "привет".to_owned())));
    assert_eq!(o.post_key.text, "ghbdtn ");
    assert_eq!(o.after, v("привет ", 13));
    assert_eq!(o.callbacks, 1);
    assert_eq!(o.observations, 1);
    assert!(!o.decision.is_empty());
    word(&mut x, "NOW");
    let second = space(&mut x);
    assert_eq!(second.pre.text, "привет now");
    assert_eq!(second.typed, Some((13, 16)));
    assert_eq!(second.prior, o.next_prior);
    let mut independent = a("ghbdtn ", 7);
    word(&mut independent, "NOW");
    let alt = space(&mut independent);
    inert(&alt);
    assert_ne!(second.pre.text, alt.pre.text);
}
#[test]
fn partial_after_real_space_and_guard_do_not_grant_edits() {
    let mut x = a("lampZ", 4);
    space(&mut x);
    word(&mut x, "GHBDTN");
    let o = space(&mut x);
    assert_eq!((o.anchor, o.edge), (Anchor::Space, Edge::Partial));
    inert(&o);
    let mut x = a("password:", 9);
    space(&mut x);
    word(&mut x, "GHBDTN");
    let o = space(&mut x);
    assert_eq!(o.reason, "admitted");
    assert_eq!(o.callbacks, 1);
    assert!(
        !o.replace && o.edits.is_none() && o.retro == 0,
        "{}",
        o.decision
    );
}
#[test]
fn framing_and_causal_prefix_independent_of_labels_order_future() {
    let s = "K2\tUS\t1\t1\t0\t0\t\tk:KeyW:0\tk:Space:0";
    let extra = format!("{s}\tk:KeyQ:1\tk:Space:0");
    let standalone = execute(s, true, true).unwrap();
    assert_eq!(standalone[0], execute(&extra, true, true).unwrap()[0]);
    assert!(execute(&(s.to_owned() + "\tgold:word"), true, true).is_err());
    assert!(execute(&(s.to_owned() + "\tk:й:0"), true, true).is_err());
    let alt = "K2\tRU\t1\t1\t0\t0\t\tk:KeyA:1\tk:Space:0";
    let run = |b: &[u8]| {
        let mut out = vec![];
        stream(b, &mut out, true, true).map(|_| String::from_utf8(out).unwrap())
    };
    assert_eq!(
        run(format!("{s}\r\n{alt}\n").as_bytes()).unwrap(),
        run(s.as_bytes()).unwrap() + &run(alt.as_bytes()).unwrap()
    );
    assert_eq!(
        run(format!("{alt}\n{s}").as_bytes()).unwrap(),
        run(alt.as_bytes()).unwrap() + &run(s.as_bytes()).unwrap()
    );
    for bad in [
        format!("{s}\r"),
        format!("\u{feff}{s}"),
        format!("{s}\u{2028}{s}"),
        "\n".into(),
    ] {
        assert!(run(bad.as_bytes()).is_err());
    }
    assert!(run(&[0xff, 10]).is_err());
}
#[test]
fn genuine_retro_and_identical_bytes_after_external_edit_diverge_only_in_authorized_span() {
    let mut uninterrupted = a("", 0);
    word(&mut uninterrupted, "R");
    let first = space(&mut uninterrupted);
    assert!(first.edits.is_none());
    word(&mut uninterrupted, "VJCNE");
    let retro = space(&mut uninterrupted);
    assert_eq!(retro.typed, Some((2, 7)));
    assert_eq!(retro.retro, 2);
    assert_eq!(retro.edits, Some((0, 7, "к мосту".into())));
    assert_eq!(retro.after, v("к мосту ", 14));
    let mut reset = a("", 0);
    word(&mut reset, "R");
    space(&mut reset);
    reset.external(v("r", 1));
    let empty = space(&mut reset);
    inert(&empty);
    word(&mut reset, "VJCNE");
    let direct = space(&mut reset);
    assert_eq!(retro.pre, direct.pre);
    assert_eq!(retro.post_key, direct.post_key);
    assert_eq!(direct.retro, 0);
    assert_eq!(direct.edits, Some((2, 7, "мосту".into())));
    assert_eq!(direct.after, v("r мосту ", 13));
}
#[test]
fn wire_receipt_has_a_single_explicit_older_dispatch_identity() {
    let base = "K2\tUS\t1\t1\t0\t0\t\tk:KeyA:0\td:Space:0";
    let yes = execute(&format!("{base}\tack:1"), true, true).unwrap();
    assert!(yes[0].starts_with("B2\t2\t"));
    assert!(yes[0].contains("\tadmitted\t"));
    for suffix in [
        "ack:0",
        "idle\tack:1",
        "reject:1\td:Space:0\tack:1",
        "focus-out\tfocus-in\tlayout:US\td:Space:0\tack:1",
    ] {
        let negative = execute(&format!("{base}\t{suffix}"), true, true).unwrap();
        assert!(!negative.iter().any(|r| r.starts_with("B2")));
        assert!(negative.last().unwrap().ends_with("unknown_editor"));
    }
    assert!(execute(&format!("{base}\tack"), true, true).is_err());
    let duplicate = execute(&format!("{base}\tack:1\tack:1"), true, true).unwrap();
    assert_eq!(duplicate.iter().filter(|r| r.starts_with("B2")).count(), 1);
}
#[test]
fn no_extra_opportunity_on_long_or_punctuation_fragments() {
    let mut x = a("", 0);
    word(&mut x, &"A".repeat(34));
    inert(&space(&mut x));
    word(&mut x, "AB");
    x.stroke("Quote", false);
    word(&mut x, "CD");
    let o = space(&mut x);
    assert_eq!(o.anchor, Anchor::Unknown);
    inert(&o);
}

// The acceptance arms use the very same physical keys, not a supplied prediction.
// The fresh EOF and fresh interior differ only in the newly certified successor.
fn reset_script(prefix: &[&str], successor: Option<&str>) -> Vec<String> {
    let mut row = "K2\tUS\t1\t1\t0\t0\t".to_owned();
    for event in prefix {
        row.push('\t');
        row.push_str(event);
    }
    if let Some(s) = successor {
        row.push_str(&format!("\tview:1:1:0:0:{s}"));
    }
    row.push_str("\tlayout:US\tk:KeyG:0\tk:KeyJ:0\tk:KeyR:0\tk:KeyF:0\tk:Space:0");
    execute(&row, true, true).unwrap()
}
fn triple(prefix: &[&str]) {
    let unknown = reset_script(prefix, None);
    assert!(unknown.iter().all(|s| !s.starts_with("B2\t")), "{prefix:?}");
    assert!(unknown.last().unwrap().ends_with("\tunknown_editor"));
    let good = reset_script(prefix, Some(""));
    let interior = reset_script(prefix, Some("Z"));
    let find = |ss: Vec<String>| {
        let bb: Vec<_> = ss.iter().filter(|r| r.starts_with("B2\t")).collect();
        assert_eq!(bb.len(), 1);
        bb[0].split('\t').map(str::to_owned).collect::<Vec<_>>()
    };
    let g = find(good);
    let i = find(interior);
    assert_eq!(&g[4..7], &["Start", "VerifiedCompleted", "admitted"]);
    assert_eq!(&g[17..19], &["1", "1"]);
    assert_eq!(&g[22..27], &["1", "0", "0", "4", "пока"]);
    assert_eq!(&i[4..7], &["Start", "Partial", "right_not_complete"]);
    assert_eq!(&i[17..20], &["0", "0", ""]);
    assert_eq!(&i[22..28], &["0", "0", "", "", "", ""]);
    assert_eq!(i[14], "gjrf Z");
}
#[test]
fn unresolved_dispatch_cannot_be_erased_by_a_barrier() {
    for events in [
        &["idle"][..],
        &["mouse"],
        &["focus-out", "focus-in"],
        &["ime-on", "ime-off"],
        &["layout:RU"],
        &["layout:US"],
        &["layout:other"],
        &["k:KeyY:0"],
        &["d:KeyY:0"],
        &["unknown"],
        &["repeat"],
        &["shortcut"],
        &["dead"],
        &["injected"],
        &["ack:99"],
        &["reject:99"],
    ] {
        let mut seq = vec!["d:KeyA:0"];
        seq.extend_from_slice(events);
        triple(&seq);
    }
    for extra in ["", "\tlayout:US"] {
        let rows = execute(
            &format!("K2\tUS\t1\t1\t0\t0\t\td:KeyA:0\tidle{extra}\tk:Space:0\tk:KeyG:0\tk:Space:0"),
            true,
            true,
        )
        .unwrap();
        assert!(!rows.iter().any(|s| s.starts_with("B2\t")));
    }
}
#[test]
fn movement_or_composition_needs_a_current_snapshot_even_without_a_dispatch() {
    for ev in [
        &["mouse"][..],
        &["focus-out", "focus-in"],
        &["ime-on", "ime-off"],
        &["focus-out", "view:1:1:0:0:", "focus-in"],
        &["ime-on", "view:1:1:0:0:", "ime-off"],
    ] {
        triple(ev);
    }
}
#[test]
fn pure_idle_layout_and_matched_rejection_do_not_poison_a_known_editor() {
    for ev in [
        &["idle"][..],
        &["layout:RU"],
        &["layout:other"],
        &["d:KeyA:0", "reject:0"],
        &["d:KeyA:0", "field:1:1:0:0:"],
        &["mouse", "caret:1:1:0:0:"],
    ] {
        let rr = reset_script(ev, None);
        assert!(
            rr.iter()
                .any(|s| s.contains("\tVerifiedCompleted\tadmitted\t")
                    && s.split('\t').nth(26) == Some("пока")),
            "{ev:?}"
        );
    }
    let mut known = a("", 0);
    known.invalidate();
    inert(&space(&mut known));
    word(&mut known, "GJRF");
    let direct = space(&mut known);
    assert_eq!(direct.anchor, Anchor::Space);
    assert_eq!(direct.edits, Some((1, 5, "пока".into())));
}
#[test]
fn only_the_current_live_dispatch_may_be_rejected_not_late_duplicate_or_aba() {
    for bad in [
        &["d:KeyA:0", "idle", "reject:0"][..],
        &["d:KeyA:0", "idle", "ack:0"],
        &["d:KeyA:0", "reject:0", "reject:0"],
        &["d:KeyA:0", "ack:0", "reject:0"],
        &["d:KeyA:0", "view:1:1:0:0:", "d:KeyA:0", "reject:0"],
        &["d:KeyA:0", "view:1:1:0:0:", "d:KeyA:0", "ack:0"],
    ] {
        triple(bad);
    }
}
