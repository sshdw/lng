//! Independently chosen ordinary, inert input. No shell, OS, or eval data.
use lng_core::{
    decide_context, decide_prepared, prepare_context,
    Direction::{ToEn, ToRu},
};
fn ordinary(line: &str, ru: &str) {
    for (key, dir, want) in [("руддщ", ToEn, "hello"), ("ghbdtn", ToRu, ru)] {
        let prep = prepare_context(line);
        let d = decide_context(key, dir, line, 0.0);
        assert_eq!(d.output, want, "{line:?} {dir:?} {}", d.reason);
        assert_eq!(decide_prepared(key, dir, &prep, 0.0).output, want);
    }
}
fn hard(line: &str) {
    for (key, dir) in [("руддщ", ToEn), ("ghbdtn", ToRu)] {
        assert_eq!(
            decide_context(key, dir, line, 0.0).output,
            key,
            "{line:?} {dir:?}"
        );
    }
}
#[test]
fn earlier_member_is_not_at_caret() {
    for s in [
        "The U.S. flag is blue ",
        "Notes for today e.g. fruit and bread ",
    ] {
        ordinary(s, "привет");
    }
    hard("cfg.rows.");
}
#[test]
fn arithmetic_needs_live_operand_roles() {
    for s in [
        "- 3 bowls of flour ",
        "We bought 3 - maybe four ",
        "We wrote 2+3 as a joke. Later we said ",
    ] {
        ordinary(s, "привет");
    }
    for s in ["=2 + 3 ", "2 + 3 ", "2+3 ", "(2) * 4 "] {
        hard(s);
    }
}
#[test]
fn hyphenated_modifier_needs_command_evidence() {
    for s in ["new-born calves outside ", "out-of curiosity "] {
        ordinary(s, "привет");
    }
    for s in ["Get-Widget -Name ", "get-widget -Name "] {
        hard(s);
    }
}
#[test]
fn projection_needs_structural_links() {
    ordinary("select a bright shade from the chart ", "ghbdtn");
    for s in [
        "select shade FrOm ",
        "select shade, tint FrOm ",
        "select palette.shade FrOm ",
    ] {
        hard(s);
    }
}

#[test]
fn selected_literal_needs_current_not_prior_and_preserves_suffix_bytes() {
    use lng_core::{context::analyze_context, decide_with_info};
    // Equal overall support, differing only in current-sentence evidence.
    // garnden fails the inherited weak raw-average ceiling (-2.458 > -2.7);
    // погсода passes it (-2.973). Prior alone cannot enable either extension.
    for (token, dir, ctx, prior, weak, fallback) in [
        (
            "пфктвут",
            ToEn,
            "I think today will be ",
            -1.0,
            "garnden",
            "garnden",
        ),
        (
            "gjucjlf",
            ToRu,
            "Я думаю что сегодня будет ",
            1.0,
            "погода",
            "погсода",
        ),
    ] {
        let mut info = analyze_context(ctx);
        info.current_confidence = 0.25;
        info.current_bias = prior * 0.25;
        assert_eq!(decide_with_info(token, dir, &info, prior).output, weak);
        info.current_words = false;
        assert_eq!(decide_with_info(token, dir, &info, prior).output, fallback);
    }
    for rare in ["скорблю", "краб"] {
        assert!(
            lng_core::tables::lexicon(lng_core::Lang::Ru)
                .lookup(rare)
                .unwrap()
                < -6.0
        );
    }
    let ru = "Я думаю что сегодня будет ";
    for (t, want) in [
        ("[jkljyj?", "холодно?"),
        ("[jkljyj!?", "холдоно!?"),
        ("ghvdtn", "привет"),
        ("crjh,k.", "скорблю"),
        ("rhf,", "краб"),
        ("k.,k.", "люблю"),
    ] {
        let actual = decide_context(t, ToRu, ru, 0.0);
        assert_eq!(actual.output, want, "{t}");
        if ["скорблю", "краб", "люблю"].contains(&want) {
            assert!(!actual.features.typo_corrected);
        }
    }
}
