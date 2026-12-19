//! Integration tests for the bounded, local-only personalization core.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use lng_core::personal::{
    atomic_write, atomic_write_with, normalize_token, BiasKind, ContextBucket, DecodeStatus,
    EvidenceFlags, IgnoreReason, LoadStatus, PersonalBias, PersonalError, PersonalEvent,
    PersonalEvidence, PersonalKey, PersonalStore, RecordOutcome, ACTIVE_EVIDENCE_THRESHOLD,
    EXPIRE_DAYS, KEEP_LOG10_CAP, MAX_ENTRIES, MAX_SERIALIZED_BYTES, MAX_TOKEN_BYTES, MAX_WEIGHT,
    PREFER_LOG10_CAP, SCHEMA_VERSION,
};
use lng_core::Direction;

const KEY_BYTES: [u8; 16] = [
    0x10, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe, 0x0f, 0x1e, 0x2d, 0x3c, 0x4b, 0x5a, 0x69, 0x78,
];

fn key() -> PersonalKey {
    PersonalKey::new(KEY_BYTES)
}

fn other_key() -> PersonalKey {
    PersonalKey::new([0x5a; 16])
}

fn ctx() -> ContextBucket {
    ContextBucket::En
}

fn prefer_event<'a>(
    direction: Direction,
    typed: &'a str,
    candidate: &'a str,
    context: ContextBucket,
    stamp: u32,
) -> PersonalEvent<'a> {
    PersonalEvent {
        direction,
        context,
        flags: EvidenceFlags::explicit_user_edit(),
        independent_stamp: stamp,
        evidence: PersonalEvidence::CorrectedTo {
            typed_token: typed,
            candidate_output: candidate,
        },
    }
}

fn keep_event<'a>(
    direction: Direction,
    typed: &'a str,
    context: ContextBucket,
    stamp: u32,
) -> PersonalEvent<'a> {
    PersonalEvent {
        direction,
        context,
        flags: EvidenceFlags::explicit_user_edit(),
        independent_stamp: stamp,
        evidence: PersonalEvidence::RevertedToTyped { typed_token: typed },
    }
}

fn record_prefer(
    store: &mut PersonalStore,
    direction: Direction,
    typed: &str,
    candidate: &str,
    context: ContextBucket,
    stamps: impl IntoIterator<Item = u32>,
    day: u32,
) {
    for stamp in stamps {
        let event = prefer_event(direction, typed, candidate, context, stamp);
        assert!(matches!(
            store.record(&event, day),
            RecordOutcome::Recorded { .. }
        ));
    }
}

fn record_keep(
    store: &mut PersonalStore,
    direction: Direction,
    typed: &str,
    context: ContextBucket,
    stamps: impl IntoIterator<Item = u32>,
    day: u32,
) {
    for stamp in stamps {
        let event = keep_event(direction, typed, context, stamp);
        assert!(matches!(
            store.record(&event, day),
            RecordOutcome::Recorded { .. }
        ));
    }
}

fn lookup_prefer(
    store: &PersonalStore,
    direction: Direction,
    typed: &str,
    candidate: &str,
    context: ContextBucket,
    day: u32,
) -> PersonalBias {
    store.lookup(direction, typed, candidate, context, day)
}

/// Synthetic alphabetic token generator (base-26, no digits/punctuation).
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

fn synthetic_cyrillic(index: usize) -> String {
    const ALPHABET: [char; 33] = [
        'а', 'б', 'в', 'г', 'д', 'е', 'ё', 'ж', 'з', 'и', 'й', 'к', 'л', 'м', 'н', 'о', 'п', 'р',
        'с', 'т', 'у', 'ф', 'х', 'ц', 'ч', 'ш', 'щ', 'ъ', 'ы', 'ь', 'э', 'ю', 'я',
    ];
    let mut n = index + 1;
    let mut letters = Vec::new();
    while n > 0 {
        let rem = (n - 1) % ALPHABET.len();
        letters.push(ALPHABET[rem]);
        n = (n - 1) / ALPHABET.len();
    }
    letters.reverse();
    letters.into_iter().collect()
}

fn assert_inactive(bias: &PersonalBias) {
    assert!(!bias.active, "expected inactive bias, got {bias:?}");
    assert_eq!(bias.kind, BiasKind::None);
    assert_eq!(bias.log10_delta, 0.0);
    assert_eq!(bias.delta(), 0.0);
    assert_eq!(bias.weight, 0.0);
    assert_eq!(bias.confidence, 0.0);
}

fn assert_delta_bounds(bias: &PersonalBias) {
    if !bias.active {
        assert_eq!(bias.log10_delta, 0.0);
        return;
    }
    assert!(bias.log10_delta.is_finite());
    assert!(bias.confidence.is_finite());
    assert!((0.0..=1.0).contains(&bias.confidence));
    match bias.kind {
        BiasKind::Prefer => {
            assert!(bias.log10_delta >= 0.5 - 1e-12);
            assert!(bias.log10_delta <= PREFER_LOG10_CAP + 1e-12);
        }
        BiasKind::Keep => {
            assert!(bias.log10_delta <= -0.8 + 1e-12);
            assert!(bias.log10_delta >= KEEP_LOG10_CAP - 1e-12);
        }
        BiasKind::None => panic!("active bias with kind None"),
    }
}

// ---------------------------------------------------------------------------
// Learning policy
// ---------------------------------------------------------------------------

#[test]
fn personal_cold_store_and_single_event_are_inactive() {
    let store = PersonalStore::new(key());
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ContextBucket::En,
        0,
    ));

    let mut store = PersonalStore::new(key());
    let ev = prefer_event(Direction::ToRu, "ghbdtn", "привет", ContextBucket::En, 1);
    assert_eq!(store.record(&ev, 10), RecordOutcome::Recorded { weight: 1 });
    assert_eq!(store.len(), 1);
    // One independent edit below the threshold must never return active bias.
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ContextBucket::En,
        10,
    ));
}

#[test]
fn personal_two_independent_events_activate_prefer_and_keep() {
    let mut store = PersonalStore::new(key());
    let e1 = prefer_event(Direction::ToRu, "Ghbdtn", "Привет", ctx(), 11);
    let e2 = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 12);
    assert_eq!(
        store.record(&e1, 100),
        RecordOutcome::Recorded { weight: 1 }
    );
    assert_eq!(
        store.record(&e2, 100),
        RecordOutcome::Recorded { weight: 2 }
    );
    // Case-folded and normalized: both spellings refer to the same entry.
    assert_eq!(store.len(), 1);

    let bias = lookup_prefer(&store, Direction::ToRu, "GHBDTN", "ПРИВЕТ", ctx(), 100);
    assert!(bias.active);
    assert_eq!(bias.kind, BiasKind::Prefer);
    assert!((bias.weight - 2.0).abs() < 1e-9);
    assert!((bias.confidence - 2.0 / 6.0).abs() < 1e-9);
    assert!((bias.log10_delta - 0.6).abs() < 1e-9);
    assert_delta_bounds(&bias);

    let mut keep_store = PersonalStore::new(key());
    record_keep(
        &mut keep_store,
        Direction::ToEn,
        "руддщ",
        ContextBucket::Ru,
        [1, 2],
        0,
    );
    let keep = lookup_prefer(
        &keep_store,
        Direction::ToEn,
        "руддщ",
        "hello",
        ContextBucket::Ru,
        0,
    );
    assert!(keep.active);
    assert_eq!(keep.kind, BiasKind::Keep);
    assert!((keep.weight - 2.0).abs() < 1e-9);
    assert!(keep.log10_delta < -0.8);
    assert_delta_bounds(&keep);
}

#[test]
fn personal_duplicate_stamp_is_ignored_globally() {
    let mut store = PersonalStore::new(key());
    let ev = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 7);
    assert_eq!(store.record(&ev, 0), RecordOutcome::Recorded { weight: 1 });
    assert_eq!(
        store.record(&ev, 0),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );
    assert_eq!(store.len(), 1);
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        0,
    ));

    let ev8 = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 8);
    assert_eq!(store.record(&ev8, 0), RecordOutcome::Recorded { weight: 2 });
    // Any stamp at or below the store's global high-water mark is ignored,
    // even with other entries/events in between.
    assert_eq!(
        store.record(&ev, 0),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );
    let replay_mid = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 5);
    assert_eq!(
        store.record(&replay_mid, 0),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );
    assert_eq!(
        store.record(&ev8, 0),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );
    let bias = lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 0);
    assert_eq!(bias.kind, BiasKind::Prefer);
    assert!((bias.weight - 2.0).abs() < 1e-9);

    // A repeated Keep event with the same stamp must not double-count either.
    let k = keep_event(Direction::ToRu, "ghbdtn", ctx(), 99);
    assert_eq!(store.record(&k, 0), RecordOutcome::Recorded { weight: 1 });
    assert_eq!(
        store.record(&k, 0),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );
}

