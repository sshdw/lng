//! Inert caret prefixes; no SQL is executed.
use lng_core::{
    decide_context, decide_prepared, prepare_context,
    Direction::{ToEn, ToRu},
};

fn check(line: &str, hard: bool) {
    for (token, dir) in [("руддщ", ToEn), ("ghbdtn", ToRu)] {
        for d in [
            decide_context(token, dir, line, 0.0),
            decide_prepared(token, dir, &prepare_context(line), 0.0),
        ] {
            if hard {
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
fn select_continuation_slots() {
    for s in [
        "select shade from palettes as p join pigments as g on ",
        "select shade, tint from palettes order by ",
        "Select p.shade from paints p jOiN hues h On h.shade ",
        "select shade from paints join hues on p.shade = h.shade join bands b on ",
        "select shade from paints join hues on p.shade=h.shade where ",
        "select shade from paints where shade > 2 group by ",
        "select shade from paints group by shade,tint having ",
        "select shade from paints having weight > 3 order by ",
        "select shade from paints order by shade, tint + ",
        "select shade from paints order by shade limit ",
        "select shade from paints limit 8 union ",
        "select shade from paints group ",
        "select shade from paints order ",
        "select shade from paints join ",
        "select shade from paints join hues as ",
        "select shade from paints join hues on h.tint > ",
        "select shade from paints group by p.shade, p.tint having rank ",
        "select shade from paints where h.tint <= 12 ",
        "select shade from paints order by p.tint limit 12 ",
        "update paints as p set ",
        "delete from paints ",
        "insert into paints values ",
        "create table paints ",
        "alter table paints ",
        "drop table paints ",
        "select shade from paints union select ",
        "select shade from paints union select tint, ",
        "select shade from paints union select tint from inks order by ",
    ] {
        check(s, true);
    }
}

#[test]
fn spent_or_incompatible_role_is_not_a_clause() {
    for s in [
        "select shade from paints on ",
        "select shade from paints where order by ",
        "select shade from paints order where ",
        "select shade from paints order by shade where ",
        "select shade from paints limit eight ",
        "select shade from paints group by shade group by ",
        "select shade from paints order by shade; later we said ",
        "select shade from paints join hues on h.tint. Later we said ",
        "select shade from paints order by shade before we go ",
        "Select fruit from the basket before we go ",
        "select shade from paints union today we said ",
        "select shade from paints union select where ",
        "select shade from paints group by shade, order by ",
        "select shade from paints join hues as on ",
        "select shade from paints values ",
        "select shade from paints where shade + order by ",
    ] {
        check(s, false);
    }
}
