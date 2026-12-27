use lng_core::{
    decide_context, decide_prepared, prepare_context,
    Direction::{ToEn, ToRu},
};

#[test]
fn prose_update() {
    prose(&[
        "update the recipe notes and set aside a bowl ",
        "update our plans before we set off ",
    ]);
}
#[test]
fn terminal_initials() {
    prose(&["The next stop is the U.K. ", "The shop closes at six p.m. "]);
}
fn prose(lines: &[&str]) {
    for &line in lines {
        for (token, dir, want) in [("руддщ", ToEn, "hello"), ("ghbdtn", ToRu, "ghbdtn")] {
            for d in [
                decide_context(token, dir, line, 0.0),
                decide_prepared(token, dir, &prepare_context(line), 0.0),
            ] {
                assert_eq!(d.output, want, "{line:?} {dir:?} {}", d.reason);
            }
        }
    }
}
#[test]
fn real_relation_and_live_member_stay_guarded() {
    for line in [
        "update crates sEt ",
        "update crates AS inventory sEt ",
        "cfg.rows.",
        "cfg.rows. ",
        "x.y. ",
        "let x = cfg.rows. ",
    ] {
        for (t, d) in [("руддщ", ToEn), ("ghbdtn", ToRu)] {
            assert_eq!(decide_context(t, d, line, 0.0).output, t, "{line} {d:?}");
        }
    }
}
