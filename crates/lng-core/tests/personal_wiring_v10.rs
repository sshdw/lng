//! Engine-side bounded personalization wiring tests.
//!
//! Bias is only consulted for candidates that already survived every hard
//! guard, is clamped to the core caps, and leaves the legacy no-bias pipeline
//! byte-identical.

use std::cell::Cell;
use std::time::{Duration, Instant};

use lng_core::{
    correction_context, correction_context_personal, decide_context, decide_context_personal,
    decide_prefix, decide_prefix_personal, Action, Decision, Direction, Trigger,
};
use lng_core::personal::{
    BiasKind, ContextBucket, EvidenceFlags, PersonalEvent, PersonalEvidence, PersonalKey,
    PersonalStore, RecordOutcome, KEEP_LOG10_CAP, PREFER_LOG10_CAP,
};

fn assert_same_decision(a: &Decision, b: &Decision) {
    assert_eq!(a.action, b.action);
    assert_eq!(a.output, b.output);
    assert_eq!(a.confidence.to_bits(), b.confidence.to_bits());
    assert_eq!(a.trigger, b.trigger);
    assert_eq!(a.reason, b.reason);
    assert_eq!(a.features, b.features);
}

fn assert_bounded(decision: &Decision) {
    assert!((0.0..=1.0).contains(&decision.confidence));
    let bias = decision.features.personal_bias_applied;
    assert!(bias.is_finite());
    assert!((KEEP_LOG10_CAP as f32..=PREFER_LOG10_CAP as f32).contains(&bias));
    assert!(!decision.reason.is_empty());
    // Feature payload is numeric/language metadata only, never raw token or
    // preference text. All string fields are static reasons or enum values.
    assert!(decision.features.length <= 33);
    assert!(matches!(
        decision.features.source,
        lng_core::Lang::En | lng_core::Lang::Ru
    ));
    assert!(matches!(
        decision.features.target,
        lng_core::Lang::En | lng_core::Lang::Ru
    ));
}

fn record_keep(store: &mut PersonalStore, dir: Direction, typed: &str, bucket: ContextBucket, stamps: [u32; 2], day: u32) {
    for stamp in stamps {
        let event = PersonalEvent {
            direction: dir,
            context: bucket,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: stamp,
            evidence: PersonalEvidence::RevertedToTyped { typed_token: typed },
        };
        assert!(matches!(
            store.record(&event, day),
            RecordOutcome::Recorded { .. }
        ));
    }
}

fn record_prefer(store: &mut PersonalStore, dir: Direction, typed: &str, candidate: &str, bucket: ContextBucket, stamps: [u32; 2], day: u32) {
    for stamp in stamps {
        let event = PersonalEvent {
            direction: dir,
            context: bucket,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: stamp,
            evidence: PersonalEvidence::CorrectedTo {
                typed_token: typed,
                candidate_output: candidate,
            },
        };
        assert!(matches!(
            store.record(&event, day),
            RecordOutcome::Recorded { .. }
        ));
    }
}

fn store_bias<'a>(
    store: &'a PersonalStore,
    dir: Direction,
    typed: &'a str,
    bucket: ContextBucket,
    day: u32,
) -> impl Fn(&str) -> Option<f64> + 'a {
    move |candidate| {
        let bias = store.lookup(dir, typed, candidate, bucket, day);
        (bias.active && bias.log10_delta.is_finite()).then_some(bias.log10_delta)
    }
}

