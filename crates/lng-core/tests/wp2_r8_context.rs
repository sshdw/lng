//! Synthetic context contracts; no user text or model/evaluation data.
use lng_core::{
    context::analyze_context,
    decide_context, decide_context_personal, decide_prefix_personal, decide_with_info, Action,
    Direction::{ToEn, ToRu},
};
use std::cell::Cell;
const TOKENS: [&str; 3] = ["руддщ", "ощгкфтд", "ghbdtn"];
fn same(a: &lng_core::Decision, b: &lng_core::Decision, ctx: &str) {
    assert_eq!(
        (
            &a.output,
            a.action,
            a.trigger,
            a.reason,
            a.confidence.to_bits(),
            &a.features
        ),
        (
            &b.output,
            b.action,
            b.trigger,
            b.reason,
            b.confidence.to_bits(),
            &b.features
        ),
        "{ctx:?}"
    );
}
fn check(ctx: &str, expected: [Option<&str>; 3], legacy: bool) {
    let info = analyze_context(ctx);
    let prepared = lng_core::prepare_context(ctx);
    for (i, token) in TOKENS.iter().copied().enumerate() {
        let dir = if i == 2 { ToRu } else { ToEn };
        let n = Cell::new(0);
        let raw = decide_context(token, dir, ctx, 0.0);
        let reused = lng_core::decide_prepared(token, dir, &prepared, 0.0);
        same(&raw, &reused, ctx);
        let personal = decide_context_personal(token, dir, ctx, 0.0, |_| {
            n.set(n.get() + 1);
            None
        });
        same(&raw, &personal, ctx);
        if let Some(want) = expected[i] {
            assert_eq!(raw.output, want, "{ctx:?} {token} ({})", raw.reason);
            if want == token {
                assert_eq!(raw.action, Action::Keep);
            }
            if legacy {
                assert_eq!(
                    decide_with_info(token, dir, &info, 0.0).output,
                    want,
                    "legacy {ctx:?}"
                );
            }
        }
        if expected == hard() {
            assert_eq!(n.get(), 0, "{ctx:?}");
        }
        assert_eq!(
            decide_prefix_personal(token, dir, ctx, 1.0, |_| panic!("prefix callback")).action,
            Action::Keep
        );
    }
}
fn hard() -> [Option<&'static str>; 3] {
    TOKENS.map(Some)
}
fn prose() -> [Option<&'static str>; 3] {
    [Some("hello"), Some("journal"), Some("привет")]
}
#[test]
fn cli_confirmed_and_cooked() {
    for h in [
        "ls a",
        "ls the rocks",
        "ls a ./log",
        "bash the sample.sh",
        "./bash the tomatoes",
        "command curl",
        "env bash",
        "tool -x",
    ] {
        for t in [
            "--",
            "'--'",
            "-\u{22}\u{22}-",
            "'-''-'",
            "'-'\"-\"",
            "-\\-",
            "“--”",
        ] {
            check(&format!("{h} {t} then "), hard(), true);
        }
    }
}
#[test]
fn cli_mentions_and_segments() {
    for ctx in [
        "bash fresh tomatoes -- then add ",
        "bash the tomatoes -- next add ",
        "bash ripe pears -- next mix ",
        "When she saw --quick in the manual, she wrote in her ",
        "She saw '--verbose' in the manual and wrote in her ",
        "ls -- item; today we read a ",
        "prepare; ls -- item; today we read a ",
    ] {
        check(ctx, prose(), true);
    }
    for ctx in ["ls '- -' data ", "tool --output='some words "] {
        check(ctx, [Some("hello"), Some("jouranl"), Some("ghbdtn")], true);
    }
}
#[test]
fn compositional_credential_labels() {
    for field in [
        "email verification code",
        "verification code (six digits)",
        "verification code (6 digits, required)",
        "one-time code sent to your phone",
        "password or your PIN",
        "password and press return",
        "password [required]",
        "password *",
        "backup codes",
        "password for Example Inc. account",
    ] {
        for sep in [":", "：", ">"] {
            check(&format!("Enter your {field}{sep} "), hard(), true);
        }
    }
    for width in [
        "six-digit",
        "6‑digit",
        "six digit",
        "6 digit",
        "6–digit",
        "7-character",
    ] {
        check(
            &format!("Enter your {width} verification code: "),
            hard(),
            true,
        );
    }
}
#[test]
fn credential_lifetime() {
    for v in [
        "one:two three",
        "one>two three",
        "one：two three",
        "'one:two three",
        "«one:two three",
        "'one! two",
        "‘one! two",
        "(one. Then she said",
        "one:two three:four five",
    ] {
        check(&format!("Enter your recovery phrase: {v} "), hard(), true);
    }
    for v in [
        "one. Then she said",
        "“one.” Then she said",
        "(one.) Then she said",
        "one… Then she said",
        "'one.' Then she said",
    ] {
        check(&format!("Enter your recovery phrase: {v} "), prose(), true);
    }
}
#[test]
fn declarative_not_field() {
    for subject in [
        "A pin from the old sweater fell out",
        "The pin from my jacket broke today",
        "The password for this puzzle is a metaphor",
        "The security answer from the minister surprised reporters",
        "They explained how to enter your 6-digit verification code",
        "Enter your 6-digit postal code",
    ] {
        check(
            &format!("{subject}: she said "),
            [Some("hello"), None, None],
            true,
        );
    }
}
#[test]
fn breaks_release_and_reopen() {
    for sep in ["\n", "\r", "\r\n", "\u{85}", "\u{2028}", "\u{2029}"] {
        check(
            &format!("Earlier we read a book{sep}Password: "),
            hard(),
            true,
        );
        check(
            &format!("Password: alpha{sep}Today we read a "),
            prose(),
            true,
        );
        check(&format!("ls -- item{sep}Today we read a "), prose(), true);
    }
}
#[test]
fn assignment_and_language() {
    for ctx in ["planet=\"alpha beta ", "subject='alpha beta "] {
        check(ctx, hard(), true);
    }
    for ctx in ["Қазақ today we read a ", "Ї 3.14 today we read a "] {
        check(ctx, hard(), false);
    }
    check("Қазақ. Today we read a ", prose(), true);
    check(
        "Earlier I saw ssh ",
        [Some("hello"), Some("jouranl"), Some("ghbdtn")],
        false,
    );
}
#[test]
fn unchanged_legacy_margin() {
    let t = TOKENS[1];
    let d = decide_context(t, ToEn, "Today we read a ", 0.0);
    use lng_core::{
        score::analyze,
        Lang::{En, Ru},
    };
    let out = analyze(En, &d.output).score;
    let literal = analyze(En, "jouranl").score;
    assert_eq!(d.features.margin, (out - literal) as f32);
    assert_ne!(d.features.margin, (out - analyze(Ru, t).score) as f32);
}