#[test]
fn personal_personalization_is_separated_by_dimension() {
    let mut store = PersonalStore::new(key());
    record_prefer(
        &mut store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ContextBucket::En,
        [1, 2],
        0,
    );
    // Same query is active.
    assert!(
        lookup_prefer(
            &store,
            Direction::ToRu,
            "ghbdtn",
            "привет",
            ContextBucket::En,
            0
        )
        .active
    );
    // Different token, candidate, direction, context bucket, or case-sensitive junk.
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtm",
        "привет",
        ContextBucket::En,
        0,
    ));
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "приветик",
        ContextBucket::En,
        0,
    ));
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToEn,
        "ghbdtn",
        "привет",
        ContextBucket::En,
        0,
    ));
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ContextBucket::Ru,
        0,
    ));
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ContextBucket::Other,
        0,
    ));
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ContextBucket::Unknown,
        0,
    ));
}

#[test]
fn personal_forbidden_flags_and_invalid_tokens_are_ignored() {
    let mut store = PersonalStore::new(key());
    let base = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 1);

    let forbidden_variants = [
        EvidenceFlags {
            sensitive_surface: true,
            ..EvidenceFlags::explicit_user_edit()
        },
        EvidenceFlags {
            pasted: true,
            ..EvidenceFlags::explicit_user_edit()
        },
        EvidenceFlags {
            lng_injected_output: true,
            ..EvidenceFlags::explicit_user_edit()
        },
        EvidenceFlags {
            command_or_code: true,
            ..EvidenceFlags::explicit_user_edit()
        },
    ];
    for flags in forbidden_variants {
        let mut ev = base;
        ev.flags = flags;
        assert_eq!(
            store.record(&ev, 0),
            RecordOutcome::Ignored(IgnoreReason::ForbiddenEvidenceFlag)
        );
    }

    let mut missing_explicit = base;
    missing_explicit.flags = EvidenceFlags::default();
    assert_eq!(
        store.record(&missing_explicit, 0),
        RecordOutcome::Ignored(IgnoreReason::ExplicitEditMissing)
    );

    let mut both = base;
    both.flags = EvidenceFlags {
        explicit_user_edit: false,
        sensitive_surface: true,
        ..EvidenceFlags::default()
    };
    assert_eq!(
        store.record(&both, 0),
        RecordOutcome::Ignored(IgnoreReason::ForbiddenEvidenceFlag)
    );

    let bad_tokens = [
        "",
        " ",
        "two words",
        "word!",
        "abc123",
        "under_score",
        "naïve",
        "abcПривет",
        "😀",
    ];
    for bad in bad_tokens {
        let ev = prefer_event(Direction::ToRu, bad, "привет", ctx(), 2);
        assert_eq!(
            store.record(&ev, 0),
            RecordOutcome::Ignored(IgnoreReason::InvalidToken),
            "typed token {bad:?}"
        );
        let ev = prefer_event(Direction::ToRu, "ghbdtn", bad, ctx(), 3);
        assert_eq!(
            store.record(&ev, 0),
            RecordOutcome::Ignored(IgnoreReason::InvalidToken),
            "candidate token {bad:?}"
        );
        let ev = keep_event(Direction::ToRu, bad, ctx(), 4);
        assert_eq!(
            store.record(&ev, 0),
            RecordOutcome::Ignored(IgnoreReason::InvalidToken),
            "keep token {bad:?}"
        );
    }

    let oversized_ascii = "a".repeat(MAX_TOKEN_BYTES + 1);
    let oversized_cyrillic = "я".repeat(40);
    for bad in [oversized_ascii.as_str(), oversized_cyrillic.as_str()] {
        let ev = prefer_event(Direction::ToRu, "ghbdtn", bad, ctx(), 5);
        assert_eq!(
            store.record(&ev, 0),
            RecordOutcome::Ignored(IgnoreReason::InvalidToken)
        );
    }
    assert_eq!(store.len(), 0);
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        0,
    ));

    // Hard exclusions must not even decrement existing valid evidence.
    record_prefer(
        &mut store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [10, 11],
        0,
    );
    let before = lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 0);
    assert!(before.active);
    for flags in forbidden_variants {
        let mut ev = keep_event(Direction::ToRu, "ghbdtn", ctx(), 20);
        ev.flags = flags;
        assert_eq!(
            store.record(&ev, 0),
            RecordOutcome::Ignored(IgnoreReason::ForbiddenEvidenceFlag)
        );
    }
    let after = lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 0);
    assert_eq!(before, after);
    assert!((after.weight - 2.0).abs() < 1e-9);
}

#[test]
fn personal_conflicts_tie_and_repeated_reversals() {
    // Four Prefer events then two Keep events leave weights 2 vs 2: a tie.
    let mut tie_store = PersonalStore::new(key());
    record_prefer(
        &mut tie_store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [1, 2, 3, 4],
        0,
    );
    record_keep(&mut tie_store, Direction::ToRu, "ghbdtn", ctx(), [5, 6], 0);
    assert_eq!(tie_store.len(), 2);
    assert_inactive(&lookup_prefer(
        &tie_store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        0,
    ));

    // One more reversal makes Keep active with a bounded negative delta.
    let mut keep_store = tie_store;
    record_keep(&mut keep_store, Direction::ToRu, "ghbdtn", ctx(), [7], 0);
    let keep = lookup_prefer(&keep_store, Direction::ToRu, "ghbdtn", "привет", ctx(), 0);
    assert!(keep.active);
    assert_eq!(keep.kind, BiasKind::Keep);
    assert!((keep.weight - 2.0).abs() < 1e-9); // keep 3 - prefer 1
    assert_delta_bounds(&keep);

    // Repeated reversals can turn Keep back into an active Prefer.
    record_prefer(
        &mut keep_store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [8, 9],
        0,
    );
    let turned = lookup_prefer(&keep_store, Direction::ToRu, "ghbdtn", "привет", ctx(), 0);
    assert!(turned.active);
    assert_eq!(turned.kind, BiasKind::Prefer);
    // keep 3->2->1, prefer 1->2->3 => net 3 - 1 = 2.
    assert!((turned.weight - 2.0).abs() < 1e-9);
    assert_delta_bounds(&turned);

    // Alternating one-for-one never crosses the activation threshold.
    let mut alt = PersonalStore::new(key());
    record_prefer(&mut alt, Direction::ToRu, "ghbdtn", "привет", ctx(), [1], 0);
    record_keep(&mut alt, Direction::ToRu, "ghbdtn", ctx(), [2], 0);
    record_prefer(&mut alt, Direction::ToRu, "ghbdtn", "привет", ctx(), [3], 0);
    record_keep(&mut alt, Direction::ToRu, "ghbdtn", ctx(), [4], 0);
    assert_inactive(&lookup_prefer(
        &mut alt,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        0,
    ));

    // Two competing candidate preferences reduce each other.
    let mut competing = PersonalStore::new(key());
    record_prefer(
        &mut competing,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [1, 2, 3],
        0,
    );
    record_prefer(
        &mut competing,
        Direction::ToRu,
        "ghbdtn",
        "приветик",
        ctx(),
        [4, 5],
        0,
    );
    // Candidate A: weight 1 (3 - 2 conflicts), candidate B: weight 2.
    // B's net margin against A is 2 - 1 = 1, still active at the floor.
    let a = lookup_prefer(&competing, Direction::ToRu, "ghbdtn", "привет", ctx(), 0);
    let b = lookup_prefer(&competing, Direction::ToRu, "ghbdtn", "приветик", ctx(), 0);
    assert_inactive(&a);
    assert!(b.active);
    assert_eq!(b.kind, BiasKind::Prefer);
    assert!((b.weight - 1.0).abs() < 1e-9);
}