#[test]
fn no_bias_matches_legacy_across_representative_inputs() {
    let cases = [
        ("ghbdtn", Direction::ToRu, "Я хочу сказать ", 0.0),
        ("Ghbdtn!", Direction::ToRu, "", 0.0),
        ("cgfcb,j", Direction::ToRu, "Я хочу сказать ", 0.0),
        ("руддщ", Direction::ToEn, "I want ", 0.0),
        ("Руддщ,", Direction::ToEn, "", 0.0),
        ("ye", Direction::ToRu, "Я хочу сказать ", 0.0),
        ("deps", Direction::ToRu, "", 0.0),
        ("ghbdtttn", Direction::ToRu, "Я хочу сказать ", 0.0),
        ("k.,k.", Direction::ToRu, "", 0.0),
        ("yt", Direction::ToRu, "Я знаю. ", 0.0),
        ("yt", Direction::ToRu, "", -0.8),
        ("ghbdtn", Direction::ToRu, "$ ", 0.0),
        ("ghbdtn", Direction::ToRu, "const ", 0.0),
        ("ghbdtn", Direction::ToRu, "echo ", 0.0),
        ("ghbdtn", Direction::ToRu, "// ", 0.0),
        ("ghbdtn", Direction::ToRu, "api_key=", 0.0),
        ("ghbdtn", Direction::ToRu, "password=", 0.0),
        ("ghbdtn", Direction::ToRu, "https://example.com/", 0.0),
        ("ghbdtn", Direction::ToRu, "C:\\Users\\", 0.0),
        ("ghbdtn", Direction::ToRu, "I typed ", 0.0),
        ("ghbdtn_var", Direction::ToRu, "Я хочу сказать ", 0.0),
        ("ауыл", Direction::ToEn, "В Казахстане говорят ", 0.0),
        ("ghbdtn", Direction::ToRu, "Бұл сөз ", 0.0),
        ("jq", Direction::ToRu, "", 0.0),
        ("", Direction::ToRu, "Я хочу сказать ", 0.0),
        ("ghbdtn", Direction::ToRu, "Цена $5 и ", 0.0),
    ];
    for (token, dir, ctx, prior) in cases {
        let legacy = decide_context(token, dir, ctx, prior);
        let personal = decide_context_personal(token, dir, ctx, prior, |_| None);
        assert_same_decision(&legacy, &personal);
        assert_eq!(personal.features.personal_bias_applied.to_bits(), 0.0f32.to_bits());
        let zero_bias = decide_context_personal(token, dir, ctx, prior, |_| Some(0.0));
        assert_same_decision(&legacy, &zero_bias);
        assert_eq!(
            correction_context_personal(token, dir, ctx, prior, |_| None),
            correction_context(token, dir, ctx, prior),
            "{token:?} {ctx:?}"
        );
    }
}

#[test]
fn keep_bias_suppresses_marginal_conversion_only() {
    let ru = "Я хочу сказать ";
    let legacy = decide_context("ye", Direction::ToRu, ru, 0.0);
    assert_eq!(legacy.action, Action::Replace);
    assert_eq!(legacy.output, "ну");
    assert_eq!(
        correction_context_personal("ye", Direction::ToRu, ru, 0.0, |_| Some(-0.8)),
        None
    );
    for delta in [-0.8, -1.2, -1.0e9] {
        let d = decide_context_personal("ye", Direction::ToRu, ru, 0.0, |_| Some(delta));
        assert_eq!(d.action, Action::Keep, "delta={delta}");
        assert_eq!(d.output, "ye");
        assert_eq!(d.reason, "personal_keep_preference");
        assert!(d.features.personal_bias_applied < 0.0);
        assert_bounded(&d);
    }

    // Same token with positive Prefer bias remains a bounded replacement with
    // a coherent confidence increase and the feature delta recorded.
    let positive = decide_context_personal("ye", Direction::ToRu, ru, 0.0, |_| Some(0.8));
    assert_eq!(positive.action, Action::Replace);
    assert_eq!(positive.output, "ну");
    assert!(positive.confidence > legacy.confidence);
    assert!((positive.features.personal_bias_applied - PREFER_LOG10_CAP as f32).abs() < 1e-6);
    assert_bounded(&positive);

    // Clear high-margin conversion is unchanged legacy: a bounded Keep
    // preference may veto only conversions whose adjusted margin falls below
    // the acceptance floor.
    let clear_legacy = decide_context("ghbdtn", Direction::ToRu, ru, 0.0);
    assert_eq!(clear_legacy.action, Action::Replace);
    let clear = decide_context_personal("ghbdtn", Direction::ToRu, ru, 0.0, |_| Some(-1.2));
    assert_eq!(clear.action, Action::Replace);
    assert_eq!(clear.output, "привет");
    assert_same_decision(&clear, &clear_legacy);
    assert_bounded(&clear);
}