#[test]
fn hard_precedes_any_prior_or_bias() {
    for ctx in [
        "command fish -\"\"- item ",
        "password: «alpha! beta ",
        "Қазақ 2.75 and ",
        "planet=\"alpha; beta ",
    ] {
        let p = lng_core::prepare_context(ctx);
        for (token, dir) in [
            ("руддщ", ToEn),
            ("ощгкфтд!", ToEn),
            ("ghvdtn", ToRu),
            ("ghbdtn", ToRu),
        ] {
            for prior in [-1.0, 0.0, 1.0] {
                let plain = decide_context(token, dir, ctx, prior);
                let prepared = lng_core::decide_prepared(token, dir, &p, prior);
                let biased =
                    decide_context_personal(token, dir, ctx, prior, |_| panic!("hard callback"));
                same(&plain, &prepared, ctx);
                same(&plain, &biased, ctx);
                assert_eq!(plain.output, token);
            }
        }
    }
}
#[test]
fn legacy_is_explicitly_lossy_not_reinterpreted() {
    use lng_core::context::ContextInfo;
    let seed = analyze_context("Today we read a ");
    // An exhaustive old-style literal still compiles. Manual flags are facts,
    // not placeholders that the engine can reinterpret in a guessed direction.
    let mut old = ContextInfo {
        bias: seed.bias,
        confidence: seed.confidence,
        sentence_reset: seed.sentence_reset,
        current_bias: seed.current_bias,
        current_confidence: seed.current_confidence,
        current_words: seed.current_words,
        code_or_shell_context: false,
        technical_domain_cue: false,
        open_quote_boundary: false,
        command_argument: false,
        casual_address_cue: false,
        sentence_technical_cue: false,
    };
    for command in [false, true] {
        old.command_argument = command;
        old.code_or_shell_context = !command;
        assert_eq!(
            decide_with_info(TOKENS[0], ToEn, &old, 0.0).output,
            TOKENS[0]
        );
    }
    for (ctx, raw, legacy) in [
        ("Earlier I saw ssh ", "hello", TOKENS[0]),
        ("Ї 3.14 today we read a ", TOKENS[0], "hello"),
    ] {
        assert_eq!(decide_context(TOKENS[0], ToEn, ctx, 0.0).output, raw);
        assert_eq!(
            decide_with_info(TOKENS[0], ToEn, &analyze_context(ctx), 0.0).output,
            legacy
        );
    }
    // V2 #63 uses this historical helper; neither it nor the extractor is migrated.
    assert!(!lng_core::kazakh::context_is_kazakh(
        "Ї 3.14 today we read a "
    ));
}
#[test]
fn symbol_roles_do_not_override_other_evidence() {
    for ctx in [
        "cargo --mode quiet -- old; today we read a ",
        "ls /srv/log -- old; today we read a ",
    ] {
        check(ctx, prose(), true);
    }
    for ctx in [
        "ls -- report; Password: ",
        "ls -- report; today we use http://example.invalid/x ",
    ] {
        check(ctx, hard(), true);
    }

    for ctx in [
        "don't worry; ls -- data ",
        "it's fine; l's' -- data ",
        "prepare; command curl -\\- data ",
        "planet='a; b ''x",
        "Password: (one. Then she said ",
        "Password: «one:two! more ",
        "Введите пароль от учётной записи: ",
        "Введите код из приложения: ",
        "Enter your １２-digit verification code：",
        "Password: one. Enter your recovery phrase: ",
        "Enter your seed phrase: one. Notes: http://example.invalid/ ",
        "ls -- 'inside; still data' then ",
        "Password: (((((x))))) Then she said ",
    ] {
        check(ctx, hard(), true);
    }
    for ctx in [
        "She saw '--number' in the book and wrote in her ",
        "She wrote \u{60}ls --\u{60} and put it in her ",
        "They wrote plan A = plan B in her ",
        "She mentioned “an example. Enter your password: ” and wrote in her ",
    ] {
        check(ctx, [Some("hello"), None, None], true);
    }
    for (ctx, soft) in [
        ("ls --", true),
        ("tool --output='unfinished value ", true),
        ("ls '- -' data ", true),
        ("tool run '-- ", false),
    ] {
        let info = analyze_context(ctx);
        assert!(!info.code_or_shell_context, "{ctx}");
        assert_eq!(info.sentence_technical_cue, soft, "{ctx}");
    }
    let full = format!("Password: {}", "alpha ".repeat(50));
    check(&full, hard(), true);
    check(&full[full.len() - 160..], prose(), true);
}