#[test]
fn personal_conflict_tie_between_candidates_returns_no_bias() {
    // Four Prefer A then two Prefer B on the same day: every B event
    // decrements A, leaving A=2 and B=2. Either candidate has net 0 against
    // the competing preference, so neither returns active bias.
    let mut store = PersonalStore::new(key());
    record_prefer(
        &mut store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [1, 2, 3, 4],
        0,
    );
    record_prefer(
        &mut store,
        Direction::ToRu,
        "ghbdtn",
        "приветик",
        ctx(),
        [5, 6],
        0,
    );
    assert_eq!(store.len(), 2);
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        0,
    ));
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "приветик",
        ctx(),
        0,
    ));

    // Pairwise candidate conflict: 3 Prefer A then 2 Prefer B leaves A=1
    // (sub-threshold) and B=2, whose net against A is only 1.0.
    let mut pair = PersonalStore::new(key());
    record_prefer(
        &mut pair,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [1, 2, 3],
        0,
    );
    record_prefer(
        &mut pair,
        Direction::ToRu,
        "ghbdtn",
        "приветик",
        ctx(),
        [4, 5],
        0,
    );
    assert_eq!(pair.len(), 2);
    assert_inactive(&lookup_prefer(
        &pair,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        0,
    ));
    let b = lookup_prefer(&pair, Direction::ToRu, "ghbdtn", "приветик", ctx(), 0);
    assert!(b.active);
    assert!((b.weight - 1.0).abs() < 1e-9);
}

// ---------------------------------------------------------------------------
// Decay, expiry, caps, eviction
// ---------------------------------------------------------------------------

#[test]
fn personal_decay_and_expiry() {
    let mut store = PersonalStore::new(key());
    record_prefer(
        &mut store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [1, 2],
        0,
    );

    let day0 = lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 0);
    assert!(day0.active);
    assert!((day0.weight - 2.0).abs() < 1e-9);

    // Half-life 30 days: weight 2 becomes 1.0, still at the active floor.
    let day30 = lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 30);
    assert!(day30.active);
    assert!((day30.weight - 1.0).abs() < 1e-9);
    assert!(day30.confidence < day0.confidence);
    assert!(day30.log10_delta < day0.log10_delta);

    // Just past half-life the decayed net falls below the floor: inactive.
    let day31 = lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 31);
    assert_inactive(&day31);

    // Still stored (not yet expired), but lookup ignores it after expiry.
    assert_eq!(store.len(), 1);
    let at_expiry = lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        EXPIRE_DAYS,
    );
    assert_inactive(&at_expiry);
    assert_eq!(store.prune(EXPIRE_DAYS - 1), 0);
    assert_eq!(store.prune(EXPIRE_DAYS), 1);
    assert_eq!(store.len(), 0);

    // Recording at a later day prunes stale entries automatically.
    let mut stale = PersonalStore::new(key());
    record_prefer(
        &mut stale,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [1, 2],
        0,
    );
    let fresh = prefer_event(Direction::ToEn, "руддщ", "hello", ContextBucket::Ru, 3);
    assert!(matches!(
        stale.record(&fresh, EXPIRE_DAYS + 5),
        RecordOutcome::Recorded { .. }
    ));
    assert_eq!(stale.len(), 1);
    assert_inactive(&lookup_prefer(
        &stale,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        EXPIRE_DAYS + 5,
    ));
}

#[test]
fn personal_weights_saturate_at_cap() {
    let mut store = PersonalStore::new(key());
    let mut last_weight = 0;
    for stamp in 0..(MAX_WEIGHT as u32 + 20) {
        let ev = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), stamp);
        match store.record(&ev, 0) {
            RecordOutcome::Recorded { weight } => {
                assert!(weight <= MAX_WEIGHT);
                last_weight = weight;
            }
            other => panic!("unexpected outcome {other:?}"),
        }
    }
    assert_eq!(last_weight, MAX_WEIGHT);
    let bias = lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 0);
    assert!(bias.active);
    assert_eq!(bias.kind, BiasKind::Prefer);
    assert!((bias.weight - MAX_WEIGHT as f64).abs() < 1e-9);
    assert!((bias.confidence - 1.0).abs() < 1e-9);
    assert!((bias.log10_delta - PREFER_LOG10_CAP).abs() < 1e-9);
    // Even after heavy decay, the cap holds.
    let late = lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 150);
    assert_delta_bounds(&late);
}

#[test]
fn personal_capacity_is_bounded_and_evicts_weakest_then_oldest() {
    let mut store = PersonalStore::new(key());
    let protected_candidate = synthetic_cyrillic(0);
    let protected_typed = synthetic_word(0, 'a');

    // Protected entry: weight 2 at day 1.
    record_prefer(
        &mut store,
        Direction::ToRu,
        &protected_typed,
        &protected_candidate,
        ctx(),
        [1, 2],
        1,
    );

    // Oldest weak entry: weight 1 at day 2.
    let oldest_typed = synthetic_word(1, 'a');
    let oldest_candidate = synthetic_cyrillic(1);
    let oldest_ev = prefer_event(Direction::ToRu, &oldest_typed, &oldest_candidate, ctx(), 3);
    assert!(matches!(
        store.record(&oldest_ev, 2),
        RecordOutcome::Recorded { weight: 1 }
    ));

    // Fill remaining capacity with weight-1 entries on the same day.
    for i in 2..MAX_ENTRIES {
        let typed = synthetic_word(i, 'b');
        let candidate = synthetic_cyrillic(i);
        let ev = prefer_event(Direction::ToRu, &typed, &candidate, ctx(), 100 + i as u32);
        assert!(matches!(
            store.record(&ev, 3),
            RecordOutcome::Recorded { weight: 1 }
        ));
        assert!(store.len() <= MAX_ENTRIES);
    }
    assert_eq!(store.len(), MAX_ENTRIES);

    // Inserting one more must evict the oldest weight-1 entry, not the
    // weight-2 protected entry.
    let extra_typed = synthetic_word(MAX_ENTRIES, 'c');
    let extra_candidate = synthetic_cyrillic(MAX_ENTRIES);
    let extra_ev = prefer_event(
        Direction::ToRu,
        &extra_typed,
        &extra_candidate,
        ctx(),
        999_999,
    );
    assert!(matches!(
        store.record(&extra_ev, 4),
        RecordOutcome::Recorded { weight: 1 }
    ));
    assert_eq!(store.len(), MAX_ENTRIES);

    // Protected weight-2 entry survived and is still active.
    let protected = lookup_prefer(
        &store,
        Direction::ToRu,
        &protected_typed,
        &protected_candidate,
        ctx(),
        4,
    );
    assert!(protected.active);
    assert_eq!(protected.kind, BiasKind::Prefer);

    // Oldest weak entry was evicted: replaying its old stamp 3 is rejected by
    // the persisted global high-water mark even though the entry is gone.
    assert_eq!(
        store.record(&oldest_ev, 4),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );
    assert_eq!(store.len(), MAX_ENTRIES);

    // A fresh stamp starts from weight 1 (inactive) instead of reaching 2.
    let again = prefer_event(
        Direction::ToRu,
        &oldest_typed,
        &oldest_candidate,
        ctx(),
        1_000_000,
    );
    assert_eq!(
        store.record(&again, 5),
        RecordOutcome::Recorded { weight: 1 }
    );
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        &oldest_typed,
        &oldest_candidate,
        ctx(),
        5,
    ));

    // Encoding a full store stays under the 64 KiB bound (32-byte header).
    assert_eq!(store.len(), MAX_ENTRIES);
    let bytes = store.encode().unwrap();
    assert!(bytes.len() <= MAX_SERIALIZED_BYTES);
    assert_eq!(bytes.len(), 32 + MAX_ENTRIES * 56 + 16);
}