#[test]
fn prefer_bias_rescues_marginal_generated_candidate() {
    let legacy = decide_context("deps", Direction::ToRu, "", 0.0);
    assert_eq!(legacy.action, Action::Keep);
    assert_eq!(correction_context("deps", Direction::ToRu, "", 0.0), None);

    let rescued = decide_context_personal("deps", Direction::ToRu, "", 0.0, |_| Some(0.8));
    assert_eq!(rescued.action, Action::Replace);
    assert_eq!(rescued.output, "вузы");
    assert_eq!(rescued.reason, "personal_prefer_rescued");
    assert!((rescued.features.personal_bias_applied - 0.8).abs() < 1e-6);
    assert!(rescued.features.margin > 0.0);
    assert_bounded(&rescued);
    assert_eq!(
        correction_context_personal("deps", Direction::ToRu, "", 0.0, |_| Some(0.8)).as_deref(),
        Some("вузы")
    );

    // A delta that is too small cannot rescue the candidate; a candidate
    // mismatch gets no effect at all.
    let too_small = decide_context_personal("deps", Direction::ToRu, "", 0.0, |_| Some(0.2));
    assert_same_decision(&too_small, &legacy);
    let mismatch = decide_context_personal("deps", Direction::ToRu, "", 0.0, |candidate| {
        (candidate == "сфер").then_some(0.8)
    });
    assert_same_decision(&mismatch, &legacy);
}

#[test]
fn huge_nan_and_infinite_deltas_are_clamped_or_ignored() {
    let legacy_deps = decide_context("deps", Direction::ToRu, "", 0.0);
    for delta in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let d = decide_context_personal("deps", Direction::ToRu, "", 0.0, |_| Some(delta));
        assert_same_decision(&d, &legacy_deps);
        assert_eq!(d.features.personal_bias_applied.to_bits(), 0.0f32.to_bits());
    }
    for huge in [1.0e9, f64::MAX] {
        let d = decide_context_personal("deps", Direction::ToRu, "", 0.0, |_| Some(huge));
        assert_eq!(d.action, Action::Replace);
        assert_eq!(d.output, "вузы");
        assert_eq!(d.features.personal_bias_applied, PREFER_LOG10_CAP as f32);
        assert_bounded(&d);
    }

    let legacy_ye = decide_context("ye", Direction::ToRu, "Я хочу сказать ", 0.0);
    for huge in [-1.0e9, f64::MIN] {
        let d = decide_context_personal("ye", Direction::ToRu, "Я хочу сказать ", 0.0, |_| {
            Some(huge)
        });
        assert_eq!(d.action, Action::Keep);
        assert_eq!(d.reason, "personal_keep_preference");
        assert_eq!(d.features.personal_bias_applied, KEEP_LOG10_CAP as f32);
        assert_bounded(&d);
    }
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let d = decide_context_personal("ye", Direction::ToRu, "Я хочу сказать ", 0.0, |_| {
            Some(bad)
        });
        assert_same_decision(&d, &legacy_ye);
    }
}

