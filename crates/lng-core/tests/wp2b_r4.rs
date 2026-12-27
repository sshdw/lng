//! Ordinary public-language examples, not evaluation rows.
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
                assert_eq!(d.output, token, "{line:?} {dir:?}");
            } else if dir == ToEn {
                assert_eq!(d.output, "hello", "{line:?} {}", d.reason);
            } else {
                let want = if line.contains(". Later ") {
                    "привет"
                } else {
                    token
                };
                assert_eq!(d.output, want, "{line:?} {}", d.reason);
                assert_ne!(d.reason, "guard_sql_context", "{line:?}");
                assert_ne!(d.reason, "guard_context_structure", "{line:?}");
            }
        }
    }
}
#[test]
fn linked_projections_and_explicit_aliases_ignore_keyword_case() {
    for s in [
        "Update crates AS inventory sEt ",
        "Select shade, tint from ",
        "Select shade as tint from ",
        "sElEcT shade, tint from ",
        "select shade FrOm ",
        "update crates sEt ",
    ] {
        check(s, true);
    }
    for s in [
        "Select apples from the basket ",
        "Update inventory set aside ",
        "Select a nice shade ",
    ] {
        check(s, false);
    }
}
#[test]
fn select_relation_cannot_claim_an_unrelated_suffix() {
    for s in [
        "select apples from the basket before we go ",
        "select apples from the basket. Later we said ",
        "select shade, tint from palettes as p. Later we said ",
    ] {
        check(s, false);
    }
    for s in [
        "select shade, tint from ",
        "select shade from palettes ",
        "select shade, tint from palettes as p ",
        "Select shade from palettes AS p join pigments AS g where g.tint ",
    ] {
        check(s, true);
    }
}
#[test]
fn modifier_declaration_must_still_be_active() {
    for s in [
        "final class begins after lunch ",
        "private class starts tomorrow ",
        "public class begins at noon. Later we said ",
        "public function starts after tea ",
    ] {
        check(s, false);
    }
    for s in [
        "public class Garden ",
        "public function draw ",
        "async function render ",
    ] {
        check(s, true);
    }
}