#[test]
fn personal_stamp_high_water_blocks_replay_out_of_order_and_wrap() {
    let mut store = PersonalStore::new(key());
    let ev = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 42);
    assert_eq!(store.record(&ev, 0), RecordOutcome::Recorded { weight: 1 });
    // Other entries must use strictly greater global stamps.
    for stamp in 43..=45u32 {
        let typed = synthetic_word((stamp - 42) as usize, 'q');
        let candidate = synthetic_cyrillic((stamp - 42) as usize);
        let other = prefer_event(
            Direction::ToEn,
            &typed,
            &candidate,
            ContextBucket::Ru,
            stamp,
        );
        assert!(matches!(
            store.record(&other, 0),
            RecordOutcome::Recorded { weight: 1 }
        ));
    }
    assert_eq!(store.max_stamp(), Some(45));
    // Replays and out-of-order stamps (including stamps of other entries) are
    // rejected globally.
    for stale in [0u32, 1, 7, 41, 42, 43, 44, 45] {
        let replay = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), stale);
        assert_eq!(
            store.record(&replay, 0),
            RecordOutcome::Ignored(IgnoreReason::DuplicateStamp),
            "stale stamp {stale}"
        );
    }
    assert_eq!(store.len(), 4);
    // Only a strictly greater stamp advances the high-water mark.
    let next = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 46);
    assert_eq!(
        store.record(&next, 0),
        RecordOutcome::Recorded { weight: 2 }
    );
    assert_eq!(store.max_stamp(), Some(46));
    assert_eq!(
        store.record(&ev, 0),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );

    // 32-bit counter wrap: max stamp accepted once, wrapped stamps rejected,
    // so replay can never inflate weight. Host must reset/rotate at wrap.
    let mut wrap = PersonalStore::new(key());
    let max_ev = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), u32::MAX);
    assert_eq!(
        wrap.record(&max_ev, 0),
        RecordOutcome::Recorded { weight: 1 }
    );
    assert_eq!(wrap.max_stamp(), Some(u32::MAX));
    for wrapped in [0u32, 1, u32::MAX - 1, u32::MAX] {
        let replay = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), wrapped);
        assert_eq!(
            wrap.record(&replay, 0),
            RecordOutcome::Ignored(IgnoreReason::DuplicateStamp),
            "wrapped stamp {wrapped}"
        );
    }
    assert_inactive(&lookup_prefer(
        &wrap,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        0,
    ));

    // Reset clears the replay floor and entries so the host can restart its
    // counter after exhaustion (documented host contract).
    let mut restarted = wrap;
    restarted.reset();
    assert_eq!(restarted.max_stamp(), None);
    assert!(restarted.is_empty());
    let fresh = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 0);
    assert_eq!(
        restarted.record(&fresh, 0),
        RecordOutcome::Recorded { weight: 1 }
    );
    assert_eq!(restarted.max_stamp(), Some(0));
}

#[test]
fn personal_global_stamp_blocks_replay_after_conflict_and_prune_removal() {
    // Conflict removes the Prefer entry; replaying its old stamps must not
    // resurrect it or re-increment any weight.
    let mut store = PersonalStore::new(key());
    record_prefer(
        &mut store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [1, 2],
        0,
    );
    assert!(lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 0).active);
    record_keep(&mut store, Direction::ToRu, "ghbdtn", ctx(), [3, 4], 0);
    assert_eq!(store.len(), 1, "prefer entry removed by conflict");
    assert_eq!(store.max_stamp(), Some(4));
    let keep_before = lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 0);
    assert_eq!(keep_before.kind, BiasKind::Keep);
    for old in [1u32, 2, 3, 4] {
        let replay = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), old);
        assert_eq!(
            store.record(&replay, 0),
            RecordOutcome::Ignored(IgnoreReason::DuplicateStamp),
            "replay stamp {old} after conflict removal"
        );
    }
    assert_eq!(store.len(), 1);
    assert_eq!(
        lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 0),
        keep_before
    );
    // A new stamp works, but starts from weight 1 (no resurrected weight).
    let fresh = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 5);
    assert_eq!(
        store.record(&fresh, 0),
        RecordOutcome::Recorded { weight: 1 }
    );
    assert_eq!(store.max_stamp(), Some(5));

    // Prune removes an entry; its stamps stay below the persisted global mark.
    let mut pruned = PersonalStore::new(key());
    record_prefer(
        &mut pruned,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [10, 11],
        0,
    );
    assert_eq!(pruned.prune(EXPIRE_DAYS), 1);
    assert!(pruned.is_empty());
    assert_eq!(pruned.max_stamp(), Some(11));
    for old in [10u32, 11] {
        let replay = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), old);
        assert_eq!(
            pruned.record(&replay, EXPIRE_DAYS + 1),
            RecordOutcome::Ignored(IgnoreReason::DuplicateStamp),
            "replay stamp {old} after prune"
        );
    }
    assert!(pruned.is_empty());
    // Survives encode/decode: the replay floor is persisted in the header.
    let bytes = pruned.encode().unwrap();
    let (mut decoded, _) = PersonalStore::decode(&key(), &bytes).unwrap();
    assert_eq!(decoded.max_stamp(), Some(11));
    let replay = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 11);
    assert_eq!(
        decoded.record(&replay, EXPIRE_DAYS + 1),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );
    let fresh = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 12);
    assert_eq!(
        decoded.record(&fresh, EXPIRE_DAYS + 1),
        RecordOutcome::Recorded { weight: 1 }
    );
    assert_inactive(&lookup_prefer(
        &decoded,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        EXPIRE_DAYS + 1,
    ));
}

#[test]
fn personal_corrected_to_same_normalized_token_is_rejected() {
    let mut store = PersonalStore::new(key());
    // Same token after normalization, different raw casing/spacing-free form.
    for (typed, candidate) in [
        ("ghbdtn", "ghbdtn"),
        ("Ghbdtn", "GHBDTN"),
        ("привет", "ПРИВЕТ"),
    ] {
        let ev = prefer_event(Direction::ToRu, typed, candidate, ctx(), 1);
        assert_eq!(
            store.record(&ev, 0),
            RecordOutcome::Ignored(IgnoreReason::CandidateEqualsTyped)
        );
        let ev2 = prefer_event(Direction::ToRu, typed, candidate, ctx(), 2);
        assert_eq!(
            store.record(&ev2, 0),
            RecordOutcome::Ignored(IgnoreReason::CandidateEqualsTyped)
        );
    }
    assert_eq!(store.len(), 0);
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "GHBDTN",
        ctx(),
        0,
    ));
    // A genuinely different candidate still learns.
    let different = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 10);
    assert_eq!(
        store.record(&different, 0),
        RecordOutcome::Recorded { weight: 1 }
    );
}

#[test]
fn personal_event_and_evidence_debug_redact_raw_tokens() {
    let typed = "ZxqwyvRawTyped";
    let candidate = "ПриветСекрет";
    let corrected = prefer_event(Direction::ToRu, typed, candidate, ContextBucket::En, 123);
    let corrected_dbg = format!("{corrected:?}");
    assert!(
        !corrected_dbg.contains(typed),
        "leaked typed: {corrected_dbg}"
    );
    assert!(
        !corrected_dbg.contains(candidate),
        "leaked candidate: {corrected_dbg}"
    );
    assert!(!corrected_dbg.contains("Zxqwyv"));
    assert!(!corrected_dbg.contains("ПриветСекрет"));
    assert!(corrected_dbg.contains("CorrectedTo"));
    assert!(corrected_dbg.contains("typed_bytes"));
    assert!(corrected_dbg.contains("candidate_bytes"));
    assert!(corrected_dbg.contains("independent_stamp: 123"));

    let corrected_evidence = PersonalEvidence::CorrectedTo {
        typed_token: typed,
        candidate_output: candidate,
    };
    let evidence_dbg = format!("{corrected_evidence:?}");
    assert!(!evidence_dbg.contains(typed));
    assert!(!evidence_dbg.contains(candidate));
    assert!(evidence_dbg.contains("CorrectedTo"));

    let keep = keep_event(Direction::ToEn, "РуддщСекрет", ContextBucket::Ru, 77);
    let keep_dbg = format!("{keep:?}");
    assert!(!keep_dbg.contains("РуддщСекрет"));
    assert!(keep_dbg.contains("RevertedToTyped"));
    assert!(keep_dbg.contains("typed_bytes"));
    let keep_evidence = PersonalEvidence::RevertedToTyped {
        typed_token: "РуддщСекрет",
    };
    let keep_evidence_dbg = format!("{keep_evidence:?}");
    assert!(!keep_evidence_dbg.contains("РуддщСекрет"));
    assert!(keep_evidence_dbg.contains("RevertedToTyped"));
}

#[test]
fn personal_now_day_rollback_is_treated_as_expiry_no_freeze_or_gain() {
    let mut store = PersonalStore::new(key());
    record_prefer(
        &mut store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [1, 2],
        100,
    );
    assert!(lookup_prefer(&store, Direction::ToRu, "ghbdtn", "привет", ctx(), 100).active);

    // Rollback lookup must not freeze at full weight: entry is conservatively
    // treated as expired/inactive.
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        50,
    ));
    assert_eq!(store.len(), 1);

    // A rolled-back record prunes future-dated entries; new event starts at
    // weight 1 (no carried-over weight, no gain, no freeze).
    let ev = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 3);
    assert_eq!(store.record(&ev, 50), RecordOutcome::Recorded { weight: 1 });
    assert_eq!(store.len(), 1);
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        50,
    ));
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        100,
    ));

    // prune explicitly drops future-dated entries.
    let mut store2 = PersonalStore::new(key());
    record_prefer(
        &mut store2,
        Direction::ToRu,
        "ghbdtn",
        "привет",
        ctx(),
        [1, 2],
        100,
    );
    assert_eq!(store2.prune(99), 1);
    assert_eq!(store2.len(), 0);
}