#[test]
fn monotonic_cooked_word_shapes() {
    for width in [92, 94, 95, 96, 97, 150, 512] {
        let a = "x".repeat(width);
        for head in [
            format!("./{a}"),
            format!("\"./{a}\""),
            format!(".\\{a}"),
            format!("{a}.exe"),
            format!("tool --{a}"),
            format!("tool '--{a}'=one"),
        ] {
            check(&format!("{head} -- sample "), hard(), true);
        }
    }
    for arg in [
        "./folder",
        "../folder",
        ".\\folder",
        "..\\folder",
        "widget.cmd",
    ] {
        check(&format!("tool {arg} we saw -- then add "), hard(), true);
    }
    for quoted in ["'purple leaf'", "\"purple leaf\"", "purple\\ leaf"] {
        check(
            &format!("bash {quoted} ripe tomatoes -- then add "),
            hard(),
            true,
        );
    }
}
#[test]
fn natural_collisions_and_statement_roles() {
    for program in ["bash", "Bash", "Curl", "curl"] {
        check(
            &format!("{program} fresh ribbons -- then add "),
            prose(),
            true,
        );
        check(&format!("{program} --verbose -- then add "), hard(), true);
    }
    for sep in ["&", ";"] {
        check(&format!("ls -- row {sep} frog pond "), prose(), true);
    }
    for sep in ["&&", "||"] {
        // Independent code-punctuation guard is stricter than the chain bit.
        check(&format!("ls -- row {sep} frog pond "), hard(), true);
    }
    check(
        "ls -- row | frog pond ",
        [Some("hello"), Some("jouranl"), Some("ghbdtn")],
        true,
    );
}
#[test]
fn typed_field_equivalences_and_visible_next_clause() {
    for qualifier in [
        "(nine digits)",
        "[nine digits]",
        "(6 digits required)",
        "[6 digits required]",
    ] {
        check(
            &format!("Please enter your verification code {qualifier}: "),
            hard(),
            true,
        );
    }
    for lead in [
        "Today we read a ",
        "Yesterday we read a ",
        "Tomorrow she reads a ",
    ] {
        check(&format!("Passphrase: (maple.) {lead}"), prose(), true);
    }
    for ctx in [
        "Passphrase: (maple.) Yesterday ",
        "Passphrase: (maple. Yesterday we read a ",
        "Please enter your passphrase: (Yesterday we read a ",
    ] {
        check(ctx, hard(), true);
    }
    let timeline = "08:05, 08:10, ".repeat(70);
    check(&format!("{timeline}enter your password: "), hard(), true);
    check(&format!("{timeline}we read a "), prose(), true);
}
#[test]
fn word_punctuation_does_not_mask_new_assignment() {
    for name in ["D'Angelo", "O’Brien", "Angelo", "don't"] {
        check(&format!("I met {name}; color=\"red blue "), hard(), true);
    }
    check("I met O’Brien; today we read a ", prose(), true);
    check("color='red; O’Brien says ", hard(), true);
}

