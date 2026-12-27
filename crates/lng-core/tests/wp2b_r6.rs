//! Inert text seen by the layout engine. No statements are executed.
use lng_core::{
    decide_context, decide_prepared, prepare_context,
    Direction::{ToEn, ToRu},
};

fn check(line: &str, active: bool) {
    let p = prepare_context(line);
    for (token, dir) in [
        ("\u{440}\u{443}\u{434}\u{434}\u{449}", ToEn),
        ("ghbdtn", ToRu),
    ] {
        for d in [
            decide_context(token, dir, line, 0.0),
            decide_prepared(token, dir, &p, 0.0),
        ] {
            if active {
                assert_eq!(d.output, token, "{line:?} {dir:?}: {}", d.reason);
            } else {
                assert_ne!(d.reason, "guard_sql_context", "{line:?} {dir:?}");
                if dir == ToEn {
                    assert_eq!(d.output, "hello", "{line:?}: {}", d.reason);
                }
            }
        }
    }
}

#[test]
fn repeated_compound_projection_and_transition_slots() {
    let edges = [
        "",
        " join panels on panels.width = boards.width",
        " where width > 4",
        " group by width",
        " having width > 4",
        " order by width",
        " limit 4",
    ];
    for edge in edges {
        for arm in ["1", "width from panels", "p.width, 2", "width + 2 as total"] {
            for next in [
                "union ",
                "UnIoN SeLeCt ",
                "union select 2 union select width from inks order by ",
            ] {
                check(
                    &format!("select width from boards{edge} union select {arm} {next}"),
                    true,
                );
            }
        }
    }
}

#[test]
fn incomplete_retired_and_uncorroborated_projections() {
    for line in [
        "select width from boards union select union select ",
        "select width from boards union select width, union select ",
        "select width from boards union select width + union select ",
        "select width from boards union select width as union select ",
        "select width from boards union select 1 union where ",
        "select width from boards union select 1 where ",
        "select width from boards union select 1 union select 2 later we said ",
        "select width from boards union select 1; later we said ",
        "select a union representative before lunch ",
        "Select fabric from the basket before we go ",
        "select width union select ",
    ] {
        check(line, false);
    }
}