#[test]
fn personal_eviction_uses_effective_decayed_weight() {
    let mut store = PersonalStore::new(key());
    let stale_typed = synthetic_word(0, 's');
    let stale_candidate = synthetic_cyrillic(0);
    // Weight 2 recorded at day 0; by day 100 effective weight is ~0.198.
    record_prefer(
        &mut store,
        Direction::ToRu,
        &stale_typed,
        &stale_candidate,
        ctx(),
        [1, 2],
        0,
    );
    // Fill remaining capacity with weight-1 entries recorded at day 100
    // (effective weight 1.0, stronger than the decayed weight-2 entry).
    for i in 1..MAX_ENTRIES {
        let typed = synthetic_word(i, 't');
        let candidate = synthetic_cyrillic(i);
        let ev = prefer_event(Direction::ToRu, &typed, &candidate, ctx(), 10 + i as u32);
        assert!(matches!(
            store.record(&ev, 100),
            RecordOutcome::Recorded { weight: 1 }
        ));
    }
    assert_eq!(store.len(), MAX_ENTRIES);

    // Insertion at day 100 evicts the decayed entry despite its higher stored
    // weight, because its effective weight is lowest.
    let extra_typed = synthetic_word(MAX_ENTRIES, 'u');
    let extra_candidate = synthetic_cyrillic(MAX_ENTRIES);
    let extra = prefer_event(
        Direction::ToRu,
        &extra_typed,
        &extra_candidate,
        ctx(),
        999_999,
    );
    assert!(matches!(
        store.record(&extra, 100),
        RecordOutcome::Recorded { weight: 1 }
    ));
    assert_eq!(store.len(), MAX_ENTRIES);

    // If the stale entry survived, one more event would make weight 3 and
    // active. Since it was evicted, the event starts at weight 1 (inactive).
    let re_add = prefer_event(
        Direction::ToRu,
        &stale_typed,
        &stale_candidate,
        ctx(),
        1_000_000,
    );
    assert_eq!(
        store.record(&re_add, 100),
        RecordOutcome::Recorded { weight: 1 }
    );
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        &stale_typed,
        &stale_candidate,
        ctx(),
        100,
    ));
}

// ---------------------------------------------------------------------------
// Serialization and recovery
// ---------------------------------------------------------------------------

fn populated_store() -> PersonalStore {
    let mut store = PersonalStore::new(key());
    record_prefer(
        &mut store,
        Direction::ToRu,
        "Zxqwyv",
        "ПриветМир",
        ContextBucket::En,
        [101, 102, 103],
        20,
    );
    record_keep(
        &mut store,
        Direction::ToEn,
        "РуддщЦщкдв",
        ContextBucket::Ru,
        [201, 202],
        21,
    );
    store
}

#[test]
fn personal_roundtrip_is_deterministic_and_leaks_no_raw_tokens() {
    let store = populated_store();
    let bytes1 = store.encode().unwrap();
    let bytes2 = store.encode().unwrap();
    assert_eq!(bytes1, bytes2);
    assert!(bytes1.len() <= MAX_SERIALIZED_BYTES);
    assert_eq!(&bytes1[0..8], b"LNGPERS\0");
    assert_eq!(u16::from_le_bytes([bytes1[8], bytes1[9]]), SCHEMA_VERSION);
    assert_eq!(u16::from_le_bytes([bytes1[10], bytes1[11]]), 2);
    // Schema v3 header: global max_stamp=202, has_stamp=1, reserved zero.
    assert_eq!(
        u32::from_le_bytes([bytes1[12], bytes1[13], bytes1[14], bytes1[15]]),
        202
    );
    assert_eq!(bytes1[16], 1);
    assert!(bytes1[17..24].iter().all(|&b| b == 0));
    assert_eq!(store.max_stamp(), Some(202));

    // Raw tokens in original or case-folded form must not appear.
    for probe in [
        "Zxqwyv",
        "zxqwyv",
        "ПриветМир",
        "приветмир",
        "РуддщЦщкдв",
        "руддщцщкдв",
    ] {
        let needle = probe.as_bytes();
        assert!(
            !bytes1.windows(needle.len()).any(|w| w == needle),
            "serialized store leaked raw token {probe:?}"
        );
    }
    // The raw key must not be embedded.
    assert!(!bytes1.windows(KEY_BYTES.len()).any(|w| w == KEY_BYTES));

    let (decoded, status) = PersonalStore::decode(&key(), &bytes1).unwrap();
    assert_eq!(
        status,
        DecodeStatus {
            schema_version: SCHEMA_VERSION,
            entries: 2,
            migrated_from: None,
        }
    );
    assert_eq!(decoded.encode().unwrap(), bytes1);
    assert_eq!(decoded.len(), 2);
    assert_eq!(decoded.max_stamp(), Some(202));
    // Old stamps remain rejected after decode.
    let mut decoded = decoded;
    assert_eq!(
        decoded.record(
            &prefer_event(
                Direction::ToRu,
                "zxqwyv",
                "приветмир",
                ContextBucket::En,
                103,
            ),
            20,
        ),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );
    assert_eq!(decoded.len(), 2);

    let prefer = lookup_prefer(
        &decoded,
        Direction::ToRu,
        "zxqwyv",
        "приветмир",
        ContextBucket::En,
        20,
    );
    assert!(prefer.active);
    assert_eq!(prefer.kind, BiasKind::Prefer);
    assert!((prefer.weight - 3.0).abs() < 1e-9);
    let keep = lookup_prefer(
        &decoded,
        Direction::ToEn,
        "руддщцщкдв",
        "whatever",
        ContextBucket::Ru,
        21,
    );
    assert!(keep.active);
    assert_eq!(keep.kind, BiasKind::Keep);
    assert!((keep.weight - 2.0).abs() < 1e-9);

    // Empty store roundtrip (32-byte header + 16-byte tag).
    let empty = PersonalStore::new(key());
    assert_eq!(empty.max_stamp(), None);
    let empty_bytes = empty.encode().unwrap();
    assert_eq!(empty_bytes.len(), 32 + 16);
    assert_eq!(empty_bytes[16], 0);
    assert_eq!(
        u32::from_le_bytes([
            empty_bytes[12],
            empty_bytes[13],
            empty_bytes[14],
            empty_bytes[15]
        ]),
        0
    );
    let (decoded_empty, status) = PersonalStore::decode(&key(), &empty_bytes).unwrap();
    assert!(decoded_empty.is_empty());
    assert_eq!(decoded_empty.max_stamp(), None);
    assert_eq!(status.entries, 0);
}

#[test]
fn personal_decode_errors_are_typed_and_clean() {
    let store = populated_store();
    let good = store.encode().unwrap();

    // Wrong key on a valid file: tag fails and fingerprint mismatches =>
    // WrongKey classification (non-destructive; caller keeps the file).
    assert_eq!(
        PersonalStore::decode(&other_key(), &good).unwrap_err(),
        PersonalError::WrongKey
    );
    // A corrupt fingerprint byte with the right key follows the same
    // mismatch path and is also classified WrongKey (ambiguity documented).
    let mut corrupt_fp = good.clone();
    corrupt_fp[24] ^= 0x01;
    assert_eq!(
        PersonalStore::decode(&key(), &corrupt_fp).unwrap_err(),
        PersonalError::WrongKey
    );
    assert_eq!(
        PersonalStore::decode(&PersonalKey::zero(), &good).unwrap_err(),
        PersonalError::Disabled
    );
    let disabled = PersonalStore::new(PersonalKey::zero());
    assert!(disabled.is_disabled());
    assert_eq!(disabled.encode(), Err(PersonalError::Disabled));
    assert_inactive(&lookup_prefer(
        &disabled,
        Direction::ToRu,
        "zxqwyv",
        "приветмир",
        ContextBucket::En,
        20,
    ));

    // Checksum mismatch by flipping payload or MAC bytes.
    let mut flipped_mac = good.clone();
    let last = flipped_mac.len() - 1;
    flipped_mac[last] ^= 0x80;
    assert_eq!(
        PersonalStore::decode(&key(), &flipped_mac).unwrap_err(),
        PersonalError::ChecksumMismatch
    );
    let mut flipped_payload = good.clone();
    flipped_payload[32 + 33] ^= 0x01;
    assert_eq!(
        PersonalStore::decode(&key(), &flipped_payload).unwrap_err(),
        PersonalError::ChecksumMismatch
    );

    // Bad magic.
    let mut bad_magic = good.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        PersonalStore::decode(&key(), &bad_magic).unwrap_err(),
        PersonalError::BadMagic
    );

    // Schema v0, superseded v1/v2, and unknown/future versions.
    for version in [0u16, 1, 2, 4, 7, u16::MAX] {
        let mut bad_version = good.clone();
        bad_version[8..10].copy_from_slice(&version.to_le_bytes());
        assert_eq!(
            PersonalStore::decode(&key(), &bad_version).unwrap_err(),
            PersonalError::UnsupportedVersion(version)
        );
    }

    // Truncation at header, body, and MAC boundaries (32-byte header).
    for len in [0usize, 1, 31, 39, 40, 47, good.len() - 1, good.len() - 16] {
        let err = PersonalStore::decode(&key(), &good[..len]).unwrap_err();
        assert!(
            matches!(err, PersonalError::Truncated { .. }),
            "len {len} gave {err:?}"
        );
    }

    // Trailing bytes are rejected strictly.
    let mut trailing = good.clone();
    trailing.push(0);
    assert_eq!(
        PersonalStore::decode(&key(), &trailing).unwrap_err(),
        PersonalError::TrailingBytes {
            expected: good.len(),
            actual: good.len() + 1,
        }
    );

    // Oversized input.
    let huge = vec![0u8; MAX_SERIALIZED_BYTES + 1];
    assert_eq!(
        PersonalStore::decode(&key(), &huge).unwrap_err(),
        PersonalError::TooLarge {
            len: MAX_SERIALIZED_BYTES + 1
        }
    );

    // Invalid entry count in header (even with valid magic/version).
    let mut bad_count = good.clone();
    bad_count[10..12].copy_from_slice(&((MAX_ENTRIES as u16) + 1).to_le_bytes());
    assert_eq!(
        PersonalStore::decode(&key(), &bad_count).unwrap_err(),
        PersonalError::InvalidCount { count: 513 }
    );
}