#[test]
fn corroborated_relative_day_after_completed_response() {
    for lead in ["Yesterday, we read a ", "Tomorrow, she reads a "] {
        check(lead, prose(), true);
        for ctx in [
            format!("Passphrase: (maple.) {lead}"),
            format!("Passphrase: \"maple.\" {lead}"),
        ] {
            check(&ctx, prose(), true);
        }
    }
    let ru = [Some("руддщ"), Some("ощгкфтд"), Some("привет")];
    check("Вчера, мы читали ", ru, true);
    check("Passphrase: (maple.) Вчера, мы читали ", ru, true);
    for ctx in [
        "Passphrase: (maple. Yesterday, we read a ",
        "Passphrase: (maple) Yesterday, we read a ",
        "Passphrase: (maple.) Yesterday, ",
        "Passphrase: (maple.) Yesterday, we ",
        "Passphrase: (maple.) Yesterday,, we read a ",
        "Passphrase: (maple.) Yesterday, these items ",
        "Passphrase: (maple.) Yesterday, we 123 ",
    ] {
        check(ctx, hard(), true);
    }
}
#[test]
fn comma_run_preserves_request_boundaries() {
    for size in [1, 2, 16, 155, 395, 763, 795] {
        let run = ",".repeat(size);
        check(&format!("Hello{run}: today we read a "), prose(), true);
        check(&format!("Hello{run}enter your password: "), hard(), true);
        // The field-label grammar examines at most 768 bytes. When the
        // label itself is outside that slab, it is not an evidenced opener.
        if size < 700 {
            check(&format!("Please enter your password{run}: "), hard(), true);
        }
    }
}

#[test]
fn closed_field_temporal_heads_need_two_corroborating_words() {
    for marker in [
        "Then",
        "NOW",
        "Next",
        "Today",
        "Afterwards",
        "После",
        "ЗАТЕМ",
        "Теперь",
        "Yesterday",
        "Tomorrow",
        "Вчера",
        "Завтра",
    ] {
        for comma in ["", ","] {
            let head = format!("Passphrase: (maple.) {marker}{comma}");
            for tail in ["", "we", "quartz", "we 123", ", we read", "we read,"] {
                check(&format!("{head} {tail} "), hard(), false);
            }
            let clause = format!("{marker}{comma} we glimmer ");
            let ordinary = decide_context("руддщ", ToEn, &clause, 0.0);
            assert_eq!(ordinary.output, "hello", "{clause}");
            let closed = format!("Passphrase: (maple.) {clause}");
            let released = decide_context("руддщ", ToEn, &closed, 0.0);
            assert_eq!(released.output, ordinary.output, "{closed}");
            check(&format!("Passphrase: (maple. {clause}"), hard(), false);
            check(&format!("{closed}story. Enter your PIN: "), hard(), false);
        }
        check(
            &format!("Passphrase: (maple.) {marker},, we glimmer "),
            hard(),
            false,
        );
    }
}

#[test]
fn independent_semicolon_requests_use_an_imperative_anchor() {
    for ctx in [
        "Read“amber; Enter your PIN: ",
        "Read«amber; Enter your PIN: ",
    ] {
        assert_ne!(
            decide_context("руддщ", ToEn, ctx, 0.0).reason,
            "guard_context_structure",
            "{ctx:?}"
        );
    }
    for ctx in [
        "PIN: (iris.) Today, we wander home; Enter your PIN: ",
        "Теперь, мы шли домой;Введите ваш пароль： ",
        "PIN: (iris.) Then we wander home; Enter your PIN: (ash.) Now, we head back; Type your PIN> ",
        "We wander home (the (red) atlas); Enter your PIN: ",
        "We wander home “the; old atlas”; Enter your PIN: ",
        "Read“amber; Enter your PIN:” then; Enter your PIN: ",
        "We wander home; Enter your PIN: (a; Next we wander home ",
    ] {
        check(ctx, hard(), false);
    }
    for ctx in [
        "We wander home; Notes: she said ",
        "We wander home; Enter your postal code: ",
        "PIN: (iris.) Today, we wander home; Enter your PIN: (rose.) Today, we wander home ",
    ] {
        check(ctx, prose(), false);
    }
}