#[test]
fn bias_cannot_bypass_hard_guards_and_guards_run_before_callback() {
    let kept = [
        ("ghbdtn", Direction::ToRu, "const "),
        ("ghbdtn", Direction::ToRu, "echo "),
        ("ghbdtn", Direction::ToRu, "$ "),
        ("ghbdtn", Direction::ToRu, "> "),
        ("ghbdtn", Direction::ToRu, "api_key="),
        ("ghbdtn", Direction::ToRu, "password="),
        ("ghbdtn", Direction::ToRu, "https://example.com/"),
        ("ghbdtn", Direction::ToRu, "C:\\Users\\"),
        ("ghbdtn_var", Direction::ToRu, "Я хочу сказать "),
        ("ghbdtn.com", Direction::ToRu, "Я хочу сказать "),
        ("user.name", Direction::ToRu, "Я хочу сказать "),
        ("ghbdtn", Direction::ToRu, "Бұл сөз "),
        ("ауыл", Direction::ToEn, "В Казахстане говорят "),
        ("сәлем", Direction::ToRu, "Я хочу сказать "),
        ("jq", Direction::ToRu, "Я хочу сказать "),
        ("ghbdtn", Direction::ToRu, "I typed "),
        ("cfg", Direction::ToRu, "const "),
        ("cfg", Direction::ToRu, "В файле укажи "),
        ("cfg", Direction::ToRu, "Проверь параметр "),
    ];
    for (token, dir, ctx) in kept {
        let calls = Cell::new(0);
        let legacy = decide_context(token, dir, ctx, 0.0);
        assert_eq!(legacy.action, Action::Keep, "{token:?} {ctx:?}");
        let d = decide_context_personal(token, dir, ctx, 0.0, |_| {
            calls.set(calls.get() + 1);
            Some(0.8)
        });
        assert_eq!(d.action, Action::Keep, "{token:?} {ctx:?}");
        assert_eq!(d.output, token);
        assert_eq!(d.reason, legacy.reason);
        assert_eq!(d.features.personal_bias_applied.to_bits(), 0.0f32.to_bits());
        assert_eq!(calls.get(), 0, "callback must run after guards: {token:?} {ctx:?}");
    }

    // Short-word exactness / word-initial / context gates stay ahead of bias.
    for (token, dir, ctx) in [
        ("hi", Direction::ToRu, ""),
        ("Q", Direction::ToRu, "Я хочу сказать "),
        ("z", Direction::ToRu, ""),
        ("z", Direction::ToRu, "I know. "),
        ("CSV", Direction::ToRu, ""),
        ("ОГРН", Direction::ToEn, "I want "),
        ("Ф.", Direction::ToEn, ""),
    ] {
        let calls = Cell::new(0);
        let d = decide_context_personal(token, dir, ctx, 0.0, |_| {
            calls.set(calls.get() + 1);
            Some(0.8)
        });
        assert_eq!(d.action, Action::Keep, "{token:?} {dir:?}");
        assert_eq!(d.features.personal_bias_applied.to_bits(), 0.0f32.to_bits());
        assert_eq!(calls.get(), 0, "short/word-initial guard callback: {token:?} {dir:?}");
    }

    // A prefix probe never replaces regardless of positive bias, and the
    // callback is not consulted.
    let calls = Cell::new(0);
    let prefix = decide_prefix_personal("ghbdtn", Direction::ToRu, "Я хочу сказать ", 0.0, |_| {
        calls.set(calls.get() + 1);
        Some(0.8)
    });
    assert_eq!(prefix.action, Action::Keep);
    assert_eq!(prefix.output, "ghbdtn");
    assert_eq!(prefix.trigger, Trigger::PrefixProbe);
    assert_eq!(prefix.reason, "prefix_probe_incomplete_token");
    assert_eq!(prefix.features.personal_bias_applied.to_bits(), 0.0f32.to_bits());
    assert_eq!(calls.get(), 0);
    let legacy_prefix = decide_prefix("ghbdtn", Direction::ToRu, "Я хочу сказать ", 0.0);
    assert_same_decision(&prefix, &legacy_prefix);
}