#[test]
fn personal_reset_clears_entries_and_keeps_key() {
    let mut store = populated_store();
    assert_eq!(store.len(), 2);
    assert_eq!(store.max_stamp(), Some(202));
    store.reset();
    assert!(store.is_empty());
    assert_eq!(store.len(), 0);
    assert_eq!(store.max_stamp(), None);
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "zxqwyv",
        "приветмир",
        ContextBucket::En,
        20,
    ));
    // Key is retained and the global replay floor is cleared so the host can
    // restart its counter; lower stamps after reset are accepted.
    record_prefer(
        &mut store,
        Direction::ToRu,
        "zxqwyv",
        "приветмир",
        ContextBucket::En,
        [5, 6],
        20,
    );
    assert_eq!(store.max_stamp(), Some(6));
    let replay = prefer_event(Direction::ToRu, "zxqwyv", "приветмир", ContextBucket::En, 6);
    assert_eq!(
        store.record(&replay, 20),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );
    let next = prefer_event(Direction::ToRu, "zxqwyv", "приветмир", ContextBucket::En, 7);
    assert_eq!(
        store.record(&next, 20),
        RecordOutcome::Recorded { weight: 3 }
    );
    assert_eq!(store.max_stamp(), Some(7));
    assert!(
        lookup_prefer(
            &store,
            Direction::ToRu,
            "zxqwyv",
            "приветмир",
            ContextBucket::En,
            20
        )
        .active
    );
    let bytes = store.encode().unwrap();
    let (decoded, _) = PersonalStore::decode(&key(), &bytes).unwrap();
    assert_eq!(decoded.len(), 1);
}

#[test]
fn personal_normalize_token_contract() {
    assert_eq!(normalize_token("Hello").as_deref(), Some("hello"));
    assert_eq!(normalize_token("ПРИВЕТ").as_deref(), Some("привет"));
    assert_eq!(normalize_token("ёЖик").as_deref(), Some("ёжик"));
    assert_eq!(normalize_token(""), None);
    assert_eq!(normalize_token("a b"), None);
    assert_eq!(normalize_token("a-b"), None);
    assert_eq!(normalize_token("123"), None);
    assert_eq!(normalize_token("abcПривет"), None);
    assert_eq!(normalize_token(&"z".repeat(MAX_TOKEN_BYTES + 1)), None);
    let bias = PersonalBias::none();
    assert_inactive(&bias);
    assert_eq!(ACTIVE_EVIDENCE_THRESHOLD, 2);
}

// ---------------------------------------------------------------------------
// File helpers: atomic replacement, crash leftovers, recovery
// ---------------------------------------------------------------------------

static DIR_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "lng-personal-v10-{}-{}-{}",
            tag,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn temp_leftovers(dir: &Path, stem: &str) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with(&format!(".{stem}.lngtmp-")))
                .unwrap_or(false)
        })
        .collect()
}

#[test]
fn personal_save_atomic_and_load_or_recover_roundtrip_and_replace() {
    let dir = TempDir::new("roundtrip");
    let path = dir.path().join("personal.bin");

    // Missing file -> fresh empty store.
    let (empty, status) = PersonalStore::load_or_recover(&key(), &path);
    assert!(matches!(status, LoadStatus::Fresh));
    assert!(empty.is_empty());

    // Save and load.
    let store1 = populated_store();
    store1.save_atomic(&path).unwrap();
    let on_disk = fs::read(&path).unwrap();
    assert_eq!(on_disk, store1.encode().unwrap());
    assert!(on_disk.len() <= MAX_SERIALIZED_BYTES);
    assert!(temp_leftovers(dir.path(), "personal.bin").is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "personal store file should be mode 0600");
    }

    let (loaded, status) = PersonalStore::load_or_recover(&key(), &path);
    assert!(matches!(
        status,
        LoadStatus::Loaded(DecodeStatus { entries: 2, .. })
    ));
    assert!(
        lookup_prefer(
            &loaded,
            Direction::ToRu,
            "zxqwyv",
            "приветмир",
            ContextBucket::En,
            20
        )
        .active
    );

    // Replace with a different store atomically.
    let mut replacement = PersonalStore::new(key());
    record_prefer(
        &mut replacement,
        Direction::ToEn,
        "Ghbdtn",
        "Hello",
        ContextBucket::Unknown,
        [1, 2, 3],
        50,
    );
    replacement.save_atomic(&path).unwrap();
    assert!(temp_leftovers(dir.path(), "personal.bin").is_empty());
    let (loaded2, status) = PersonalStore::load_or_recover(&key(), &path);
    assert!(matches!(
        status,
        LoadStatus::Loaded(DecodeStatus { entries: 1, .. })
    ));
    assert_inactive(&lookup_prefer(
        &loaded2,
        Direction::ToRu,
        "zxqwyv",
        "приветмир",
        ContextBucket::En,
        50,
    ));
    let bias = lookup_prefer(
        &loaded2,
        Direction::ToEn,
        "ghbdtn",
        "hello",
        ContextBucket::Unknown,
        50,
    );
    assert!(bias.active);
    assert_eq!(bias.kind, BiasKind::Prefer);
    assert!((bias.weight - 3.0).abs() < 1e-9);

    // Oversized atomic_write is rejected without creating the destination.
    let big_path = dir.path().join("big.bin");
    let too_big = vec![0u8; MAX_SERIALIZED_BYTES + 1];
    let err = atomic_write(&big_path, &too_big).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    assert!(!big_path.exists());
    assert!(temp_leftovers(dir.path(), "big.bin").is_empty());
}

#[test]
fn personal_atomic_replace_callback_failure_cleans_temp_and_preserves_dest() {
    let dir = TempDir::new("callback");
    let path = dir.path().join("cb.bin");
    fs::write(&path, b"old-destination").unwrap();
    let payload = populated_store().encode().unwrap();

    let mut seen_temp: Option<PathBuf> = None;
    let err = atomic_write_with(&path, &payload, |temp, destination| {
        seen_temp = Some(temp.to_path_buf());
        assert_eq!(destination, path.as_path());
        assert_eq!(fs::read(temp).unwrap(), payload);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(temp).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "temp file should be mode 0600");
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "injected replace failure",
        ))
    })
    .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::Other);
    let temp = seen_temp.expect("callback should have observed temp path");
    assert!(!temp.exists(), "temp must be removed after replace failure");
    assert!(temp_leftovers(dir.path(), "cb.bin").is_empty());
    assert_eq!(fs::read(&path).unwrap(), b"old-destination");

    // Host callback through PersonalStore::save_atomic_with.
    let store = populated_store();
    let mut seen_second: Option<PathBuf> = None;
    let err = store
        .save_atomic_with(&path, |temp, _destination| {
            seen_second = Some(temp.to_path_buf());
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "host replace failed",
            ))
        })
        .unwrap_err();
    assert!(matches!(
        err,
        PersonalError::Io(ref e) if e.kind() == std::io::ErrorKind::PermissionDenied
    ));
    assert!(!seen_second.unwrap().exists());
    assert!(temp_leftovers(dir.path(), "cb.bin").is_empty());
    assert_eq!(fs::read(&path).unwrap(), b"old-destination");

    // A successful host callback replaces the destination.
    store
        .save_atomic_with(&path, |temp, destination| fs::rename(temp, destination))
        .unwrap();
    assert!(temp_leftovers(dir.path(), "cb.bin").is_empty());
    let (loaded, status) = PersonalStore::load_or_recover(&key(), &path);
    assert!(matches!(
        status,
        LoadStatus::Loaded(DecodeStatus { entries: 2, .. })
    ));
    assert_eq!(loaded.len(), 2);
}

