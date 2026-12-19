//! Integration tests for the bounded, local-only personalization core.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use lng_core::personal::{
    atomic_write, normalize_token, BiasKind, ContextBucket, DecodeStatus, EvidenceFlags,
    IgnoreReason, LoadStatus, PersonalBias, PersonalError, PersonalEvent, PersonalEvidence,
    PersonalKey, PersonalStore, RecordOutcome, ACTIVE_EVIDENCE_THRESHOLD, EXPIRE_DAYS,
    KEEP_LOG10_CAP, MAX_ENTRIES, MAX_SERIALIZED_BYTES, MAX_TOKEN_BYTES, MAX_WEIGHT,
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
fn personal_duplicate_stamp_is_ignored_per_entry() {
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
    // An older stamp still in the bounded recent-stamp ring is also ignored.
    assert_eq!(
        store.record(&ev, 0),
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

    // Oldest weak entry was evicted: another event starts from weight 1
    // (inactive) instead of reaching weight 2.
    let again = prefer_event(
        Direction::ToRu,
        &oldest_typed,
        &oldest_candidate,
        ctx(),
        999_998,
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

    // Encoding a full store stays under the 64 KiB bound.
    assert_eq!(store.len(), MAX_ENTRIES);
    let bytes = store.encode().unwrap();
    assert!(bytes.len() <= MAX_SERIALIZED_BYTES);
    assert_eq!(bytes.len(), 24 + MAX_ENTRIES * 56 + 16);
}

#[test]
fn personal_stamp_ring_is_bounded_but_tracks_recent_duplicates() {
    let mut store = PersonalStore::new(key());
    // One valid event, then repeat the same stamp after unrelated entries.
    let ev = prefer_event(Direction::ToRu, "ghbdtn", "привет", ctx(), 42);
    assert_eq!(store.record(&ev, 0), RecordOutcome::Recorded { weight: 1 });
    for stamp in 1..=3u32 {
        let typed = synthetic_word(stamp as usize, 'q');
        let candidate = synthetic_cyrillic(stamp as usize);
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
    assert_eq!(
        store.record(&ev, 0),
        RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
    );
    assert_eq!(store.len(), 4);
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

    // Empty store roundtrip.
    let empty = PersonalStore::new(key());
    let empty_bytes = empty.encode().unwrap();
    assert_eq!(empty_bytes.len(), 24 + 16);
    let (decoded_empty, status) = PersonalStore::decode(&key(), &empty_bytes).unwrap();
    assert!(decoded_empty.is_empty());
    assert_eq!(status.entries, 0);
}

#[test]
fn personal_decode_errors_are_typed_and_clean() {
    let store = populated_store();
    let good = store.encode().unwrap();

    // Wrong key, zero key.
    assert_eq!(
        PersonalStore::decode(&other_key(), &good).unwrap_err(),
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
    flipped_payload[24 + 33] ^= 0x01;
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

    // Schema v0 and unknown future versions.
    for version in [0u16, 2, 7, u16::MAX] {
        let mut bad_version = good.clone();
        bad_version[8..10].copy_from_slice(&version.to_le_bytes());
        assert_eq!(
            PersonalStore::decode(&key(), &bad_version).unwrap_err(),
            PersonalError::UnsupportedVersion(version)
        );
    }

    // Truncation at header, body, and MAC boundaries.
    for len in [0usize, 1, 23, 39, 40, good.len() - 1, good.len() - 16] {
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
    store.reset();
    assert!(store.is_empty());
    assert_eq!(store.len(), 0);
    assert_inactive(&lookup_prefer(
        &store,
        Direction::ToRu,
        "zxqwyv",
        "приветмир",
        ContextBucket::En,
        20,
    ));
    // Key is retained: new learning still works.
    record_prefer(
        &mut store,
        Direction::ToRu,
        "zxqwyv",
        "приветмир",
        ContextBucket::En,
        [301, 302],
        20,
    );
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

    // Unknown version (v0 and future v9).
    for (name, version) in [("v0.bin", 0u16), ("v9.bin", 9u16)] {
        let path = dir.path().join(name);
        let mut bytes = valid.clone();
        bytes[8..10].copy_from_slice(&version.to_le_bytes());
        fs::write(&path, &bytes).unwrap();
        let (store, status) = PersonalStore::load_or_recover(&key(), &path);
        assert!(store.is_empty());
        assert!(matches!(
            status,
            LoadStatus::Recovered(PersonalError::UnsupportedVersion(v)) if v == version
        ));
        assert!(!path.exists());
        let quarantine = dir.path().join(format!(".{name}.corrupt"));
        assert!(quarantine.exists());
    }

    // Checksum mismatch.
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
fn personal_wrong_key_is_rejected_without_touching_file() {
    let dir = TempDir::new("wrongkey");
    let path = dir.path().join("personal.bin");
    let store = populated_store();
    store.save_atomic(&path).unwrap();
    let original = fs::read(&path).unwrap();

    // Direct decode with a different key (shared-machine caveat).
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
    // The valid file is left intact for its rightful key.
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!dir.path().join(".personal.bin.corrupt").exists());

    let (loaded_right, status) = PersonalStore::load_or_recover(&key(), &path);
    assert!(matches!(status, LoadStatus::Loaded(_)));
    assert_eq!(loaded_right.len(), 2);

    // Zero key never reads or writes.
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