#[test]
fn real_personal_store_active_bias_drives_marginal_decisions() {
    let key = PersonalKey::new([0x21; 16]);
    let ru = "Я хочу сказать ";
    let ru_bucket = ContextBucket::Ru;
    let empty_bucket = ContextBucket::Unknown;
    let day = 100;

    // Sub-threshold: one independent event is inactive and identical legacy.
    let mut store = PersonalStore::new(key.clone());
    let one = PersonalEvent {
        direction: Direction::ToRu,
        context: ru_bucket,
        flags: EvidenceFlags::explicit_user_edit(),
        independent_stamp: 1,
        evidence: PersonalEvidence::RevertedToTyped { typed_token: "ye" },
    };
    assert!(matches!(
        store.record(&one, day),
        RecordOutcome::Recorded { .. }
    ));
    let legacy_ye = decide_context("ye", Direction::ToRu, ru, 0.0);
    let single = decide_context_personal("ye", Direction::ToRu, ru, 0.0, store_bias(
        &store,
        Direction::ToRu,
        "ye",
        ru_bucket,
        day,
    ));
    // One event is below threshold: inactive bias and byte-identical legacy.
    assert_eq!(store.lookup(Direction::ToRu, "ye", "ну", ru_bucket, day).active, false);
    assert_same_decision(&single, &legacy_ye);

    // Two independent reverted events become active Keep and suppress `ye`.
    record_keep(&mut store, Direction::ToRu, "ye", ru_bucket, [2, 3], day);
    let keep = store.lookup(Direction::ToRu, "ye", "ну", ru_bucket, day);
    assert!(keep.active);
    assert_eq!(keep.kind, BiasKind::Keep);
    let keep_decision = decide_context_personal("ye", Direction::ToRu, ru, 0.0, store_bias(
        &store,
        Direction::ToRu,
        "ye",
        ru_bucket,
        day,
    ));
    assert_eq!(keep_decision.action, Action::Keep);
    assert_eq!(keep_decision.reason, "personal_keep_preference");
    assert_bounded(&keep_decision);
    assert_eq!(
        correction_context_personal("ye", Direction::ToRu, ru, 0.0, store_bias(
            &store,
            Direction::ToRu,
            "ye",
            ru_bucket,
            day,
        )),
        None
    );

    // Two independent CorrectedTo events become active Prefer for only that
    // candidate and rescue a marginal conversion (`deps` -> `вузы`).
    let mut store = PersonalStore::new(key);
    record_prefer(
        &mut store,
        Direction::ToRu,
        "deps",
        "вузы",
        empty_bucket,
        [10, 11],
        day,
    );
    let prefer = store.lookup(Direction::ToRu, "deps", "вузы", empty_bucket, day);
    assert!(prefer.active);
    assert_eq!(prefer.kind, BiasKind::Prefer);
    let legacy_deps = decide_context("deps", Direction::ToRu, "", 0.0);
    assert_eq!(legacy_deps.action, Action::Keep);
    let mismatch_decision = decide_context_personal("deps", Direction::ToRu, "", 0.0, |candidate| {
        if candidate == "сфер" {
            store_bias(&store, Direction::ToRu, "deps", empty_bucket, day)(candidate)
        } else {
            None
        }
    });
    assert_same_decision(&mismatch_decision, &legacy_deps);
    let rescue = decide_context_personal("deps", Direction::ToRu, "", 0.0, store_bias(
        &store,
        Direction::ToRu,
        "deps",
        empty_bucket,
        day,
    ));
    assert_eq!(rescue.action, Action::Replace);
    assert_eq!(rescue.output, "вузы");
    assert_eq!(rescue.reason, "personal_prefer_rescued");
    assert_bounded(&rescue);
}

#[test]
fn cold_and_personalized_metrics_are_separate() {
    // One store with two independent Keep reversions and two independent
    // Prefer corrections; only the targeted marginal cases change.
    let ru = "Я хочу сказать ";
    let mut store = PersonalStore::new(PersonalKey::new([0x33; 16]));
    record_keep(
        &mut store,
        Direction::ToRu,
        "ye",
        ContextBucket::Ru,
        [1, 2],
        40,
    );
    record_prefer(
        &mut store,
        Direction::ToRu,
        "deps",
        "вузы",
        ContextBucket::Unknown,
        [3, 4],
        40,
    );
    let cases = [
        ("ye", Direction::ToRu, ru, ContextBucket::Ru),
        ("deps", Direction::ToRu, "", ContextBucket::Unknown),
        ("ghbdtn", Direction::ToRu, ru, ContextBucket::Ru),
        ("руддщ", Direction::ToEn, "I want ", ContextBucket::En),
    ];

    #[derive(Default, PartialEq, Eq, Debug)]
    struct Metrics {
        replacements: usize,
        keeps: usize,
    }
    let mut cold = Metrics::default();
    let mut cold_outputs = Vec::new();
    let mut cold_again = Metrics::default();
    let mut personalized = Metrics::default();
    let mut personalized_outputs = Vec::new();
    for (token, dir, ctx, bucket) in cases {
        let legacy = decide_context(token, dir, ctx, 0.0);
        let nobias = decide_context_personal(token, dir, ctx, 0.0, |_| None);
        assert_same_decision(&legacy, &nobias);
        match legacy.action {
            Action::Replace => cold.replacements += 1,
            Action::Keep => cold.keeps += 1,
        }
        cold_outputs.push(legacy.output.clone());
        match nobias.action {
            Action::Replace => cold_again.replacements += 1,
            Action::Keep => cold_again.keeps += 1,
        }
        let d = decide_context_personal(token, dir, ctx, 0.0, store_bias(
            &store,
            dir,
            token,
            bucket,
            40,
        ));
        match d.action {
            Action::Replace => personalized.replacements += 1,
            Action::Keep => personalized.keeps += 1,
        }
        personalized_outputs.push(d.output.clone());
    }
    assert_eq!(cold, cold_again);
    assert_eq!(cold.replacements, 3);
    assert_eq!(cold.keeps, 1);
    assert_eq!(personalized.replacements, 3);
    assert_eq!(personalized.keeps, 1);
    assert_ne!(cold_outputs, personalized_outputs);
    assert_eq!(personalized_outputs, vec!["ye", "вузы", "привет", "hello"]);
}

