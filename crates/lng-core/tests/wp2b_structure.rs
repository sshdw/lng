//! Hand-authored inert examples. No host, shell, callbacks, or eval data.
use lng_core::{
    decide_context, decide_prepared, prepare_context, Action,
    Direction::{ToEn, ToRu},
};

#[test]
fn confirmed_structure_and_ordinary_prose() {
    for (hard, prose) in [
        ("Get-Widget -Name ", "We find the trail "),
        ("find >> report ", "make the bed "),
        ("UPDATE cabinets SET ", "We set the table "),
        ("select shade FrOm ", "Select a nice shade "),
        ("let count: usize ", "Let me finish "),
        ("public function draw ", "The public garden "),
        ("from tools import ", "From here we walk "),
        ("new Box<", "A new idea "),
        ("package example ", "Package the gift "),
        ("count += 2 ", "tea + coffee "),
        ("=2 + 3 ", "We had three drinks "),
        ("config[", "We made a list "),
        ("foo?.", "We went home. "),
        ("[profile.", "A profile picture "),
        ("cfg.rows.", "Today is sunny. "),
        ("@media screen and (", "The media reported "),
        (r"\\host\share\ ", "We enjoy sharing "),
        (r"..\bin\ ", "We put it away "),
        ("www.example.test/ ", "We say hello "),
        ("mailto:person@example.test ", "We left a note "),
        ("person@host: ", "A small host "),
        ("style.css: ", "A style choice "),
        ("дякую ", "Спасибо большое "),
    ] {
        for (token, dir, correction) in [("руддщ", ToEn, "hello"), ("ghbdtn", ToRu, "привет")]
        {
            let d = decide_context(token, dir, hard, 0.0);
            assert_eq!(
                (d.action, d.output.as_str()),
                (Action::Keep, token),
                "{hard:?} {token}: {}",
                d.reason
            );
            assert_eq!(
                decide_prepared(token, dir, &prepare_context(hard), 0.0).reason,
                d.reason
            );
            let d = decide_context(token, dir, prose, 0.0);
            // Exact archived R13 ordinary reference (46 decisions, seven Keeps).
            let expected = if (dir == ToRu
                && matches!(
                    prose,
                    "We set the table "
                        | "Select a nice shade "
                        | "Let me finish "
                        | "From here we walk "
                        | "We went home. "
                        | "Today is sunny. "
                ))
                || (dir == ToEn && prose == "Спасибо большое ")
            {
                token
            } else {
                correction
            };
            assert_eq!(d.output, expected, "{prose:?} {token}: {}", d.reason);
        }
    }
}

#[test]
fn fn_mnemonic_preserves_case_and_suffix() {
    // Owner A6 preserves ordinary standalone fn -> ат and its old personal-policy test.
    assert_eq!(decide_context("fn", ToRu, "", 0.0).output, "ат");
    for token in ["fn", "Fn", "fn!"] {
        let d = decide_context(token, ToRu, "public function draw ", 0.0);
        assert_eq!((d.action, d.output.as_str()), (Action::Keep, token));
    }
}

#[test]
fn accepted_ordinary_literals_only_refine() {
    let en = "I think today will be ";
    let ru = "Я думаю что сегодня будет ";
    for (token, dir, before, output) in [
        ("пфктвут", ToEn, en, "garden"),
        ("сфдчутвфк", ToEn, en, "calendar"),
        ("gjucjlf", ToRu, ru, "погода"),
        ("[jkljyj.", ToRu, ru, "холодно."),
        ("[jkljyj!", ToRu, ru, "холодно!"),
        (";tkfytb.", ToRu, ru, "желание."),
        (";tkfytb!", ToRu, ru, "желание!"),
    ] {
        let raw = decide_context(token, dir, before, 0.0);
        assert_eq!((raw.action, raw.output.as_str()), (Action::Replace, output));
        assert!(raw.features.typo_corrected);
        let prepared = decide_prepared(token, dir, &prepare_context(before), 0.0);
        assert_eq!(
            (prepared.output, prepared.features),
            (raw.output, raw.features)
        );
    }
    assert_eq!(decide_context("[jhij!", ToRu, ru, 0.0).action, Action::Keep);
}