#[test]
fn personal_atomic_replace_callback_ok_without_move_and_panic_cleanup() {
    let dir = TempDir::new("callback-ok");
    let path = dir.path().join("ok.bin");
    fs::write(&path, b"old-destination").unwrap();
    let payload = populated_store().encode().unwrap();

    // Callback claims success but leaves the temp file in place: must report
    // an error, remove the temp file, and leave destination unchanged.
    let mut seen_temp: Option<PathBuf> = None;
    let err = atomic_write_with(&path, &payload, |temp, _destination| {
        seen_temp = Some(temp.to_path_buf());
        Ok(())
    })
    .unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::Other);
    let temp = seen_temp.expect("callback should have observed temp path");
    assert!(!temp.exists(), "leftover temp must be removed");
    assert!(temp_leftovers(dir.path(), "ok.bin").is_empty());
    assert_eq!(fs::read(&path).unwrap(), b"old-destination");

    // Panicking callback: catch_unwind guard removes temp and resumes panic.
    let mut seen_panic: Option<PathBuf> = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = atomic_write_with(&path, &payload, |temp, _destination| {
            seen_panic = Some(temp.to_path_buf());
            panic!("injected replace panic");
        });
    }));
    assert!(result.is_err());
    let temp = seen_panic.expect("panicking callback should have observed temp");
    assert!(!temp.exists(), "temp must be removed on callback panic");
    assert!(temp_leftovers(dir.path(), "ok.bin").is_empty());
    assert_eq!(fs::read(&path).unwrap(), b"old-destination");
}

#[test]
fn personal_platform_replace_failure_cleans_temp() {
    let dir = TempDir::new("renamefail");
    // Destination is a non-empty directory so the platform replace must fail.
    let destination = dir.path().join("destination.bin");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("keep.txt"), b"keep").unwrap();
    let payload = populated_store().encode().unwrap();

    let err = atomic_write(&destination, &payload).unwrap_err();
    let _ = err;
    assert!(destination.is_dir());
    assert_eq!(fs::read(destination.join("keep.txt")).unwrap(), b"keep");
    assert!(
        temp_leftovers(dir.path(), "destination.bin").is_empty(),
        "temp file must be cleaned up after replace failure"
    );

    // save_atomic surfaces the replacement failure as PersonalError::Io.
    let store = populated_store();
    let err = store.save_atomic(&destination).unwrap_err();
    assert!(matches!(err, PersonalError::Io(_)));
    assert!(temp_leftovers(dir.path(), "destination.bin").is_empty());
}

#[test]
fn personal_crash_leftover_temp_is_ignored() {
    let dir = TempDir::new("crash");
    let path = dir.path().join("personal.bin");
    let store = populated_store();
    store.save_atomic(&path).unwrap();

    // Simulate a crashed writer leaving a partial temp sibling.
    let leftover = dir.path().join(".personal.bin.lngtmp-999999-0");
    fs::write(&leftover, b"partial garbage tokens zxqwyv").unwrap();
    let (loaded, status) = PersonalStore::load_or_recover(&key(), &path);
    assert!(matches!(status, LoadStatus::Loaded(_)));
    assert_eq!(loaded.len(), 2);
    assert!(
        lookup_prefer(
            &loaded,
            Direction::ToRu,
            "zxqwyv",
            "приветмир",
            ContextBucket::En,
            20
        )
        .active
    );
    assert!(
        leftover.exists(),
        "loader must ignore, not execute temp files"
    );

    // No main file, only a leftover temp: still fresh, temp ignored.
    let dir2 = TempDir::new("crash-only");
    let path2 = dir2.path().join("personal.bin");
    fs::write(dir2.path().join(".personal.bin.lngtmp-123-7"), b"junk").unwrap();
    let (empty, status) = PersonalStore::load_or_recover(&key(), &path2);
    assert!(matches!(status, LoadStatus::Fresh));
    assert!(empty.is_empty());

    // A later save succeeds even with the stale sibling present.
    store.save_atomic(&path2).unwrap();
    let (loaded2, status2) = PersonalStore::load_or_recover(&key(), &path2);
    assert!(matches!(
        status2,
        LoadStatus::Loaded(DecodeStatus { entries: 2, .. })
    ));
    assert_eq!(loaded2.len(), 2);
}

#[test]
fn personal_load_or_recover_handles_corruption_truncation_version_and_size() {
    let dir = TempDir::new("recover");
    let valid_store = populated_store();
    let valid = valid_store.encode().unwrap();

    // Garbage / bad magic.
    let p_garbage = dir.path().join("garbage.bin");
    fs::write(&p_garbage, vec![b'X'; 64]).unwrap();
    let (store, status) = PersonalStore::load_or_recover(&key(), &p_garbage);
    assert!(store.is_empty());
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::BadMagic)
    ));
    assert!(!p_garbage.exists(), "corrupt main should be quarantined");
    assert!(dir.path().join(".garbage.bin.corrupt").exists());

    // Truncated main.
    let p_trunc = dir.path().join("trunc.bin");
    fs::write(&p_trunc, &valid[..valid.len() - 5]).unwrap();
    let (store, status) = PersonalStore::load_or_recover(&key(), &p_trunc);
    assert!(store.is_empty());
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::Truncated { .. })
    ));
    assert!(!p_trunc.exists());
    assert!(dir.path().join(".trunc.bin.corrupt").exists());

    // Trailing bytes.
    let p_trail = dir.path().join("trail.bin");
    let mut trailing = valid.clone();
    trailing.extend_from_slice(b"EXTRA");
    fs::write(&p_trail, &trailing).unwrap();
    let (store, status) = PersonalStore::load_or_recover(&key(), &p_trail);
    assert!(store.is_empty());
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::TrailingBytes { .. })
    ));
    assert!(!p_trail.exists());

    // Unsupported versions: v0, superseded v1/v2, and future v9 are preserved
    // under clearly named `.unsupported-vN` files (never `.corrupt`) and
    // reported distinctly.
    for (name, version) in [
        ("v0.bin", 0u16),
        ("v1.bin", 1u16),
        ("v2.bin", 2u16),
        ("v9.bin", 9u16),
    ] {
        let path = dir.path().join(name);
        let mut bytes = valid.clone();
        bytes[8..10].copy_from_slice(&version.to_le_bytes());
        fs::write(&path, &bytes).unwrap();
        let (store, status) = PersonalStore::load_or_recover(&key(), &path);
        assert!(store.is_empty());
        let expected_quarantine = dir.path().join(format!(".{name}.unsupported-v{version}"));
        match status {
            LoadStatus::UnsupportedVersion {
                version: got,
                quarantine,
            } => {
                assert_eq!(got, version);
                assert_eq!(quarantine.as_deref(), Some(expected_quarantine.as_path()));
            }
            other => panic!("unexpected status {other:?}"),
        }
        assert!(!path.exists());
        assert!(expected_quarantine.exists());
        assert!(fs::read(&expected_quarantine).unwrap() == bytes);
        assert!(!dir.path().join(format!(".{name}.corrupt")).exists());
    }

    // Integrity failure with matching fingerprint is corruption: preserved
    // under `.corrupt`, never `.unverified`.
    let p_mac = dir.path().join("mac.bin");
    let mut bad_mac = valid.clone();
    let mac_index = bad_mac.len() - 3;
    bad_mac[mac_index] ^= 0x40;
    fs::write(&p_mac, &bad_mac).unwrap();
    let (store, status) = PersonalStore::load_or_recover(&key(), &p_mac);
    assert!(store.is_empty());
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::ChecksumMismatch)
    ));
    assert!(!p_mac.exists());
    let corrupt = dir.path().join(".mac.bin.corrupt");
    assert!(corrupt.exists());
    assert_eq!(fs::read(&corrupt).unwrap(), bad_mac);
    assert!(!dir.path().join(".mac.bin.unverified").exists());

    // Corrupt payload byte with matching fingerprint: also `.corrupt`.
    let p_payload = dir.path().join("payload.bin");
    let mut bad_payload = valid.clone();
    bad_payload[32 + 33] ^= 0x04;
    fs::write(&p_payload, &bad_payload).unwrap();
    let (store, status) = PersonalStore::load_or_recover(&key(), &p_payload);
    assert!(store.is_empty());
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::ChecksumMismatch)
    ));
    assert!(!p_payload.exists());
    assert_eq!(
        fs::read(dir.path().join(".payload.bin.corrupt")).unwrap(),
        bad_payload
    );

    // Corrupt fingerprint byte with the right key mismatches the fingerprint:
    // non-destructive WrongKey/unverified — main file is left in place and no
    // quarantine is created (ambiguity with wrong key documented).
    let p_fp = dir.path().join("fp.bin");
    let mut bad_fp = valid.clone();
    bad_fp[24] ^= 0x01;
    fs::write(&p_fp, &bad_fp).unwrap();
    let (store, status) = PersonalStore::load_or_recover(&key(), &p_fp);
    assert!(store.is_empty());
    assert!(matches!(status, LoadStatus::WrongKey));
    assert_eq!(fs::read(&p_fp).unwrap(), bad_fp);
    assert!(!dir.path().join(".fp.bin.corrupt").exists());
    assert!(!dir.path().join(".fp.bin.unverified").exists());
    // Restoring the original file lets the rightful key load it again.
    fs::write(&p_fp, &valid).unwrap();
    let (recovered, status) = PersonalStore::load_or_recover(&key(), &p_fp);
    assert!(matches!(status, LoadStatus::Loaded(_)));
    assert_eq!(recovered.len(), 2);

    // Oversized main file (bounded read, then recovery).
    let p_big = dir.path().join("big.bin");
    fs::write(&p_big, vec![0u8; MAX_SERIALIZED_BYTES + 10]).unwrap();
    let (store, status) = PersonalStore::load_or_recover(&key(), &p_big);
    assert!(store.is_empty());
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::TooLarge { .. })
    ));
    assert!(!p_big.exists());

    // Empty file is truncated and recovered.
    let p_empty = dir.path().join("empty.bin");
    fs::write(&p_empty, b"").unwrap();
    let (store, status) = PersonalStore::load_or_recover(&key(), &p_empty);
    assert!(store.is_empty());
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::Truncated { .. })
    ));
    assert!(!p_empty.exists());
}