#[test]
fn personal_bias_performance_stays_below_budget() {
    let ru = "Я хочу сказать ";
    let mut samples = Vec::with_capacity(300);
    for _ in 0..300 {
        let start = Instant::now();
        let d = decide_context_personal("deps", Direction::ToRu, "", 0.0, |_| Some(0.8));
        let elapsed = start.elapsed();
        assert_eq!(d.action, Action::Replace);
        samples.push(elapsed);
    }
    samples.sort();
    let p95 = samples[samples.len() * 95 / 100];
    assert!(
        p95 < Duration::from_millis(5),
        "p95 personalized decision took {p95:?}"
    );
    // No-bias legacy path remains available and bounded as well.
    let start = Instant::now();
    for _ in 0..100 {
        let _ = decide_context("ghbdtn", Direction::ToRu, ru, 0.0);
    }
    assert!(start.elapsed() < Duration::from_secs(1));
}


#[test]
fn unknown_target_trigram_branch_is_closed_to_bias_both_signs() {
    let ru = "Я хочу сказать ";
    let cases = [
        ("ghvdtn", ""),
        ("aea", ru),
        ("gjcnb", ru),
    ];
    for (token, ctx) in cases {
        let legacy = decide_context(token, Direction::ToRu, ctx, 0.0);
        for delta in [0.8, -0.8, -1.2] {
            let calls = Cell::new(0);
            let d = decide_context_personal(token, Direction::ToRu, ctx, 0.0, |_| {
                calls.set(calls.get() + 1);
                Some(delta)
            });
            assert_same_decision(&d, &legacy);
            assert_eq!(d.features.personal_bias_applied.to_bits(), 0.0f32.to_bits());
            assert_eq!(calls.get(), 0, "unknown-target callback must not run: {token}");
        }
    }
    let ghvdtn = decide_context("ghvdtn", Direction::ToRu, "", 0.0);
    assert_eq!(ghvdtn.action, Action::Replace);
    assert_eq!(ghvdtn.output, "прмвет");
    let aea = decide_context("aea", Direction::ToRu, ru, 0.0);
    assert_eq!(aea.action, Action::Keep);
    assert_eq!(aea.output, "aea");
}

#[test]
fn unknown_target_vowel_triple_scan_never_rescued_or_suppressed() {
    let ru = "Я хочу сказать ";
    let vowels = ['a', 'e', 'i', 'o', 'u'];
    let mut scanned = 0usize;
    for a in vowels {
        for b in vowels {
            for c in vowels {
                let token: String = [a, b, c].iter().collect();
                let Some(mapping) = lng_core::layout::map_core(&token, Direction::ToRu) else {
                    continue;
                };
                if lng_core::score::analyze(lng_core::Lang::Ru, &mapping.alt).known {
                    continue;
                }
                let legacy = decide_context(&token, Direction::ToRu, ru, 0.0);
                for delta in [0.8, -1.2] {
                    let d = decide_context_personal(&token, Direction::ToRu, ru, 0.0, |_| {
                        Some(delta)
                    });
                    assert_same_decision(&d, &legacy);
                }
                scanned += 1;
            }
        }
    }
    assert!(scanned > 0);
}

#[test]
fn above_floor_keep_attempts_do_not_suppress_known_target_conversions() {
    let fn_legacy = decide_context("fn", Direction::ToRu, "", 0.0);
    assert_eq!(fn_legacy.action, Action::Replace);
    assert_eq!(fn_legacy.output, "ат");
    assert!(fn_legacy.features.margin > 3.0);
    for delta in [-0.8, -1.2] {
        let d = decide_context_personal("fn", Direction::ToRu, "", 0.0, |_| Some(delta));
        assert_eq!(d.action, Action::Replace);
        assert_eq!(d.output, "ат");
        assert_eq!(d.reason, "layout_exact_target");
        assert_same_decision(&d, &fn_legacy);
    }
}

#[test]
fn differential_legacy_parity_across_acceptance_corpus() {
    const TSV: &str = include_str!("../../../tests/v10_acceptance.tsv");
    let mut checked = 0usize;
    for line in TSV.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 5 {
            continue;
        }
        let dir = match cols[2] {
            "ToRu" => Direction::ToRu,
            "ToEn" => Direction::ToEn,
            _ => continue,
        };
        let token = cols[3];
        let before = cols[4];
        let legacy = decide_context(token, dir, before, 0.0);
        let no_bias = decide_context_personal(token, dir, before, 0.0, |_| None);
        let zero_bias = decide_context_personal(token, dir, before, 0.0, |_| Some(0.0));
        assert_same_decision(&legacy, &no_bias);
        assert_same_decision(&legacy, &zero_bias);
        assert_eq!(
            correction_context_personal(token, dir, before, 0.0, |_| None),
            correction_context(token, dir, before, 0.0)
        );
        checked += 1;
    }
    assert_eq!(checked, 293);
}

fn synthetic_word(mut index: usize, prefix: char) -> String {
    index += 1;
    let mut letters = Vec::new();
    while index > 0 {
        let rem = (index - 1) % 26;
        letters.push((b'a' + rem as u8) as char);
        index = (index - 1) / 26;
    }
    letters.reverse();
    let mut out = String::new();
    out.push(prefix);
    out.extend(letters);
    out
}

#[test]
fn personal_bias_performance_with_full_store_and_mutex() {
    use std::sync::Mutex;
    let day = 0u32;
    let mut store = PersonalStore::new(PersonalKey::new([0x44; 16]));
    for index in 0..511usize {
        let typed = synthetic_word(index, 't');
        let candidate = synthetic_word(index, 'c');
        let event = PersonalEvent {
            direction: Direction::ToRu,
            context: ContextBucket::En,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: index as u32 + 1,
            evidence: PersonalEvidence::CorrectedTo {
                typed_token: &typed,
                candidate_output: &candidate,
            },
        };
        assert!(matches!(
            store.record(&event, day),
            RecordOutcome::Recorded { .. }
        ));
    }
    for stamp in [512u32, 513u32] {
        let event = PersonalEvent {
            direction: Direction::ToRu,
            context: ContextBucket::Ru,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: stamp,
            evidence: PersonalEvidence::RevertedToTyped { typed_token: "ye" },
        };
        assert!(matches!(
            store.record(&event, day),
            RecordOutcome::Recorded { .. }
        ));
    }
    assert_eq!(store.len(), 512);
    let store = Mutex::new(store);
    let ru = "Я хочу сказать ";
    let mut samples = Vec::with_capacity(200);
    for _ in 0..200 {
        let start = Instant::now();
        let d = decide_context_personal("ye", Direction::ToRu, ru, 0.0, |candidate| {
            let guard = store.lock().ok()?;
            let bias = guard.lookup(
                Direction::ToRu,
                "ye",
                candidate,
                ContextBucket::Ru,
                day,
            );
            (bias.active && bias.log10_delta.is_finite()).then_some(bias.log10_delta)
        });
        let elapsed = start.elapsed();
        assert_eq!(d.action, Action::Keep);
        assert_eq!(d.reason, "personal_keep_preference");
        samples.push(elapsed);
    }
    samples.sort();
    let p95 = samples[samples.len() * 95 / 100];
    assert!(
        p95 < Duration::from_millis(5),
        "512-entry mutex-wrapped lookup p95 took {p95:?}"
    );
}