#[test]
fn personal_wrong_key_is_non_destructive_and_rightful_key_recovers() {
    let dir = TempDir::new("wrongkey");
    let path = dir.path().join("personal.bin");
    let store = populated_store();
    store.save_atomic(&path).unwrap();
    let original = fs::read(&path).unwrap();

    // Wrong key: integrity tag fails and stored fingerprint mismatches the
    // derived supplied-key fingerprint => WrongKey, non-destructive.
    assert_eq!(
        PersonalStore::decode(&other_key(), &original).unwrap_err(),
        PersonalError::WrongKey
    );
    let (loaded_wrong, status) = PersonalStore::load_or_recover(&other_key(), &path);
    assert!(loaded_wrong.is_empty());
    assert!(matches!(status, LoadStatus::WrongKey));
    assert_inactive(&lookup_prefer(
        &loaded_wrong,
        Direction::ToRu,
        "zxqwyv",
        "приветмир",
        ContextBucket::En,
        20,
    ));
    // Main file is completely untouched and no quarantine sibling exists.
    assert_eq!(fs::read(&path).unwrap(), original);
    let names: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["personal.bin".to_string()]);
    assert!(!dir.path().join(".personal.bin.unverified").exists());
    assert!(!dir.path().join(".personal.bin.corrupt").exists());

    // Immediate subsequent load with the rightful key recovers all entries.
    let (loaded_right, status) = PersonalStore::load_or_recover(&key(), &path);
    assert!(matches!(
        status,
        LoadStatus::Loaded(DecodeStatus { entries: 2, .. })
    ));
    assert_eq!(loaded_right.len(), 2);
    assert_eq!(loaded_right.max_stamp(), Some(202));
    assert!(
        lookup_prefer(
            &loaded_right,
            Direction::ToRu,
            "zxqwyv",
            "приветмир",
            ContextBucket::En,
            20
        )
        .active
    );
    let keep = lookup_prefer(
        &loaded_right,
        Direction::ToEn,
        "руддщцщкдв",
        "whatever",
        ContextBucket::Ru,
        21,
    );
    assert!(keep.active);
    assert_eq!(keep.kind, BiasKind::Keep);

    // Zero key never reads or writes.
    let original = fs::read(&path).unwrap();
    let (disabled, status) = PersonalStore::load_or_recover(&PersonalKey::zero(), &path);
    assert!(disabled.is_disabled());
    assert!(matches!(status, LoadStatus::Disabled));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        PersonalStore::new(PersonalKey::zero()).save_atomic(&path),
        Err(PersonalError::Disabled)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn personal_quarantine_preserves_prior_files_and_uses_clear_labels() {
    let dir = TempDir::new("quarantine");
    let path = dir.path().join("store.bin");
    let valid = populated_store().encode().unwrap();

    // Repeated structural corruption preserves each file under unique names.
    let first_corrupt = vec![b'A'; 64];
    fs::write(&path, &first_corrupt).unwrap();
    let (store, status) = PersonalStore::load_or_recover(&key(), &path);
    assert!(store.is_empty());
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::BadMagic)
    ));
    let q0 = dir.path().join(".store.bin.corrupt");
    assert_eq!(fs::read(&q0).unwrap(), first_corrupt);

    let second_corrupt = vec![b'B'; 64];
    fs::write(&path, &second_corrupt).unwrap();
    let (store, status) = PersonalStore::load_or_recover(&key(), &path);
    assert!(store.is_empty());
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::BadMagic)
    ));
    let q1 = dir.path().join(".store.bin.corrupt.1");
    assert_eq!(
        fs::read(&q0).unwrap(),
        first_corrupt,
        "prior quarantine kept"
    );
    assert_eq!(fs::read(&q1).unwrap(), second_corrupt);

    // Repeated future-schema files get unique `.unsupported-v42[.M]` names.
    for (i, version) in [42u16, 42u16].into_iter().enumerate() {
        let mut future = valid.clone();
        future[8..10].copy_from_slice(&version.to_le_bytes());
        future[24] ^= i as u8; // make the two preserved contents distinct
        fs::write(&path, &future).unwrap();
        let (store, status) = PersonalStore::load_or_recover(&key(), &path);
        assert!(store.is_empty());
        let expected = if i == 0 {
            dir.path().join(".store.bin.unsupported-v42")
        } else {
            dir.path().join(".store.bin.unsupported-v42.1")
        };
        match status {
            LoadStatus::UnsupportedVersion {
                version: got,
                quarantine,
            } => {
                assert_eq!(got, version);
                assert_eq!(quarantine.as_deref(), Some(expected.as_path()));
            }
            other => panic!("unexpected status {other:?}"),
        }
        assert_eq!(fs::read(&expected).unwrap(), future);
    }
    assert!(!dir.path().join(".store.bin.corrupt.2").exists());
    assert!(!dir
        .path()
        .join(".store.bin.unsupported-v42.corrupt")
        .exists());

    // Repeated integrity failures with matching fingerprint get unique
    // `.corrupt[.M]` names and never overwrite prior preserved files.
    let mac_path = dir.path().join("mac.bin");
    let mut bad1 = valid.clone();
    let last = bad1.len() - 1;
    bad1[last] ^= 1;
    fs::write(&mac_path, &bad1).unwrap();
    let (_, status) = PersonalStore::load_or_recover(&key(), &mac_path);
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::ChecksumMismatch)
    ));
    let c0 = dir.path().join(".mac.bin.corrupt");
    assert_eq!(fs::read(&c0).unwrap(), bad1);
    assert!(!dir.path().join(".mac.bin.unverified").exists());

    let mut bad2 = valid.clone();
    bad2[32 + 33] ^= 1;
    fs::write(&mac_path, &bad2).unwrap();
    let (_, status) = PersonalStore::load_or_recover(&key(), &mac_path);
    assert!(matches!(
        status,
        LoadStatus::Recovered(PersonalError::ChecksumMismatch)
    ));
    let c1 = dir.path().join(".mac.bin.corrupt.1");
    assert_eq!(fs::read(&c0).unwrap(), bad1, "prior corrupt file kept");
    assert_eq!(fs::read(&c1).unwrap(), bad2);
    assert!(!dir.path().join(".mac.bin.unverified").exists());
}
