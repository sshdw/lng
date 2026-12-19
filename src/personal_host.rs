//! Host-side local personalization: Windows DPAPI key custody, persistence,
//! preferences, and explicit user-feedback capture.
//!
//! The portable learning model, keyed store format, and bias calculations
//! live in `lng_core::personal`. This module owns only host concerns:
//!
//! * key custody (OS CSPRNG + DPAPI user scope in `%LOCALAPPDATA%\LNG`),
//! * atomic store loading/saving via the core API,
//! * enable/disable/reset controls tied to the existing tray preferences,
//! * a transient, bounded, in-memory snapshot of the last verified automatic
//!   edit used to detect an explicit user reversion/correction on a later
//!   user-driven check.
//!
//! No raw tokens, context text, or keys are persisted or logged here. The
//! snapshot exists only in process memory and is consumed or revoked on every
//! relevant transition. Key material is protected with DPAPI before it is
//! written and is wiped from temporary buffers after use.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use lng_core::personal::{
    normalize_token, ContextBucket, EvidenceFlags, PersonalEvent, PersonalEvidence,
    PersonalStore, RecordOutcome, MAX_TOKEN_CHARS,
};
use lng_core::Direction;

/// Maximum age of a verified-edit feedback snapshot before it is stale.
pub(crate) const FEEDBACK_MAX_AGE_MS: u64 = 120_000;
/// Bounded preceding-context tail retained in the transient snapshot.
pub(crate) const FEEDBACK_MAX_CONTEXT_CHARS: usize = 160;
/// Upper bound for context text accepted from a later check.
pub(crate) const FEEDBACK_MAX_OBSERVATION_CONTEXT_CHARS: usize = FEEDBACK_MAX_CONTEXT_CHARS + 40;
/// Upper bound for a snapshot token (typed/output), including punctuation.
pub(crate) const FEEDBACK_MAX_SNAPSHOT_TOKEN_CHARS: usize = 64;
/// Alias matching the core's per-token character bound for corrections.
pub(crate) const FEEDBACK_MAX_CORRECTION_CHARS: usize = MAX_TOKEN_CHARS;

const SECONDS_PER_DAY: u64 = 86_400;

/// Host edit counter helper: first stamp after a store's high-water mark.
/// Missing high-water mark starts at 1; `u32::MAX` is exhausted and returns
/// `None` instead of wrapping.
pub(crate) fn next_stamp_after(max_stamp: Option<u32>) -> Option<u32> {
    match max_stamp {
        None => Some(1),
        Some(u32::MAX) => None,
        Some(value) => Some(value + 1),
    }
}

/// Take the next monotonic stamp, advancing the counter without wrapping.
/// Once `u32::MAX` is handed out the counter becomes `None` (exhausted).
pub(crate) fn take_stamp(next: &mut Option<u32>) -> Option<u32> {
    let stamp = (*next)?;
    *next = stamp.checked_add(1);
    Some(stamp)
}

/// Atomically take two consecutive monotonic stamps for one explicit
/// Correction (Keep + Prefer evidence). Returns `None` without mutating the
/// counter when fewer than two stamps remain.
pub(crate) fn take_two_stamps(next: &mut Option<u32>) -> Option<(u32, u32)> {
    let first = (*next)?;
    let second = first.checked_add(1)?;
    *next = second.checked_add(1);
    Some((first, second))
}

/// Convert Unix seconds to a bounded Unix day counter (`u32`).
pub(crate) fn day_from_unix_secs(secs: u64) -> u32 {
    u32::try_from(secs / SECONDS_PER_DAY).unwrap_or(u32::MAX)
}

/// Coarse language bucket for the preceding context (majority letters).
pub(crate) fn bucket_for_context(context: &str) -> ContextBucket {
    let mut latin = 0usize;
    let mut cyrillic = 0usize;
    let mut other = 0usize;
    for ch in context.chars() {
        if ch.is_ascii_alphabetic() {
            latin += 1;
        } else if ('\u{0400}'..='\u{04FF}').contains(&ch) && ch.is_alphabetic() {
            cyrillic += 1;
        } else if ch.is_alphabetic() {
            other += 1;
        }
    }
    let max = latin.max(cyrillic).max(other);
    if max == 0 {
        return ContextBucket::Unknown;
    }
    if other == max && other > latin && other > cyrillic {
        return ContextBucket::Other;
    }
    if latin == max && cyrillic == max {
        return ContextBucket::Unknown;
    }
    if latin == max && latin > cyrillic && latin >= other {
        ContextBucket::En
    } else if cyrillic == max && cyrillic > latin && cyrillic >= other {
        ContextBucket::Ru
    } else {
        ContextBucket::Unknown
    }
}

fn fnv1a64_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    fnv1a64_update(0xcbf2_9ce4_8422_2325, bytes)
}

const MAX_ELEMENT_ID_PARTS: usize = 64;

/// Hash a bounded non-text UIA element identity (for example the integer
/// runtime-id array) to an opaque fingerprint. Empty, oversized, or malformed
/// arrays return `None` so the host fails closed instead of learning without
/// a field identity.
pub(crate) fn element_hash_from_values(values: &[i64]) -> Option<u64> {
    if values.is_empty() || values.len() > MAX_ELEMENT_ID_PARTS {
        return None;
    }
    let mut hash = fnv1a64_update(0xcbf2_9ce4_8422_2325, b"LNGv10.uia.element-id.v1");
    hash = fnv1a64_update(hash, &(values.len() as u32).to_le_bytes());
    for value in values {
        hash = fnv1a64_update(hash, &value.to_le_bytes());
    }
    Some(hash)
}

/// True only when both AutoCorrect and the local-learning preference allow
/// personalization (D7: missing/0 DisablePersonalization means allowed).
pub(crate) fn effective_learning(auto_correct: bool, disable_personalization: bool) -> bool {
    auto_correct && !disable_personalization
}

/// Transient surface/field identity. Raw class/process strings and raw UIA
/// element properties are hashed and never retained in the feedback snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceId {
    pub root: usize,
    pub input: usize,
    pub class_hash: u64,
    pub process_hash: u64,
    /// Focused UIA element fingerprint (hashed runtime id). `None` means the
    /// field identity was unavailable and no learning is allowed.
    pub element_hash: Option<u64>,
}

/// Build a bounded component identity from HWNDs, bounded class/process
/// strings already normalized by `edit_guard::SurfaceKey`, and an optional
/// opaque UIA element fingerprint.
pub(crate) fn surface_id(
    root: usize,
    input: usize,
    root_class: &str,
    input_class: &str,
    process: &str,
    element_hash: Option<u64>,
) -> SurfaceId {
    let mut class_bytes = Vec::with_capacity(root_class.len() + input_class.len() + 1);
    class_bytes.extend_from_slice(root_class.as_bytes());
    class_bytes.push(0);
    class_bytes.extend_from_slice(input_class.as_bytes());
    SurfaceId {
        root,
        input,
        class_hash: fnv1a64(&class_bytes),
        process_hash: fnv1a64(process.as_bytes()),
        element_hash,
    }
}

fn tail_chars(text: &str, max_chars: usize) -> (String, bool) {
    let count = text.chars().count();
    if count < max_chars {
        return (text.to_string(), false);
    }
    let skip = count - max_chars;
    let byte_start = text
        .char_indices()
        .nth(skip)
        .map(|(index, _)| index)
        .unwrap_or(text.len());
    (text[byte_start..].to_string(), true)
}

/// Typed keys are prefixed with this Cyrillic domain tag so a typed group key
/// can never equal a target-language candidate key (e.g. typed `gjrf` maps to
/// `пока`, and core rejects CorrectedTo candidate == typed).
const TYPED_KEY_TAG: char = 'я';

/// Leading/trailing sentence punctuation and quote/bracket wrappers. Never
/// includes Latin or Cyrillic letters, so target letters such as `ю/б/ё/х`
/// are never stripped from candidate/output keys.
const TOKEN_TRIM_PUNCT: &[char] = &[
    '.', ',', '!', '?', ';', ':', '…', '—', '–', '"', '\'', '`', '«', '»', '“', '”', '‘',
    '’', '(', ')', '[', ']', '{', '}', '<', '>',
];

fn is_cyrillic_letter(ch: char) -> bool {
    ('\u{0400}'..='\u{04FF}').contains(&ch) && ch.is_alphabetic()
}

fn is_latin_letter(ch: char) -> bool {
    ch.is_ascii_alphabetic()
}

fn trim_sentence_wrappers(raw: &str) -> &str {
    raw.trim_matches(|c| TOKEN_TRIM_PUNCT.contains(&c))
}

fn trim_sentence_ws_wrappers(raw: &str) -> &str {
    raw.trim_matches(|c: char| c.is_whitespace() || TOKEN_TRIM_PUNCT.contains(&c))
}

/// Trim only outer real sentence punctuation/quote/whitespace wrappers that
/// are NOT ToRu layout keys. Layout punctuation keys (`. , ; ' ` [ ] : < > "`)
/// map to letters and are preserved so typed keys stay injective.
fn trim_non_layout_ru_wrappers(raw: &str) -> &str {
    raw.trim_matches(|c: char| {
        (c.is_whitespace() || TOKEN_TRIM_PUNCT.contains(&c))
            && lng_core::layout::map_char(c, Direction::ToRu).is_none()
    })
}

/// Defense-in-depth host rejection for obvious dotted ASCII hostname shapes
/// (e.g. `ghbdtn.com`). Such a token is technically a layout-key sequence,
/// so without this check it could be captured as a typed key. Other
/// code/identifier forms are still rejected by the canonical key rules and
/// engine guards remain the primary protection.
fn looks_like_dotted_hostname(raw: &str) -> bool {
    if !raw.contains('.') {
        return false;
    }
    let mut labels = 0usize;
    let mut any_alpha = false;
    for label in raw.split('.') {
        if label.is_empty() || !label.chars().all(|c| c.is_ascii_alphanumeric()) {
            return false;
        }
        any_alpha |= label.chars().any(|c| c.is_ascii_alphabetic());
        labels += 1;
    }
    labels >= 2 && any_alpha
}

fn tagged_typed_key(mapped: &str) -> Option<String> {
    let lowered = mapped.to_lowercase();
    let count = lowered.chars().count();
    // Reserve one character for TYPED_KEY_TAG within the core's 32-char /
    // 64-byte token bounds.
    if count == 0 || count >= FEEDBACK_MAX_CORRECTION_CHARS {
        return None;
    }
    if !lowered.chars().all(is_cyrillic_letter) {
        return None;
    }
    let mut key = String::with_capacity(lowered.len() + 2);
    key.push(TYPED_KEY_TAG);
    key.push_str(&lowered);
    (key.chars().count() <= FEEDBACK_MAX_CORRECTION_CHARS).then_some(key)
}

/// Canonical target-language candidate/output key: strip only leading/trailing
/// real sentence punctuation/quotes/brackets (never target letters), normalize
/// to lowercase letters-only, and require the script that matches `direction`
/// (ToRu => Cyrillic, ToEn => Latin).
pub(crate) fn candidate_key(direction: Direction, raw: &str) -> Option<String> {
    let trimmed = trim_sentence_wrappers(raw);
    if trimmed.is_empty() || trimmed.chars().count() > FEEDBACK_MAX_CORRECTION_CHARS {
        return None;
    }
    let normalized = normalize_token(trimmed)?;
    let script_ok = match direction {
        Direction::ToRu => normalized.chars().all(is_cyrillic_letter),
        Direction::ToEn => normalized.chars().all(is_latin_letter),
    };
    script_ok.then_some(normalized)
}

/// Canonical, injective typed-group key for learning and lookup.
///
/// * ToRu: lowercase the full raw source token, trim only outer non-layout
///   sentence punctuation/quote wrappers (e.g. `! ? … — –`, never layout keys
///   such as `. , ; ' ` [ ] : < >`), then map every layout key through
///   `layout::map_string` to Cyrillic target letters and prefix the domain
///   tag. Thus `to``, `to`, `ghbdtn;`, `ghbdtn`, `ghbdtn.`, `k.,k.` and
///   `cgfcb,j` all produce distinct keys while `ghbdtn!`/`ghbdtn?`/`ghbdtn…`/
///   `ghbdtn—` share `ghbdtn`'s canonical key. Dotted ASCII hostname shapes
///   (`ghbdtn.com`) are rejected as defense-in-depth.
/// * ToEn: raw source is Cyrillic; strip only real leading/trailing sentence
///   punctuation/quotes/brackets/whitespace wrappers (never Cyrillic letters),
///   normalize to letters-only, prefix the same domain tag.
///
/// Keys over the core's 32-char limit are rejected.
pub(crate) fn typed_key(direction: Direction, raw: &str) -> Option<String> {
    match direction {
        Direction::ToRu => {
            let lowered = raw.to_lowercase();
            let trimmed = trim_non_layout_ru_wrappers(&lowered);
            if trimmed.is_empty() || looks_like_dotted_hostname(trimmed) {
                return None;
            }
            let mapped = lng_core::layout::map_string(trimmed, Direction::ToRu)?;
            tagged_typed_key(&mapped)
        }
        Direction::ToEn => {
            let trimmed = trim_sentence_ws_wrappers(raw);
            if trimmed.is_empty() {
                return None;
            }
            let normalized = normalize_token(trimmed)?;
            if !normalized.chars().all(is_cyrillic_letter) {
                return None;
            }
            tagged_typed_key(&normalized)
        }
    }
}

/// Validate that a stored/transient snapshot typed field is one of our
/// canonical tagged letters-only keys.
pub(crate) fn is_canonical_typed_key(key: &str) -> bool {
    let count = key.chars().count();
    let mut chars = key.chars();
    matches!(chars.next(), Some(ch) if ch == TYPED_KEY_TAG)
        && count >= 2
        && count <= FEEDBACK_MAX_CORRECTION_CHARS
        && key.chars().all(is_cyrillic_letter)
        && normalize_token(key).is_some()
}

fn valid_snapshot_token(token: &str) -> bool {
    let count = token.chars().count();
    count > 0
        && count <= FEEDBACK_MAX_SNAPSHOT_TOKEN_CHARS
        && token
            .chars()
            .all(|ch| !ch.is_whitespace() && !ch.is_control())
}

/// Transient feedback snapshot state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FeedbackState {
    Pending,
    Consumed,
    Revoked,
}

/// Inputs for capturing a snapshot after a verified automatic edit.
pub(crate) struct CaptureRequest<'a> {
    pub surface: SurfaceId,
    pub context_before: &'a str,
    pub typed: &'a str,
    pub output: &'a str,
    pub direction: Direction,
    pub automatic: bool,
    pub at_ms: u64,
    pub serial_after_edit: usize,
    pub paste_epoch: u64,
    pub surface_admitted: bool,
    pub sensitive_surface: bool,
    pub command_or_code: bool,
    pub lng_injected: bool,
}

/// In-memory-only record of one verified automatic edit. Raw tokens/context
/// are transient; `Debug` is redacted to lengths and kinds.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FeedbackSnapshot {
    pub surface: SurfaceId,
    pub context_tail: String,
    pub context_truncated: bool,
    pub typed: String,
    pub output: String,
    pub direction: Direction,
    pub context_bucket: ContextBucket,
    pub automatic: bool,
    pub captured_ms: u64,
    pub serial_after_edit: usize,
    pub paste_epoch: u64,
    pub state: FeedbackState,
    pub flags: EvidenceFlags,
}

impl fmt::Debug for FeedbackSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FeedbackSnapshot")
            .field("surface", &self.surface)
            .field("context_chars", &self.context_tail.chars().count())
            .field("context_truncated", &self.context_truncated)
            .field("typed_chars", &self.typed.chars().count())
            .field("output_chars", &self.output.chars().count())
            .field("direction", &self.direction)
            .field("context_bucket", &self.context_bucket)
            .field("automatic", &self.automatic)
            .field("captured_ms", &self.captured_ms)
            .field("serial_after_edit", &self.serial_after_edit)
            .field("paste_epoch", &self.paste_epoch)
            .field("state", &self.state)
            .field("flags", &self.flags)
            .finish()
    }
}

/// Capture a transient snapshot for an admitted, non-manual, non-sensitive
/// verified automatic edit. Returns `None` when any eligibility condition
/// fails or tokens are invalid/too long.
pub(crate) fn capture_snapshot(request: &CaptureRequest<'_>) -> Option<FeedbackSnapshot> {
    if !request.surface_admitted
        || !request.automatic
        || request.sensitive_surface
        || request.command_or_code
        || request.lng_injected
    {
        return None;
    }
    // Field identity is mandatory: without a stable focused-element hash a
    // different field sharing the same HWND could be mistaken for the
    // previous field. Fail closed and do not capture.
    if request.surface.element_hash.is_none() {
        return None;
    }
    if !valid_snapshot_token(request.typed) || !valid_snapshot_token(request.output) {
        return None;
    }
    let typed = typed_key(request.direction, request.typed)?;
    let output = candidate_key(request.direction, request.output)?;
    let (context_tail, context_truncated) =
        tail_chars(request.context_before, FEEDBACK_MAX_CONTEXT_CHARS);
    let context_bucket = bucket_for_context(&context_tail);
    Some(FeedbackSnapshot {
        surface: request.surface,
        context_tail,
        context_truncated,
        typed,
        output,
        direction: request.direction,
        context_bucket,
        automatic: request.automatic,
        captured_ms: request.at_ms,
        serial_after_edit: request.serial_after_edit,
        paste_epoch: request.paste_epoch,
        state: FeedbackState::Pending,
        flags: EvidenceFlags::explicit_user_edit(),
    })
}

/// Host-check observation passed alongside a parsed word/context on a later
/// user-driven check.
pub(crate) struct FeedbackObservation<'a> {
    pub surface: SurfaceId,
    pub context: &'a str,
    pub word: &'a str,
    pub at_ms: u64,
    pub check_serial: usize,
    pub paste_epoch: u64,
    pub at_doc_start: bool,
    pub check_valid: bool,
    pub user_driven: bool,
    pub personalization_enabled: bool,
    pub pasted: bool,
    pub lng_injected: bool,
    pub sensitive_surface: bool,
    pub command_or_code: bool,
}

/// Conservative feedback verdict for one later check.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum FeedbackVerdict {
    Ignore,
    NoChange,
    Reversion,
    Correction { token: String },
}

impl fmt::Debug for FeedbackVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FeedbackVerdict::Ignore => f.write_str("Ignore"),
            FeedbackVerdict::NoChange => f.write_str("NoChange"),
            FeedbackVerdict::Reversion => f.write_str("Reversion"),
            FeedbackVerdict::Correction { token } => f
                .debug_struct("Correction")
                .field("token_chars", &token.chars().count())
                .finish(),
        }
    }
}

/// True when a snapshot is older than the allowed window or its timestamp is
/// in the future (clock rollback).
pub(crate) fn snapshot_stale(snapshot: &FeedbackSnapshot, now_ms: u64) -> bool {
    now_ms < snapshot.captured_ms
        || now_ms.saturating_sub(snapshot.captured_ms) > FEEDBACK_MAX_AGE_MS
}

fn classify_token(snapshot: &FeedbackSnapshot, token: &str) -> FeedbackVerdict {
    if !valid_snapshot_token(token) {
        return FeedbackVerdict::Ignore;
    }
    // Target-script observation: unchanged output or an explicit correction.
    if let Some(candidate) = candidate_key(snapshot.direction, token) {
        return if candidate == snapshot.output {
            FeedbackVerdict::NoChange
        } else {
            FeedbackVerdict::Correction { token: candidate }
        };
    }
    // Source-script observation: exact canonical typed token is a reversion.
    if let Some(typed) = typed_key(snapshot.direction, token) {
        if typed == snapshot.typed {
            return FeedbackVerdict::Reversion;
        }
    }
    FeedbackVerdict::Ignore
}

fn classify_after_anchor(
    snapshot: &FeedbackSnapshot,
    context_after_anchor: &str,
    word: &str,
) -> FeedbackVerdict {
    if context_after_anchor.is_empty() {
        return classify_token(snapshot, word);
    }
    if context_after_anchor
        .chars()
        .next()
        .is_some_and(char::is_whitespace)
    {
        return FeedbackVerdict::Ignore;
    }
    let token_end = context_after_anchor
        .char_indices()
        .find(|(_, ch)| ch.is_whitespace())
        .map(|(index, _)| index)
        .unwrap_or(context_after_anchor.len());
    let token = &context_after_anchor[..token_end];
    let rest = &context_after_anchor[token_end..];
    if token.is_empty() {
        return FeedbackVerdict::Ignore;
    }
    let verdict = classify_token(snapshot, token);
    match verdict {
        FeedbackVerdict::NoChange => FeedbackVerdict::NoChange,
        FeedbackVerdict::Reversion if rest.chars().all(char::is_whitespace) => {
            FeedbackVerdict::Reversion
        }
        FeedbackVerdict::Correction { token }
            if rest.chars().all(char::is_whitespace) =>
        {
            FeedbackVerdict::Correction { token }
        }
        _ => FeedbackVerdict::Ignore,
    }
}

fn anchor_remainders<'a>(snapshot: &FeedbackSnapshot, context: &'a str) -> Vec<&'a str> {
    let ctx = snapshot.context_tail.as_str();
    let mut remainders = Vec::new();
    if ctx.is_empty() {
        remainders.push(context);
        return remainders;
    }
    if !snapshot.context_truncated {
        // Full stored prefix is known (< bound): the later read must begin
        // with it; any different doc prefix is ignored.
        if let Some(rest) = context.strip_prefix(ctx) {
            remainders.push(rest);
        }
        return remainders;
    }
    // The later bounded read window may start inside the stored tail.
    for (byte_index, _) in ctx.char_indices() {
        let suffix = &ctx[byte_index..];
        if !suffix.is_empty() && context.starts_with(suffix) {
            remainders.push(&context[suffix.len()..]);
        }
    }
    // At the bound, a check on the edited word itself can include a few
    // characters before the stored tail. Every occurrence is considered;
    // conflicting verdicts are treated as ambiguous by the caller.
    let mut from = 0usize;
    while from < context.len() {
        let Some(relative) = context[from..].find(ctx) else {
            break;
        };
        let position = from + relative;
        remainders.push(&context[position + ctx.len()..]);
        let Some(ch) = context[position..].chars().next() else {
            break;
        };
        let next = position + ch.len_utf8();
        if next <= from {
            break;
        }
        from = next;
    }
    remainders
}

fn match_feedback(snapshot: &FeedbackSnapshot, obs: &FeedbackObservation<'_>) -> FeedbackVerdict {
    // Defensive fail-closed check (evaluate_feedback already revokes on these).
    if snapshot.surface.element_hash.is_none()
        || obs.surface.element_hash.is_none()
        || snapshot.surface.element_hash != obs.surface.element_hash
        || snapshot.surface != obs.surface
    {
        return FeedbackVerdict::Ignore;
    }
    if obs.context.chars().count() > FEEDBACK_MAX_OBSERVATION_CONTEXT_CHARS {
        return FeedbackVerdict::Ignore;
    }
    if obs.word.chars().count() > FEEDBACK_MAX_SNAPSHOT_TOKEN_CHARS {
        return FeedbackVerdict::Ignore;
    }
    // An empty stored context is only ever captured at document start. It is
    // safe to anchor at the start of the later bounded read because the check
    // must also satisfy element/surface identity, a newer serial, an unchanged
    // paste barrier, staleness, and explicit-user-edit rules.
    if snapshot.context_tail.is_empty() && !obs.at_doc_start {
        return FeedbackVerdict::Ignore;
    }
    let remainders = anchor_remainders(snapshot, obs.context);
    if remainders.is_empty() {
        return FeedbackVerdict::Ignore;
    }
    let mut result: Option<FeedbackVerdict> = None;
    for remainder in remainders {
        let verdict = classify_after_anchor(snapshot, remainder, obs.word);
        match &result {
            None => result = Some(verdict),
            Some(previous) if *previous == verdict => {}
            Some(_) => return FeedbackVerdict::Ignore,
        }
    }
    result.unwrap_or(FeedbackVerdict::Ignore)
}

/// Evaluate one later user-driven check against a pending snapshot, updating
/// the snapshot state. Does not mutate any store. A snapshot survives only a
/// surface mismatch; every same-surface evaluation consumes or revokes it.
pub(crate) fn evaluate_feedback(
    snapshot: &mut FeedbackSnapshot,
    obs: &FeedbackObservation<'_>,
) -> FeedbackVerdict {
    if snapshot.state != FeedbackState::Pending {
        return FeedbackVerdict::Ignore;
    }
    if !obs.check_valid
        || !obs.user_driven
        || !obs.personalization_enabled
        || obs.lng_injected
        || obs.pasted
        || obs.sensitive_surface
        || obs.command_or_code
    {
        snapshot.state = FeedbackState::Revoked;
        return FeedbackVerdict::Ignore;
    }
    if !snapshot.automatic
        || snapshot.flags.has_forbidden_flag()
        || !snapshot.flags.explicit_user_edit
    {
        snapshot.state = FeedbackState::Revoked;
        return FeedbackVerdict::Ignore;
    }
    // Missing element identity or a different surface/field (including a
    // different element sharing an HWND) revokes the snapshot conservatively.
    if snapshot.surface.element_hash.is_none() || obs.surface.element_hash.is_none() {
        snapshot.state = FeedbackState::Revoked;
        return FeedbackVerdict::Ignore;
    }
    if obs.surface != snapshot.surface {
        snapshot.state = FeedbackState::Revoked;
        return FeedbackVerdict::Ignore;
    }
    if obs.check_serial <= snapshot.serial_after_edit {
        snapshot.state = FeedbackState::Revoked;
        return FeedbackVerdict::Ignore;
    }
    if obs.paste_epoch != snapshot.paste_epoch {
        snapshot.state = FeedbackState::Revoked;
        return FeedbackVerdict::Ignore;
    }
    if snapshot_stale(snapshot, obs.at_ms) {
        snapshot.state = FeedbackState::Revoked;
        return FeedbackVerdict::Ignore;
    }
    let verdict = match_feedback(snapshot, obs);
    if verdict == FeedbackVerdict::Ignore {
        snapshot.state = FeedbackState::Revoked;
    } else {
        snapshot.state = FeedbackState::Consumed;
    }
    verdict
}

/// Convert a feedback verdict into the core's explicit-user-edit evidence.
pub(crate) fn evidence_for_verdict<'a>(
    snapshot: &'a FeedbackSnapshot,
    verdict: &'a FeedbackVerdict,
) -> Option<PersonalEvidence<'a>> {
    match verdict {
        FeedbackVerdict::Reversion => Some(PersonalEvidence::RevertedToTyped {
            typed_token: &snapshot.typed,
        }),
        FeedbackVerdict::Correction { token } => Some(PersonalEvidence::CorrectedTo {
            typed_token: &snapshot.typed,
            candidate_output: token.as_str(),
        }),
        FeedbackVerdict::Ignore | FeedbackVerdict::NoChange => None,
    }
}

/// Canonical Prefer typed key for a corrected target candidate: reverse-map
/// the candidate target letters through the physical layout back to source
/// layout keys, then canonicalize with `typed_key`. Returns `None` when the
/// mapping fails, exceeds bounds, or does not produce a distinct valid key.
/// For typo repairs the corrected candidate may not be the literal layout
/// image of the typed token; Prefer is keyed to the candidate's reverse-layout
/// source key (so it applies only if/when the engine proposes that candidate
/// from that key), while Keep evidence for the original typed token is still
/// recorded separately.
pub(crate) fn typed_key_for_candidate(direction: Direction, candidate: &str) -> Option<String> {
    let candidate = candidate_key(direction, candidate)?;
    let reverse = match direction {
        Direction::ToRu => Direction::ToEn,
        Direction::ToEn => Direction::ToRu,
    };
    // Map each target letter back through its physical key; `map_char`
    // preserves punctuation-key source forms (e.g. `спасибо` ->
    // `cgfcb,j`, `люблю` -> `k.,k.`) that `map_core` would reject because
    // the reverse-side target punctuation is non-alphabetic.
    let reverse_raw: Option<String> = candidate
        .chars()
        .map(|ch| lng_core::layout::map_char(ch, reverse))
        .collect();
    let key = typed_key(direction, &reverse_raw?)?;
    (key != candidate).then_some(key)
}

/// Outcome of recording one feedback verdict into a portable store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FeedbackRecordOutcome {
    NoEvidence,
    StampsExhausted,
    Recorded {
        keep: RecordOutcome,
        prefer: Option<RecordOutcome>,
    },
}

impl FeedbackRecordOutcome {
    pub(crate) fn recorded(&self) -> bool {
        match self {
            Self::Recorded { keep, prefer } => {
                matches!(keep, RecordOutcome::Recorded { .. })
                    || matches!(prefer, Some(RecordOutcome::Recorded { .. }))
            }
            _ => false,
        }
    }
}

/// Portable host record step shared by `observe_check` and pure tests.
///
/// * Reversion records one explicit RevertedToTyped/Keep event.
/// * Correction records Keep evidence for the typed token and, when a
///   distinct valid source-layout key exists for the corrected candidate, a
///   Prefer event for that candidate. It consumes two monotonic stamps for two
///   records, or one stamp when Prefer is skipped. Prefer never falls back to
///   the Keep key, so Keep/Prefer can never cancel in the same group.
/// * Tokens are canonical letters-only keys; invalid/code/mixed/unreachable
///   tokens never learn and never consume stamps.
pub(crate) fn record_feedback_verdict(
    store: &mut PersonalStore,
    snapshot: &FeedbackSnapshot,
    verdict: &FeedbackVerdict,
    next_stamp: &mut Option<u32>,
    day: u32,
) -> FeedbackRecordOutcome {
    if store.is_disabled() || !is_canonical_typed_key(&snapshot.typed) {
        return FeedbackRecordOutcome::NoEvidence;
    }
    let flags = EvidenceFlags::explicit_user_edit();
    match verdict {
        FeedbackVerdict::Ignore | FeedbackVerdict::NoChange => {
            FeedbackRecordOutcome::NoEvidence
        }
        FeedbackVerdict::Reversion => {
            let Some(evidence) = evidence_for_verdict(snapshot, verdict) else {
                return FeedbackRecordOutcome::NoEvidence;
            };
            let Some(stamp) = take_stamp(next_stamp) else {
                return FeedbackRecordOutcome::StampsExhausted;
            };
            let event = PersonalEvent {
                direction: snapshot.direction,
                context: snapshot.context_bucket,
                flags,
                independent_stamp: stamp,
                evidence,
            };
            FeedbackRecordOutcome::Recorded {
                keep: store.record(&event, day),
                prefer: None,
            }
        }
        FeedbackVerdict::Correction { token } => {
            let Some(candidate) = candidate_key(snapshot.direction, token) else {
                return FeedbackRecordOutcome::NoEvidence;
            };
            let prefer_typed = typed_key_for_candidate(snapshot.direction, &candidate)
                .filter(|key| {
                    is_canonical_typed_key(key)
                        && key != &snapshot.typed
                        && key != &candidate
                });
            if let Some(prefer_typed) = prefer_typed {
                let Some((keep_stamp, prefer_stamp)) = take_two_stamps(next_stamp) else {
                    return FeedbackRecordOutcome::StampsExhausted;
                };
                let keep_event = PersonalEvent {
                    direction: snapshot.direction,
                    context: snapshot.context_bucket,
                    flags,
                    independent_stamp: keep_stamp,
                    evidence: PersonalEvidence::RevertedToTyped {
                        typed_token: &snapshot.typed,
                    },
                };
                let prefer_event = PersonalEvent {
                    direction: snapshot.direction,
                    context: snapshot.context_bucket,
                    flags,
                    independent_stamp: prefer_stamp,
                    evidence: PersonalEvidence::CorrectedTo {
                        typed_token: &prefer_typed,
                        candidate_output: &candidate,
                    },
                };
                let keep = store.record(&keep_event, day);
                let prefer = store.record(&prefer_event, day);
                return FeedbackRecordOutcome::Recorded {
                    keep,
                    prefer: Some(prefer),
                };
            }
            // No distinct source-layout key for the corrected candidate:
            // skip Prefer rather than falling back to the Keep key.
            let Some(stamp) = take_stamp(next_stamp) else {
                return FeedbackRecordOutcome::StampsExhausted;
            };
            let keep_event = PersonalEvent {
                direction: snapshot.direction,
                context: snapshot.context_bucket,
                flags,
                independent_stamp: stamp,
                evidence: PersonalEvidence::RevertedToTyped {
                    typed_token: &snapshot.typed,
                },
            };
            FeedbackRecordOutcome::Recorded {
                keep: store.record(&keep_event, day),
                prefer: None,
            }
        }
    }
}

/// Map a core lookup to the host's optional log10 bias. Only an active,
/// finite bias is returned; the host never synthesizes a bias. Raw engine
/// typed/candidate tokens are canonicalized (`typed_key` + `candidate_key`)
/// before the store lookup, without altering engine output.
pub(crate) fn bias_from_store(
    store: &PersonalStore,
    direction: Direction,
    typed_raw: &str,
    candidate_raw: &str,
    context: ContextBucket,
    now_day: u32,
) -> Option<f64> {
    let typed = typed_key(direction, typed_raw)?;
    let candidate = candidate_key(direction, candidate_raw)?;
    let bias = store.lookup(direction, &typed, &candidate, context, now_day);
    if bias.active && bias.log10_delta.is_finite() {
        Some(bias.log10_delta)
    } else {
        None
    }
}

/// Lock-free barrier epoch shared by the keyboard hook and feedback state.
/// Ctrl+V / Shift+Insert paste, non-LNG injected keydowns, revocations, and
/// reset/disable bump it so an in-flight snapshot cannot become evidence.
static BARRIER_EPOCH: AtomicU64 = AtomicU64::new(0);
static FEEDBACK: Mutex<Option<FeedbackSnapshot>> = Mutex::new(None);

/// Called from the keyboard hook on paste shortcuts or non-LNG injected
/// input. Lock-free so the hook path never blocks.
pub(crate) fn note_paste_or_injection() {
    BARRIER_EPOCH.fetch_add(1, Ordering::SeqCst);
}

pub(crate) fn current_paste_epoch() -> u64 {
    BARRIER_EPOCH.load(Ordering::SeqCst)
}

/// Drop any pending feedback snapshot and invalidate in-flight evaluations.
pub(crate) fn revoke_feedback() {
    // Bump the barrier before clearing so a concurrent observe cannot record.
    BARRIER_EPOCH.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut slot) = FEEDBACK.lock() {
        *slot = None;
    }
}

#[cfg(windows)]
mod host {
    use super::*;
    use lng_core::personal::{atomic_write, LoadStatus, PersonalKey, PersonalStore};
    use std::fs::{self, File};
    use std::io::Read;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicBool;
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        BCryptGenRandom, CryptProtectData, CryptUnprotectData, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    use windows::Win32::System::Com::SAFEARRAY;
    use windows::Win32::System::Ole::{
        SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetElement, SafeArrayGetElemsize,
        SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayGetVartype,
    };
    use windows::Win32::System::Variant::{
        VariantClear, VARIANT, VT_ARRAY, VT_BYREF, VT_I4, VT_I8, VT_INT, VT_UI4, VT_UI8, VT_UINT,
        VT_VARIANT,
    };
    use windows::Win32::UI::Accessibility::{IUIAutomationElement, UIA_RuntimeIdPropertyId};

    use crate::glass;

    pub(crate) const DISABLE_PERSONALIZATION: PCWSTR = w!("DisablePersonalization");
    const KEY_FILE_NAME: &str = "personal.key";
    const DATA_FILE_NAME: &str = "personal.dat";
    const MAX_KEY_BLOB_BYTES: usize = 16 * 1024;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum BlockKind {
        KeyUnavailable,
        WrongKey,
        IoError,
        StampExhausted,
    }

    #[derive(Clone)]
    struct Paths {
        key: PathBuf,
        data: PathBuf,
    }

    struct Host {
        paths: Option<Paths>,
        key: Option<PersonalKey>,
        key_tried: bool,
        store: Option<PersonalStore>,
        next_stamp: Option<u32>,
        blocked: Option<BlockKind>,
    }

    impl Host {
        fn new() -> Self {
            let paths = app_paths();
            Self {
                paths,
                key: None,
                key_tried: false,
                store: None,
                next_stamp: None,
                blocked: None,
            }
        }
    }

    static HOST: Mutex<Option<Host>> = Mutex::new(None);
    /// Cached effective learning gate for hot per-candidate lookups. Updated
    /// once per correction by `learning_effective()` and on startup/refresh
    /// (the tray paths that also clear the in-memory store when disabled), so
    /// `bias_for` performs only a brief HOST lock and in-memory store lookup.
    /// If the gate is false, lookups fail closed without registry I/O.
    static LOOKUP_ENABLED: AtomicBool = AtomicBool::new(false);

    fn app_paths() -> Option<Paths> {
        let base = std::env::var_os("LOCALAPPDATA")?;
        if base.is_empty() {
            return None;
        }
        let dir = PathBuf::from(base).join("LNG");
        Some(Paths {
            key: dir.join(KEY_FILE_NAME),
            data: dir.join(DATA_FILE_NAME),
        })
    }

    fn preference_enabled() -> bool {
        // D7: enabled only while AutoCorrect is enabled and the host did not
        // explicitly disable local learning. Missing DWORD = 0 = enabled.
        effective_learning(
            glass::preference(glass::AUTO) == 1,
            glass::preference(DISABLE_PERSONALIZATION) != 1,
        )
    }

    /// Effective learning state for the tray checkbox and the once-per-check
    /// auto_edit gate: checked only when AutoCorrect is on and
    /// `DisablePersonalization` is not 1. Refreshes the cached lookup gate.
    pub(crate) fn learning_effective() -> bool {
        let enabled = preference_enabled();
        LOOKUP_ENABLED.store(enabled, Ordering::Release);
        enabled
    }

    fn elem_variant_i64(var: &VARIANT) -> Option<i64> {
        let inner = unsafe { &*var.Anonymous.Anonymous };
        let vt = inner.vt.0;
        if vt == VT_I4.0 || vt == VT_INT.0 {
            Some(unsafe { inner.Anonymous.lVal } as i64)
        } else if vt == VT_UI4.0 || vt == VT_UINT.0 {
            Some(unsafe { inner.Anonymous.ulVal } as i64)
        } else if vt == VT_I8.0 || vt == VT_UI8.0 {
            Some(unsafe { inner.Anonymous.llVal })
        } else {
            None
        }
    }

    unsafe fn runtime_values_from_safearray(psa: *const SAFEARRAY) -> Option<Vec<i64>> {
        if psa.is_null() || unsafe { SafeArrayGetDim(psa) } != 1 {
            return None;
        }
        let lb = unsafe { SafeArrayGetLBound(psa, 1) }.ok()?;
        let ub = unsafe { SafeArrayGetUBound(psa, 1) }.ok()?;
        if ub < lb {
            return None;
        }
        let count = (ub as i64)
            .checked_sub(lb as i64)?
            .checked_add(1)
            .and_then(|n| usize::try_from(n).ok())?;
        if count == 0 || count > MAX_ELEMENT_ID_PARTS {
            return None;
        }
        let elem_size = unsafe { SafeArrayGetElemsize(psa) } as usize;
        let base_vt = unsafe { SafeArrayGetVartype(psa) }
            .ok()
            .map(|vt| vt.0 & !VT_ARRAY.0);
        // If the SAFEARRAY lacks a vartype flag, only trust fixed 4/8-byte
        // integer element sizes. Never treat an untyped 24-byte element as a
        // VARIANT: a malformed non-VARIANT payload could carry an
        // attacker-controlled vt/layout and VariantClear would act on it.
        // VT_VARIANT is accepted only when SafeArrayGetVartype explicitly
        // reports VT_VARIANT. Element size must also match the chosen layout
        // so fixed-size SafeArrayGetElement copies stay in bounds.
        let as_i4 = (matches!(base_vt, Some(v) if v == VT_I4.0 || v == VT_INT.0)
            || base_vt.is_none())
            && elem_size == 4;
        let as_ui4 =
            matches!(base_vt, Some(v) if v == VT_UI4.0 || v == VT_UINT.0) && elem_size == 4;
        let as_i8 = (matches!(base_vt, Some(v) if v == VT_I8.0 || v == VT_UI8.0)
            || base_vt.is_none())
            && elem_size == 8;
        let as_variant =
            matches!(base_vt, Some(v) if v == VT_VARIANT.0) && elem_size == std::mem::size_of::<VARIANT>();
        if !(as_i4 || as_ui4 || as_i8 || as_variant) {
            return None;
        }
        let mut values = Vec::with_capacity(count);
        for offset in 0..count {
            let index = lb.checked_add(i32::try_from(offset).ok()?)?;
            if as_i4 {
                let mut raw = [0u8; 4];
                unsafe {
                    SafeArrayGetElement(psa, &index, raw.as_mut_ptr() as *mut std::ffi::c_void)
                        .ok()?;
                }
                values.push(i32::from_le_bytes(raw) as i64);
            } else if as_ui4 {
                let mut raw = [0u8; 4];
                unsafe {
                    SafeArrayGetElement(psa, &index, raw.as_mut_ptr() as *mut std::ffi::c_void)
                        .ok()?;
                }
                values.push(u32::from_le_bytes(raw) as i64);
            } else if as_i8 {
                let mut raw = [0u8; 8];
                unsafe {
                    SafeArrayGetElement(psa, &index, raw.as_mut_ptr() as *mut std::ffi::c_void)
                        .ok()?;
                }
                values.push(i64::from_le_bytes(raw));
            } else {
                let mut var = VARIANT::default();
                let got = unsafe {
                    SafeArrayGetElement(
                        psa,
                        &index,
                        &mut var as *mut VARIANT as *mut std::ffi::c_void,
                    )
                };
                if got.is_err() {
                    let _ = unsafe { VariantClear(&mut var) };
                    return None;
                }
                let value = elem_variant_i64(&var);
                let _ = unsafe { VariantClear(&mut var) };
                values.push(value?);
            }
        }
        Some(values)
    }

    fn runtime_hash_from_property(element: &IUIAutomationElement) -> Option<u64> {
        let mut var = unsafe { element.GetCurrentPropertyValue(UIA_RuntimeIdPropertyId) }.ok()?;
        let (vt_flags, psa) = unsafe {
            let inner = &*var.Anonymous.Anonymous;
            (inner.vt.0, inner.Anonymous.parray)
        };
        // Require a by-value safe array: VT_ARRAY set and VT_BYREF clear.
        // A by-ref variant's union pointer is not a SAFEARRAY we may parse.
        let by_value_array = vt_flags & VT_ARRAY.0 != 0 && vt_flags & VT_BYREF.0 == 0;
        let hash = if by_value_array && !psa.is_null() {
            unsafe { runtime_values_from_safearray(psa) }
                .and_then(|values| element_hash_from_values(&values))
        } else {
            None
        };
        let _ = unsafe { VariantClear(&mut var) };
        hash
    }

    /// Stable opaque fingerprint of the focused UIA element (field identity).
    /// Uses the integer UIA runtime id (hashed, never retained raw) with a
    /// property fallback. Returns `None` on unsupported/malformed identities
    /// so callers fail closed and do not learn.
    pub(crate) fn uia_element_hash(element: &IUIAutomationElement) -> Option<u64> {
        let direct = unsafe {
            match element.GetRuntimeId() {
                Ok(psa) if !psa.is_null() => {
                    let parsed = runtime_values_from_safearray(psa)
                        .and_then(|values| element_hash_from_values(&values));
                    let _ = SafeArrayDestroy(psa);
                    parsed
                }
                _ => None,
            }
        };
        direct.or_else(|| runtime_hash_from_property(element))
    }

    fn current_unix_days() -> u32 {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        day_from_unix_secs(secs)
    }

    fn wipe(bytes: &mut [u8]) {
        for byte in bytes.iter_mut() {
            unsafe {
                std::ptr::write_volatile(byte, 0);
            }
        }
    }

    fn free_dpapi_blob(blob: &mut CRYPT_INTEGER_BLOB) {
        if !blob.pbData.is_null() {
            if blob.cbData > 0 {
                unsafe {
                    std::ptr::write_bytes(blob.pbData, 0, blob.cbData as usize);
                }
            }
            unsafe {
                let _ = LocalFree(Some(HLOCAL(blob.pbData as *mut std::ffi::c_void)));
            }
            blob.pbData = std::ptr::null_mut();
            blob.cbData = 0;
        }
    }

    fn generate_key() -> Option<PersonalKey> {
        for _ in 0..4 {
            let mut raw = [0u8; 16];
            let status =
                unsafe { BCryptGenRandom(None, &mut raw, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
            if status.0 < 0 {
                wipe(&mut raw);
                return None;
            }
            let key = PersonalKey::new(raw);
            wipe(&mut raw);
            if key.is_available() {
                return Some(key);
            }
        }
        None
    }

    fn protect_key(raw: &[u8; 16]) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: raw.len() as u32,
            pbData: raw.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        let protected = unsafe {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if protected.is_err() {
            free_dpapi_blob(&mut output);
            return None;
        }
        let blob = if output.pbData.is_null() {
            None
        } else {
            let len = output.cbData as usize;
            if len == 0 || len > MAX_KEY_BLOB_BYTES {
                None
            } else {
                Some(unsafe { std::slice::from_raw_parts(output.pbData, len) }.to_vec())
            }
        };
        free_dpapi_blob(&mut output);
        blob
    }

    fn unprotect_key(blob: &[u8]) -> Option<[u8; 16]> {
        if blob.is_empty() || blob.len() > MAX_KEY_BLOB_BYTES {
            return None;
        }
        let input = CRYPT_INTEGER_BLOB {
            cbData: blob.len() as u32,
            pbData: blob.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        let unprotected = unsafe {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if unprotected.is_err() {
            free_dpapi_blob(&mut output);
            return None;
        }
        let key = if output.pbData.is_null() || output.cbData != 16 {
            None
        } else {
            let mut raw = [0u8; 16];
            unsafe {
                std::ptr::copy_nonoverlapping(output.pbData, raw.as_mut_ptr(), 16);
            }
            Some(raw)
        };
        free_dpapi_blob(&mut output);
        key
    }

    fn load_or_create_key(path: &Path) -> Option<PersonalKey> {
        match File::open(path) {
            Ok(file) => {
                let mut blob = Vec::new();
                if file
                    .take((MAX_KEY_BLOB_BYTES as u64) + 1)
                    .read_to_end(&mut blob)
                    .is_err()
                    || blob.is_empty()
                    || blob.len() > MAX_KEY_BLOB_BYTES
                {
                    wipe(&mut blob);
                    return None;
                }
                let mut raw = unprotect_key(&blob);
                wipe(&mut blob);
                let raw = raw.take()?;
                let key = PersonalKey::new(raw);
                let mut raw = raw;
                wipe(&mut raw);
                key.is_available().then_some(key)
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let parent = path.parent()?;
                fs::create_dir_all(parent).ok()?;
                let key = generate_key()?;
                let blob = protect_key(key.as_bytes())?;
                let mut blob = blob;
                let written = atomic_write(path, &blob);
                wipe(&mut blob);
                written.ok()?;
                Some(key)
            }
            Err(_) => None,
        }
    }

    fn ensure_key(host: &mut Host) -> bool {
        if host.key.is_some() {
            return true;
        }
        if host.key_tried {
            return false;
        }
        host.key_tried = true;
        let loaded = host
            .paths
            .as_ref()
            .and_then(|paths| load_or_create_key(&paths.key));
        match loaded {
            Some(key) => {
                host.key = Some(key);
                true
            }
            None => {
                host.blocked = Some(BlockKind::KeyUnavailable);
                false
            }
        }
    }

    fn set_loaded_store(host: &mut Host, store: PersonalStore) {
        match next_stamp_after(store.max_stamp()) {
            Some(next) => {
                host.next_stamp = Some(next);
                host.store = Some(store);
                host.blocked = None;
            }
            None => {
                // Never wrap the 32-bit host stamp; disable until explicit reset.
                host.store = None;
                host.next_stamp = None;
                host.blocked = Some(BlockKind::StampExhausted);
            }
        }
    }

    fn clear_memory(host: &mut Host) {
        host.store = None;
        host.next_stamp = None;
    }

    fn activate(host: &mut Host) {
        if host.store.is_some() {
            return;
        }
        if matches!(
            host.blocked,
            Some(BlockKind::WrongKey | BlockKind::IoError | BlockKind::StampExhausted)
        ) {
            // Wrong-key files are never overwritten without an explicit reset.
            return;
        }
        if host.blocked == Some(BlockKind::KeyUnavailable) {
            // Key file corrupt/unavailable was already observed this session;
            // do not retry-generate over it.
            if host.key_tried {
                return;
            }
            host.blocked = None;
        }
        if host.key.is_none() || host.blocked.is_some() {
            if host.key.is_none() && !ensure_key(host) {
                return;
            }
            host.blocked = None;
        }
        let Some(key) = host.key.as_ref() else {
            host.blocked = Some(BlockKind::KeyUnavailable);
            return;
        };
        let Some(paths) = host.paths.as_ref() else {
            host.blocked = Some(BlockKind::KeyUnavailable);
            return;
        };
        let data_path = paths.data.clone();
        let (store, status) = PersonalStore::load_or_recover(key, &data_path);
        match status {
            LoadStatus::Fresh | LoadStatus::Loaded(_) => set_loaded_store(host, store),
            // Core preserved a corrupt file under `.corrupt[.N]` and returned
            // an empty store. `Recovered` cannot report quarantine failure, so
            // verify the original path is gone: if it still exists, fail
            // closed rather than overwrite it on a later save.
            LoadStatus::Recovered(_) => {
                if data_path.exists() {
                    clear_memory(host);
                    host.blocked = Some(BlockKind::IoError);
                } else {
                    set_loaded_store(host, store);
                }
            }
            LoadStatus::UnsupportedVersion { quarantine, .. } => {
                if quarantine.is_some() {
                    set_loaded_store(host, store);
                } else {
                    // Quarantine failed and the unsupported file remains in
                    // place: never overwrite it blindly.
                    clear_memory(host);
                    host.blocked = Some(BlockKind::IoError);
                }
            }
            LoadStatus::WrongKey => {
                clear_memory(host);
                host.blocked = Some(BlockKind::WrongKey);
            }
            LoadStatus::Disabled => {
                clear_memory(host);
                host.blocked = Some(BlockKind::KeyUnavailable);
            }
            LoadStatus::IoError => {
                clear_memory(host);
                host.blocked = Some(BlockKind::IoError);
            }
        }
    }

    fn host_is_active() -> bool {
        let enabled = preference_enabled();
        LOOKUP_ENABLED.store(enabled, Ordering::Release);
        if !enabled {
            return false;
        }
        HOST.lock().ok().is_some_and(|guard| {
            guard
                .as_ref()
                .is_some_and(|host| host.store.is_some() && host.blocked.is_none())
        })
    }

    /// Startup hook: initialize host state without crashing when key custody is
    /// unavailable or the store file cannot be used. Disabled cleanly on any
    /// failure; never falls back to an unkeyed store.
    pub(crate) fn startup() {
        let enabled = preference_enabled();
        LOOKUP_ENABLED.store(enabled, Ordering::Release);
        let Ok(mut guard) = HOST.lock() else {
            return;
        };
        let host = guard.get_or_insert_with(Host::new);
        if enabled {
            activate(host);
        } else {
            clear_memory(host);
        }
        drop(guard);
        if !enabled {
            revoke_feedback();
        }
    }

    /// Re-evaluate preferences (AutoCorrect / DisablePersonalization).
    /// Disabling drops the in-memory store immediately and revokes feedback;
    /// re-enabling reloads the store from disk (or activates key custody the
    /// first time if disabled at startup).
    pub(crate) fn refresh() {
        let enabled = preference_enabled();
        LOOKUP_ENABLED.store(enabled, Ordering::Release);
        let Ok(mut guard) = HOST.lock() else {
            return;
        };
        let host = guard.get_or_insert_with(Host::new);
        if enabled {
            activate(host);
        } else {
            clear_memory(host);
        }
        drop(guard);
        if !enabled {
            revoke_feedback();
        }
    }

    /// Tray preference: DWORD `DisablePersonalization` (missing/0 enabled,
    /// 1 disabled). Saving failure leaves the old effective behavior.
    pub(crate) fn set_learning_enabled(enabled: bool) -> bool {
        if !glass::save(DISABLE_PERSONALIZATION, u32::from(!enabled)) {
            return false;
        }
        refresh();
        true
    }

    pub(crate) fn learning_enabled_preference() -> bool {
        glass::preference(DISABLE_PERSONALIZATION) != 1
    }

    /// Explicit tray reset: core `PersonalStore::reset`, persist the empty
    /// store over the data file (the only path allowed to replace a WrongKey
    /// file), clear feedback, and restart the stamp counter at 1. Never wraps
    /// stamps and never touches the key file (a corrupt key remains disabled;
    /// the unreadable data file is removed best-effort in that case).
    pub(crate) fn reset_learning() {
        let enabled = preference_enabled();
        LOOKUP_ENABLED.store(enabled, Ordering::Release);
        let Ok(mut guard) = HOST.lock() else {
            return;
        };
        let host = guard.get_or_insert_with(Host::new);
        // Lock order: HOST then FEEDBACK (via revoke_feedback) to serialize
        // against observe_check's record path.
        revoke_feedback();
        let Some(paths) = host.paths.clone() else {
            clear_memory(host);
            return;
        };
        if host.key.is_none() && !host.key_tried {
            let _ = ensure_key(host);
        }
        let Some(key) = host.key.as_ref() else {
            let _ = fs::remove_file(&paths.data);
            clear_memory(host);
            host.blocked = Some(BlockKind::KeyUnavailable);
            return;
        };
        let mut fresh = PersonalStore::new(key.clone());
        fresh.reset();
        match fresh.save_atomic(&paths.data) {
            Ok(()) => {
                host.blocked = None;
                if enabled {
                    host.store = Some(fresh);
                    host.next_stamp = Some(1);
                } else {
                    clear_memory(host);
                }
            }
            Err(_) => {
                clear_memory(host);
                host.blocked = Some(BlockKind::IoError);
            }
        }
    }

    /// Record the transient snapshot after a verified edit. Only admitted,
    /// automatic, non-manual edits on an active host are captured; a verified
    /// manual edit or disabled host revokes any pending snapshot so LNG's own
    /// output is never fed back as evidence.
    pub(crate) fn capture_verified_edit(
        surface: &SurfaceId,
        context_before: &str,
        typed: &str,
        output: &str,
        direction: Direction,
        automatic: bool,
        serial_after_edit: usize,
        at_ms: u64,
        paste_epoch: u64,
    ) {
        let active = automatic && host_is_active();
        if !active {
            revoke_feedback();
            return;
        }
        // The caller captured `paste_epoch` before the write/readback. If the
        // lock-free barrier changed since then (paste/injection/disable/reset
        // during readback), do not install a snapshot.
        if current_paste_epoch() != paste_epoch {
            revoke_feedback();
            return;
        }
        let snapshot = capture_snapshot(&CaptureRequest {
            surface: *surface,
            context_before,
            typed,
            output,
            direction,
            automatic,
            at_ms,
            serial_after_edit,
            paste_epoch,
            surface_admitted: true,
            sensitive_surface: false,
            command_or_code: false,
            lng_injected: false,
        });
        if let Ok(mut slot) = FEEDBACK.lock() {
            *slot = snapshot;
        }
    }

    /// Flags supplied by auto_edit's user-driven check. Only a valid, real
    /// hook-triggered check is eligible.
    pub(crate) struct CheckFlags {
        pub check_valid: bool,
        pub user_driven: bool,
        pub pasted: bool,
        pub lng_injected: bool,
        pub sensitive_surface: bool,
        pub command_or_code: bool,
    }

    /// Evaluate any pending snapshot against this later check and record one
    /// explicit Reversion/Correction event atomically (save only after a
    /// genuinely accepted record). Errors/saves fail silently with no logs.
    pub(crate) fn observe_check(
        surface: &SurfaceId,
        context: &str,
        word: &str,
        at_doc_start: bool,
        check_serial: usize,
        at_ms: u64,
        flags: &CheckFlags,
    ) {
        if !flags.check_valid || !preference_enabled() {
            return;
        }
        let epoch_now = current_paste_epoch();
        let Some(mut snapshot) = ({
            let Ok(mut slot) = FEEDBACK.lock() else {
                return;
            };
            let Some(current) = slot.as_ref() else {
                return;
            };
            // Field/element changes sharing an HWND, or missing element
            // identity, revoke the snapshot instead of carrying it across.
            if current.surface.element_hash.is_none()
                || surface.element_hash.is_none()
                || current.surface != *surface
            {
                *slot = None;
                return;
            }
            slot.take()
        }) else {
            return;
        };
        let observation = FeedbackObservation {
            surface: *surface,
            context,
            word,
            at_ms,
            check_serial,
            paste_epoch: epoch_now,
            at_doc_start,
            check_valid: flags.check_valid,
            user_driven: flags.user_driven,
            personalization_enabled: preference_enabled(),
            pasted: flags.pasted,
            lng_injected: flags.lng_injected,
            sensitive_surface: flags.sensitive_surface,
            command_or_code: flags.command_or_code,
        };
        let verdict = evaluate_feedback(&mut snapshot, &observation);
        if matches!(verdict, FeedbackVerdict::Ignore | FeedbackVerdict::NoChange) {
            return;
        }
        if !preference_enabled() {
            return;
        }
        let Ok(mut guard) = HOST.lock() else {
            return;
        };
        let Some(host) = guard.as_mut() else {
            return;
        };
        if host.store.is_none() || host.blocked.is_some() {
            return;
        }
        // Barrier unchanged: no paste/injection, disable, or reset raced this
        // evaluation between snapshot capture and recording.
        if current_paste_epoch() != snapshot.paste_epoch {
            return;
        }
        let day = current_unix_days();
        let outcome = match host.store.as_mut() {
            Some(store) => {
                record_feedback_verdict(store, &snapshot, &verdict, &mut host.next_stamp, day)
            }
            None => return,
        };
        match outcome {
            FeedbackRecordOutcome::StampsExhausted => {
                // Correction needs two monotonic stamps; fail closed rather
                // than wrap or record only half the evidence.
                clear_memory(host);
                host.blocked = Some(BlockKind::StampExhausted);
            }
            FeedbackRecordOutcome::Recorded { .. } => {
                if outcome.recorded() {
                    // Atomic save once after accepted event(s); failures are
                    // ignored without logging any token/context.
                    if let (Some(store), Some(paths)) =
                        (host.store.as_ref(), host.paths.as_ref())
                    {
                        let _ = store.save_atomic(&paths.data);
                    }
                }
                if host.next_stamp.is_none() {
                    // u32::MAX was just consumed: disable cleanly.
                    clear_memory(host);
                    host.blocked = Some(BlockKind::StampExhausted);
                }
            }
            FeedbackRecordOutcome::NoEvidence => {}
        }
    }

    /// Host-side lookup hook called by the engine personalization API via
    /// `auto_edit::corrected_word`. Returns the core's active log10 delta only
    /// (never a synthesized/fake bias); disabled, subthreshold, wrong-key,
    /// missing-key, or inactive stores return `None` from the in-memory store.
    ///
    /// The effective learning gate is refreshed once per correction by
    /// `auto_edit` (`learning_effective`) and on startup/refresh, which also
    /// clear the in-memory store when disabled. Per-candidate lookup therefore
    /// performs no registry I/O: it checks the cached gate, briefly locks HOST,
    /// and reads the in-memory store. Disable/refresh races fail closed because
    /// the store is cleared under the same lock.
    pub(crate) fn bias_for(
        direction: Direction,
        typed: &str,
        candidate: &str,
        context: ContextBucket,
    ) -> Option<f64> {
        if !LOOKUP_ENABLED.load(Ordering::Acquire) {
            return None;
        }
        let guard = HOST.lock().ok()?;
        let host = guard.as_ref()?;
        if host.blocked.is_some() {
            return None;
        }
        let store = host.store.as_ref()?;
        bias_from_store(
            store,
            direction,
            typed,
            candidate,
            context,
            current_unix_days(),
        )
    }
}

#[cfg(windows)]
pub(crate) use host::{
    bias_for, capture_verified_edit, learning_effective, learning_enabled_preference, observe_check,
    refresh, reset_learning, set_learning_enabled, startup, uia_element_hash, CheckFlags,
};

#[cfg(test)]
mod tests {
    use super::*;
    use lng_core::personal::{
        BiasKind, IgnoreReason, LoadStatus, PersonalError, PersonalEvent, PersonalKey,
        RecordOutcome,
    };

    fn test_surface_with(input: usize, element_hash: Option<u64>) -> SurfaceId {
        surface_id(
            0x100,
            input,
            "chromewidgetwin",
            "chrome_renderwidgethost",
            "chrome.exe",
            element_hash,
        )
    }

    fn test_surface(input: usize) -> SurfaceId {
        test_surface_with(input, Some(0xE1))
    }

    fn request<'a>(
        surface: SurfaceId,
        context_before: &'a str,
        typed: &'a str,
        output: &'a str,
    ) -> CaptureRequest<'a> {
        CaptureRequest {
            surface,
            context_before,
            typed,
            output,
            direction: Direction::ToRu,
            automatic: true,
            at_ms: 1_000,
            serial_after_edit: 10,
            paste_epoch: 0,
            surface_admitted: true,
            sensitive_surface: false,
            command_or_code: false,
            lng_injected: false,
        }
    }

    fn observation<'a>(
        surface: SurfaceId,
        context: &'a str,
        word: &'a str,
    ) -> FeedbackObservation<'a> {
        FeedbackObservation {
            surface,
            context,
            word,
            at_ms: 2_000,
            check_serial: 20,
            paste_epoch: 0,
            at_doc_start: false,
            check_valid: true,
            user_driven: true,
            personalization_enabled: true,
            pasted: false,
            lng_injected: false,
            sensitive_surface: false,
            command_or_code: false,
        }
    }

    fn snapshot() -> FeedbackSnapshot {
        capture_snapshot(&request(
            test_surface(7),
            "I know ",
            "ghbdtn",
            "привет",
        ))
        .expect("snapshot")
    }

    fn tk(dir: Direction, raw: &str) -> String {
        typed_key(dir, raw).expect("canonical typed key")
    }

    fn ck(dir: Direction, raw: &str) -> String {
        candidate_key(dir, raw).expect("canonical candidate key")
    }

    fn reverse_raw(dir: Direction, candidate: &str) -> String {
        let candidate = ck(dir, candidate);
        let reverse = match dir {
            Direction::ToRu => Direction::ToEn,
            Direction::ToEn => Direction::ToRu,
        };
        candidate
            .chars()
            .map(|ch| lng_core::layout::map_char(ch, reverse).expect("reverse key"))
            .collect()
    }

    #[test]
    fn day_counter_and_stamp_are_monotonic_without_wrap() {
        assert_eq!(day_from_unix_secs(0), 0);
        assert_eq!(day_from_unix_secs(86_399), 0);
        assert_eq!(day_from_unix_secs(86_400), 1);
        assert_eq!(day_from_unix_secs(u64::MAX), u32::MAX);

        assert_eq!(next_stamp_after(None), Some(1));
        assert_eq!(next_stamp_after(Some(0)), Some(1));
        assert_eq!(next_stamp_after(Some(41)), Some(42));
        assert_eq!(next_stamp_after(Some(u32::MAX - 1)), Some(u32::MAX));
        assert_eq!(next_stamp_after(Some(u32::MAX)), None);

        let mut next = Some(u32::MAX - 1);
        assert_eq!(take_stamp(&mut next), Some(u32::MAX - 1));
        assert_eq!(next, Some(u32::MAX));
        assert_eq!(take_stamp(&mut next), Some(u32::MAX));
        assert_eq!(next, None);
        assert_eq!(take_stamp(&mut next), None);
    }

    #[test]
    fn context_bucket_is_coarse_and_bounded() {
        assert_eq!(bucket_for_context("hello world "), ContextBucket::En);
        assert_eq!(bucket_for_context("привет мир "), ContextBucket::Ru);
        assert_eq!(bucket_for_context("12345 !!!"), ContextBucket::Unknown);
        assert_eq!(bucket_for_context(""), ContextBucket::Unknown);
        assert_eq!(bucket_for_context("abc где"), ContextBucket::Unknown);
        assert_eq!(bucket_for_context("αβγ"), ContextBucket::Other);
    }

    #[test]
    fn surface_identity_uses_hwnds_hashes_and_element_identity() {
        let base = test_surface(7);
        assert_eq!(base, test_surface(7));
        assert_ne!(base, test_surface(8));
        let other_class = surface_id(
            0x100,
            7,
            "other",
            "chrome_renderwidgethost",
            "chrome.exe",
            Some(0xE1),
        );
        assert_ne!(base.class_hash, other_class.class_hash);
        let other_process = surface_id(
            0x100,
            7,
            "chromewidgetwin",
            "chrome_renderwidgethost",
            "msedge.exe",
            Some(0xE1),
        );
        assert_ne!(base.process_hash, other_process.process_hash);
        assert_ne!(base, other_process);
        let other_field = test_surface_with(7, Some(0xE2));
        assert_ne!(base, other_field);
        assert_eq!(base.root, other_field.root);
        assert_eq!(base.input, other_field.input);
        assert_ne!(base.element_hash, other_field.element_hash);
        let from_values = element_hash_from_values(&[42, 100, 7]).unwrap();
        assert_eq!(from_values, element_hash_from_values(&[42, 100, 7]).unwrap());
        assert_ne!(from_values, element_hash_from_values(&[42, 100, 8]).unwrap());
        let hashed_surface = test_surface_with(7, Some(from_values));
        assert_eq!(hashed_surface.element_hash, Some(from_values));
        assert_eq!(element_hash_from_values(&[]), None);
        assert_eq!(element_hash_from_values(&vec![1; 65]), None);
    }

    #[test]
    fn effective_learning_requires_autocorrect_and_not_disabled() {
        assert!(effective_learning(true, false));
        assert!(!effective_learning(true, true));
        assert!(!effective_learning(false, false));
        assert!(!effective_learning(false, true));
    }

    #[test]
    fn capture_is_conservative_and_bounds_context() {
        let surface = test_surface(7);
        let mut req = request(surface, "I know ", "ghbdtn", "привет");
        req.automatic = false;
        assert!(capture_snapshot(&req).is_none());
        for mutate in [
            |r: &mut CaptureRequest<'_>| r.surface_admitted = false,
            |r: &mut CaptureRequest<'_>| r.sensitive_surface = true,
            |r: &mut CaptureRequest<'_>| r.command_or_code = true,
            |r: &mut CaptureRequest<'_>| r.lng_injected = true,
            |r: &mut CaptureRequest<'_>| r.typed = "",
            |r: &mut CaptureRequest<'_>| r.output = "two words",
            |r: &mut CaptureRequest<'_>| r.surface.element_hash = None,
        ] {
            let mut req = request(surface, "I know ", "ghbdtn", "привет");
            mutate(&mut req);
            assert!(capture_snapshot(&req).is_none());
        }
        let long_context = format!("{}I know ", "a".repeat(300));
        let snap = capture_snapshot(&request(surface, &long_context, "ghbdtn", "привет")).unwrap();
        assert!(snap.context_truncated);
        assert_eq!(snap.context_tail.chars().count(), FEEDBACK_MAX_CONTEXT_CHARS);
        assert!(snap.context_tail.ends_with("I know "));
        assert_eq!(snap.state, FeedbackState::Pending);
        assert!(snap.automatic);
        assert_eq!(snap.paste_epoch, 0);
    }

    #[test]
    fn unchanged_output_and_next_normal_word_are_not_feedback() {
        let mut snap = snapshot();
        let mut obs = observation(test_surface(7), "I know привет ", "world");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::NoChange);
        assert_eq!(snap.state, FeedbackState::Consumed);

        let mut snap = snapshot();
        obs.context = "I know привет foo ";
        obs.word = "bar";
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::NoChange);
        assert_eq!(snap.state, FeedbackState::Consumed);

        // Continuing after the corrected output never counts as correction or
        // reversion even when the next word is itself alphabetic.
        let mut snap = snapshot();
        obs.context = "I know привет ";
        obs.word = "ghbdtn";
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::NoChange);
    }

    #[test]
    fn exact_position_reversion_is_detected() {
        let surface = test_surface(7);
        // Manual/later check on the reverted word itself.
        let mut snap = snapshot();
        let mut obs = observation(surface, "I know ", "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Reversion);
        assert_eq!(snap.state, FeedbackState::Consumed);

        // Reverted word followed by a normal next word before the next check.
        let mut snap = snapshot();
        obs.context = "I know ghbdtn ";
        obs.word = "world";
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Reversion);
        assert_eq!(snap.state, FeedbackState::Consumed);

        // Reversion to the original typed case-insensitively normalized token.
        let mut snap = snapshot();
        obs.context = "I know ";
        obs.word = "Ghbdtn";
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Reversion);
    }

    #[test]
    fn explicit_correction_to_different_alphabetic_token_is_detected() {
        let surface = test_surface(7);
        let mut snap = snapshot();
        let mut obs = observation(surface, "I know ", "пока");
        assert_eq!(
            evaluate_feedback(&mut snap, &obs),
            FeedbackVerdict::Correction {
                token: "пока".to_string()
            }
        );
        assert_eq!(snap.state, FeedbackState::Consumed);

        let mut snap = snapshot();
        obs.context = "I know пока ";
        obs.word = "world";
        assert_eq!(
            evaluate_feedback(&mut snap, &obs),
            FeedbackVerdict::Correction {
                token: "пока".to_string()
            }
        );

        // Case-only change to the same LNG output is not new evidence.
        let mut snap = snapshot();
        obs.context = "I know ";
        obs.word = "Привет";
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::NoChange);
    }

    #[test]
    fn changed_prefix_or_ambiguous_context_is_ignored() {
        let surface = test_surface(7);
        let mut snap = snapshot();
        let obs = observation(surface, "You know ", "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        assert_eq!(snap.state, FeedbackState::Revoked);

        // A short stored prefix is exact: inserted or changed document prefix
        // is ignored rather than suffix-aligned.
        let mut snap = snapshot();
        let obs = observation(surface, "X I know ", "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);

        // Two tokens between anchor and check word after a different token is
        // ambiguous, not a single-token correction.
        let mut snap = snapshot();
        let obs = observation(surface, "I know пока foo ", "bar");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);

        // Inserted prefix before the previous output with an empty snapshot
        // anchor is also ignored rather than treated as a correction.
        let mut snap = capture_snapshot(&request(surface, "", "ghbdtn", "привет")).unwrap();
        let obs = observation(surface, "foo привет ", "world");
        let mut obs = obs;
        obs.at_doc_start = true;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);

        // Empty-anchor snapshot requires the current read to be at doc start.
        let mut snap = capture_snapshot(&request(surface, "", "ghbdtn", "привет")).unwrap();
        let mut obs = observation(surface, "привет ", "world");
        obs.word = "world";
        obs.context = "привет ";
        // Context is "привет " after anchor at doc start -> unchanged output.
        obs.at_doc_start = true;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::NoChange);
        let mut snap = capture_snapshot(&request(surface, "", "ghbdtn", "привет")).unwrap();
        let mut obs = observation(surface, "привет ", "world");
        obs.at_doc_start = false;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
    }

    #[test]
    fn truncated_context_sliding_window_aligns_to_position() {
        let surface = test_surface(7);
        let old_context = format!("{}I know ", "a".repeat(200));
        let capture = capture_snapshot(&request(surface, &old_context, "ghbdtn", "привет")).unwrap();
        assert!(capture.context_truncated);
        let ctx = capture.context_tail.clone();
        let slide = |suffix: &str| {
            let start = ctx.char_indices().nth(7).map(|(i, _)| i).unwrap();
            format!("{}{}", &ctx[start..], suffix)
        };

        let slid_out = slide("привет ");
        let mut snap = capture.clone();
        let mut obs = observation(surface, &slid_out, "world");
        obs.at_doc_start = false;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::NoChange);

        let slid_revert = slide("ghbdtn ");
        let mut snap = capture.clone();
        let mut obs = observation(surface, &slid_revert, "world");
        obs.at_doc_start = false;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Reversion);

        let slid_correct = slide("пока ");
        let mut snap = capture;
        let mut obs = observation(surface, &slid_correct, "world");
        obs.at_doc_start = false;
        assert_eq!(
            evaluate_feedback(&mut snap, &obs),
            FeedbackVerdict::Correction {
                token: "пока".to_string()
            }
        );
    }

    #[test]
    fn stale_snapshots_are_ignored() {
        let surface = test_surface(7);
        let mut snap = snapshot();
        let mut obs = observation(surface, "I know ", "ghbdtn");
        obs.at_ms = snap.captured_ms + FEEDBACK_MAX_AGE_MS;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Reversion);

        let mut snap = snapshot();
        let mut obs = observation(surface, "I know ", "ghbdtn");
        obs.at_ms = snap.captured_ms + FEEDBACK_MAX_AGE_MS + 1;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        assert_eq!(snap.state, FeedbackState::Revoked);

        let mut snap = snapshot();
        let mut obs = observation(surface, "I know ", "ghbdtn");
        obs.at_ms = snap.captured_ms - 1;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
    }

    #[test]
    fn invalid_injected_pasted_sensitive_and_disabled_observations_are_ignored() {
        let surface = test_surface(7);
        for mutate in [
            |o: &mut FeedbackObservation<'_>| o.check_valid = false,
            |o: &mut FeedbackObservation<'_>| o.user_driven = false,
            |o: &mut FeedbackObservation<'_>| o.personalization_enabled = false,
            |o: &mut FeedbackObservation<'_>| o.lng_injected = true,
            |o: &mut FeedbackObservation<'_>| o.pasted = true,
            |o: &mut FeedbackObservation<'_>| o.sensitive_surface = true,
            |o: &mut FeedbackObservation<'_>| o.command_or_code = true,
            |o: &mut FeedbackObservation<'_>| o.paste_epoch = 1,
            |o: &mut FeedbackObservation<'_>| o.check_serial = 10,
            |o: &mut FeedbackObservation<'_>| o.check_serial = 5,
        ] {
            let mut snap = snapshot();
            let mut obs = observation(surface, "I know ", "ghbdtn");
            mutate(&mut obs);
            assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
            assert_eq!(snap.state, FeedbackState::Revoked);
        }

        // A snapshot carrying a forbidden flag or marked non-explicit is inert.
        let mut snap = snapshot();
        snap.flags.sensitive_surface = true;
        let obs = observation(surface, "I know ", "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        let mut snap = snapshot();
        snap.automatic = false;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        let mut snap = snapshot();
        snap.flags.explicit_user_edit = false;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);

        // A snapshot already consumed/revoked cannot produce another event.
        let mut snap = snapshot();
        snap.state = FeedbackState::Revoked;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
    }

    #[test]
    fn surface_or_field_change_ignored_and_snapshot_revoked() {
        // Regression: two empty fields sharing one HWND (Chrome/Electron).
        // Field A doc-start edit ghbdtn -> привет; user clicks field B in the
        // same HWND and types hello. The different UIA element identity must
        // not be classified as a correction/reversion.
        let field_a = test_surface_with(7, Some(0xA1));
        let field_b = test_surface_with(7, Some(0xB2));
        let mut snap =
            capture_snapshot(&request(field_a, "", "ghbdtn", "привет")).unwrap();
        let mut obs = observation(field_b, "", "hello");
        obs.at_doc_start = true;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        assert_eq!(snap.state, FeedbackState::Revoked);
        let obs_again = observation(field_a, "", "hello");
        assert_eq!(
            evaluate_feedback(&mut snap, &obs_again),
            FeedbackVerdict::Ignore
        );

        // Same HWND/other non-empty context field also fails closed.
        let mut snap = snapshot();
        let obs = observation(test_surface_with(7, Some(0xB2)), "I know ", "пока");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        assert_eq!(snap.state, FeedbackState::Revoked);

        // Different window/input is also revoked rather than carried over.
        let mut snap = snapshot();
        let obs = observation(test_surface(8), "I know ", "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        assert_eq!(snap.state, FeedbackState::Revoked);

        // Same element identity still works.
        let mut snap = snapshot();
        let obs = observation(test_surface(7), "I know ", "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Reversion);
        assert_eq!(snap.state, FeedbackState::Consumed);
    }

    #[test]
    fn missing_element_identity_fails_closed() {
        let no_identity = test_surface_with(7, None);
        assert!(capture_snapshot(&request(no_identity, "", "ghbdtn", "привет")).is_none());

        // A snapshot whose element identity is missing is inert.
        let mut snap = snapshot();
        snap.surface.element_hash = None;
        let obs = observation(test_surface(7), "I know ", "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        assert_eq!(snap.state, FeedbackState::Revoked);

        // An observation whose element identity is missing fails closed even
        // if the snapshot identity exists.
        let mut snap = snapshot();
        let mut obs = observation(test_surface(7), "I know ", "ghbdtn");
        obs.surface.element_hash = None;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        assert_eq!(snap.state, FeedbackState::Revoked);
    }

    #[test]
    fn barrier_epoch_captured_before_write_mismatch_is_ignored() {
        // A paste/injection barrier bump between the pre-write capture epoch
        // and the later check makes the snapshot epoch differ from the
        // observation epoch, so no evidence is produced.
        let mut snap = snapshot();
        assert_eq!(snap.paste_epoch, 0);
        let mut obs = observation(test_surface(7), "I know ", "ghbdtn");
        obs.paste_epoch = 1;
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        assert_eq!(snap.state, FeedbackState::Revoked);

        let mut snap = snapshot();
        let obs = observation(test_surface(7), "I know ", "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Reversion);
    }

    #[test]
    fn non_alphabetic_or_too_long_replacements_are_ignored() {
        let surface = test_surface(7);
        for token in [
            "123",
            "ghbdtn_var",
            "foo/bar",
            "gh,bdtn",
            "ghbdtn42",
            "ghbdtnпривет",
            &"a".repeat(33),
            "αβγ",
        ] {
            let mut snap = snapshot();
            let obs = observation(surface, "I know ", token);
            assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore, "{token}");
        }
        let mut snap = snapshot();
        let long_context = "x".repeat(FEEDBACK_MAX_OBSERVATION_CONTEXT_CHARS + 1);
        let obs = observation(surface, &long_context, "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
    }

    #[test]
    fn barrier_epoch_and_revoke_clear_pending_snapshot() {
        let epoch = current_paste_epoch();
        note_paste_or_injection();
        assert_eq!(current_paste_epoch(), epoch + 1);
        {
            let mut slot = FEEDBACK.lock().unwrap();
            *slot = Some(snapshot());
        }
        let before = current_paste_epoch();
        revoke_feedback();
        assert!(current_paste_epoch() > before);
        assert!(FEEDBACK.lock().unwrap().is_none());
    }

    #[test]
    fn accepted_feedback_records_and_duplicate_stamps_are_rejected() {
        let key = PersonalKey::new([7u8; 16]);
        let mut store = PersonalStore::new(key.clone());
        let snapshot = snapshot();
        let mut reversion_obs = observation(test_surface(7), "I know ", "ghbdtn");
        let mut snap = snapshot.clone();
        let reversion = evaluate_feedback(&mut snap, &reversion_obs);
        let evidence = evidence_for_verdict(&snapshot, &reversion).unwrap();
        let mut next = next_stamp_after(store.max_stamp());
        let stamp1 = take_stamp(&mut next).unwrap();
        let event1 = PersonalEvent {
            direction: Direction::ToRu,
            context: ContextBucket::En,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: stamp1,
            evidence,
        };
        assert_eq!(store.record(&event1, 10), RecordOutcome::Recorded { weight: 1 });

        // Duplicate stamping (same/older stamp) is ignored by the core and
        // does not overwrite or advance the request.
        let duplicate = PersonalEvent {
            independent_stamp: stamp1,
            ..event1
        };
        assert_eq!(
            store.record(&duplicate, 10),
            RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
        );

        // A second independent reversion with the next stamp reaches threshold.
        reversion_obs.check_serial = 30;
        let mut snap = snapshot.clone();
        let reversion = evaluate_feedback(&mut snap, &reversion_obs);
        let evidence = evidence_for_verdict(&snapshot, &reversion).unwrap();
        let stamp2 = take_stamp(&mut next).unwrap();
        assert!(stamp2 > stamp1);
        let event2 = PersonalEvent {
            independent_stamp: stamp2,
            evidence,
            ..event1
        };
        assert_eq!(store.record(&event2, 10), RecordOutcome::Recorded { weight: 2 });
        let bias = store.lookup(
            Direction::ToRu,
            &tk(Direction::ToRu, "ghbdtn"),
            &ck(Direction::ToRu, "привет"),
            ContextBucket::En,
            10,
        );
        assert_eq!(bias.kind, BiasKind::Keep);
        assert!(bias.active);
        assert!(bias_from_store(&store, Direction::ToRu, "ghbdtn", "привет", ContextBucket::En, 10).is_some());

        // No raw tokens are present in the persisted encoding or debug output.
        let bytes = store.encode().unwrap();
        assert!(!bytes.windows(6).any(|window| window == b"ghbdtn"));
        assert!(!bytes.windows(12).any(|window| window == "привет".as_bytes()));
        let debug_snapshot = format!("{:?}", snapshot);
        assert!(!debug_snapshot.contains("ghbdtn"));
        assert!(!debug_snapshot.contains("привет"));
        assert!(!debug_snapshot.contains("I know"));
        let debug_event = format!("{:?}", event1);
        assert!(!debug_event.contains("ghbdtn"));
        assert!(!debug_event.contains("привет"));
        let debug_verdict = format!("{:?}", FeedbackVerdict::Correction { token: "пока".into() });
        assert!(!debug_verdict.contains("пока"));

        // Fresh store reset/encode should not retain old entries.
        let mut cleared = store;
        cleared.reset();
        assert!(cleared.is_empty());
        assert_eq!(next_stamp_after(cleared.max_stamp()), Some(1));
    }

    #[test]
    fn bias_mapping_requires_active_real_bias_only() {
        let mut store = PersonalStore::new(PersonalKey::new([9u8; 16]));
        let dir = Direction::ToRu;
        let context = ContextBucket::En;
        assert_eq!(bias_from_store(&store, dir, "ghbdtn", "привет", context, 20), None);

        let typed = tk(dir, "ghbdtn");
        let correction = PersonalEvidence::CorrectedTo {
            typed_token: &typed,
            candidate_output: "привет",
        };
        let event1 = PersonalEvent {
            direction: dir,
            context,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: 1,
            evidence: correction,
        };
        assert!(matches!(
            store.record(&event1, 20),
            RecordOutcome::Recorded { weight: 1 }
        ));
        // Sub-threshold: no bias is exposed.
        assert_eq!(bias_from_store(&store, dir, "ghbdtn", "привет", context, 20), None);
        let event2 = PersonalEvent {
            independent_stamp: 2,
            ..event1
        };
        assert!(matches!(
            store.record(&event2, 20),
            RecordOutcome::Recorded { weight: 2 }
        ));
        let prefer = bias_from_store(&store, dir, "ghbdtn", "привет", context, 20).unwrap();
        assert!((0.5..=0.8).contains(&prefer));

        // Unknown/invalid tokens and disabled stores map to None, never fake 0.
        assert_eq!(bias_from_store(&store, dir, "ghbdtn", "другое", context, 20), None);
        assert_eq!(bias_from_store(&store, dir, "", "привет", context, 20), None);
        let disabled = PersonalStore::new(PersonalKey::zero());
        assert_eq!(
            bias_from_store(&disabled, dir, "ghbdtn", "привет", context, 20),
            None
        );

        // Negative Keep mapping after two reverts.
        let mut keep_store = PersonalStore::new(PersonalKey::new([3u8; 16]));
        let revert = PersonalEvidence::RevertedToTyped {
            typed_token: &typed,
        };
        let revert1 = PersonalEvent {
            direction: dir,
            context,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: 1,
            evidence: revert,
        };
        assert!(matches!(
            keep_store.record(&revert1, 20),
            RecordOutcome::Recorded { weight: 1 }
        ));
        let revert2 = PersonalEvent {
            independent_stamp: 2,
            ..revert1
        };
        assert!(matches!(
            keep_store.record(&revert2, 20),
            RecordOutcome::Recorded { weight: 2 }
        ));
        let keep = bias_from_store(&keep_store, dir, "ghbdtn", "привет", context, 20).unwrap();
        assert!((-1.2..=-0.8).contains(&keep));
    }

    #[test]
    fn load_status_enum_remains_compatible_with_host_handling() {
        // Compile-time/documentation guard: host distinguishes all outcomes
        // without treating WrongKey as recoverable corruption.
        let statuses = [
            LoadStatus::Fresh,
            LoadStatus::WrongKey,
            LoadStatus::Disabled,
            LoadStatus::IoError,
            LoadStatus::Recovered(PersonalError::ChecksumMismatch),
        ];
        assert_eq!(statuses.len(), 5);
    }

    fn assert_same_decision(a: &lng_core::Decision, b: &lng_core::Decision) {
        assert_eq!(a.action, b.action);
        assert_eq!(a.output, b.output);
        assert_eq!(a.confidence.to_bits(), b.confidence.to_bits());
        assert_eq!(a.trigger, b.trigger);
        assert_eq!(a.reason, b.reason);
        assert_eq!(a.features, b.features);
    }

    #[test]
    fn disabled_personalization_gate_is_identical_to_legacy() {
        for (auto_correct, disable_personalization) in
            [(false, false), (true, true), (false, true)]
        {
            let enabled = effective_learning(auto_correct, disable_personalization);
            assert!(!enabled);
            let legacy = lng_core::decide_context("ye", Direction::ToRu, "Я хочу сказать ", 0.0);
            let d = if enabled {
                lng_core::decide_context_personal("ye", Direction::ToRu, "Я хочу сказать ", 0.0, |_| {
                    Some(0.8)
                })
            } else {
                legacy.clone()
            };
            assert_same_decision(&d, &legacy);
        }
        assert!(effective_learning(true, false));
    }

    #[test]
    fn personalized_pipeline_is_identical_when_disabled_or_subthreshold() {
        use lng_core::personal::RecordOutcome;
        for (word, dir, ctx) in [
            ("ye", Direction::ToRu, "Я хочу сказать "),
            ("deps", Direction::ToRu, ""),
            ("ghbdtn", Direction::ToRu, "Я хочу сказать "),
            ("ghbdtn", Direction::ToRu, "const "),
            ("ghbdtn_var", Direction::ToRu, "Я хочу сказать "),
            ("ауыл", Direction::ToEn, "В Казахстане говорят "),
            ("руддщ", Direction::ToEn, "I want "),
        ] {
            let bucket = bucket_for_context(ctx);
            let legacy = lng_core::decide_context(word, dir, ctx, 0.0);

            // Disabled preference and a disabled (zero-key) store never emit bias.
            let disabled_store = PersonalStore::new(PersonalKey::zero());
            assert_eq!(
                bias_from_store(&disabled_store, dir, word, "ну", bucket, 10),
                None
            );
            let disabled = lng_core::decide_context_personal(word, dir, ctx, 0.0, |_| None);
            assert_same_decision(&disabled, &legacy);

            // Enabled but empty store / single sub-threshold event is identical.
            let mut store = PersonalStore::new(PersonalKey::new([4u8; 16]));
            if let Some(typed) = typed_key(dir, word) {
                let first = PersonalEvent {
                    direction: dir,
                    context: bucket,
                    flags: EvidenceFlags::explicit_user_edit(),
                    independent_stamp: 1,
                    evidence: PersonalEvidence::RevertedToTyped {
                        typed_token: &typed,
                    },
                };
                match store.record(&first, 10) {
                    RecordOutcome::Recorded { .. } | RecordOutcome::Ignored(_) => {}
                }
            }
            let personalized =
                lng_core::decide_context_personal(word, dir, ctx, 0.0, |candidate| {
                    bias_from_store(&store, dir, word, candidate, bucket, 10)
                });
            assert_same_decision(&personalized, &legacy);
        }

        // Wrong key and missing token/candidate information return None.
        let mut wrong_key = PersonalStore::new(PersonalKey::new([5u8; 16]));
        let ye_key = tk(Direction::ToRu, "ye");
        let event = PersonalEvent {
            direction: Direction::ToRu,
            context: ContextBucket::Ru,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: 1,
            evidence: PersonalEvidence::RevertedToTyped {
                typed_token: &ye_key,
            },
        };
        assert!(matches!(
            wrong_key.record(&event, 10),
            RecordOutcome::Recorded { .. }
        ));
        assert_eq!(
            bias_from_store(
                &wrong_key,
                Direction::ToRu,
                "ye",
                "ну",
                ContextBucket::Ru,
                10
            ),
            None
        );
        let valid = PersonalStore::new(PersonalKey::new([6u8; 16]));
        assert_eq!(
            bias_from_store(
                &valid,
                Direction::ToRu,
                "",
                "ну",
                ContextBucket::Ru,
                10
            ),
            None
        );
        assert_eq!(
            bias_from_store(
                &valid,
                Direction::ToRu,
                "ye",
                "",
                ContextBucket::Ru,
                10
            ),
            None
        );
    }

    #[test]
    fn two_reverted_events_produce_active_keep_bias_through_engine() {
        use lng_core::personal::RecordOutcome;
        let dir = Direction::ToRu;
        let ctx = "Я хочу сказать ";
        let bucket = bucket_for_context(ctx);
        assert_eq!(bucket, ContextBucket::Ru);
        let mut store = PersonalStore::new(PersonalKey::new([8u8; 16]));
        let ye_key = tk(dir, "ye");
        for stamp in [1u32, 2u32] {
            let event = PersonalEvent {
                direction: dir,
                context: bucket,
                flags: EvidenceFlags::explicit_user_edit(),
                independent_stamp: stamp,
                evidence: PersonalEvidence::RevertedToTyped {
                    typed_token: &ye_key,
                },
            };
            assert!(matches!(
                store.record(&event, 10),
                RecordOutcome::Recorded { .. }
            ));
        }
        let delta = bias_from_store(&store, dir, "ye", "ну", bucket, 10).expect("active keep bias");
        assert!(delta.is_finite());
        assert!((-1.2..=-0.8).contains(&delta));

        let legacy = lng_core::decide_context("ye", dir, ctx, 0.0);
        assert_eq!(legacy.action, lng_core::Action::Replace);
        assert_eq!(legacy.output, "ну");
        assert_eq!(
            lng_core::correction_context("ye", dir, ctx, 0.0).as_deref(),
            Some("ну")
        );

        // The host closure passes the real active Keep delta through the engine.
        let personalized = lng_core::decide_context_personal("ye", dir, ctx, 0.0, |candidate| {
            bias_from_store(&store, dir, "ye", candidate, bucket, 10)
        });
        assert_eq!(personalized.action, lng_core::Action::Keep);
        assert_eq!(personalized.output, "ye");
        assert_eq!(personalized.reason, "personal_keep_preference");
        assert!(personalized.features.personal_bias_applied < 0.0);
        assert!((0.0..=1.0).contains(&personalized.confidence));
        assert_eq!(
            lng_core::correction_context_personal("ye", dir, ctx, 0.0, |candidate| {
                bias_from_store(&store, dir, "ye", candidate, bucket, 10)
            }),
            None
        );

        // Wrong bucket, wrong direction, wrong key, and stale day emit no bias.
        assert_eq!(
            bias_from_store(&store, dir, "ye", "ну", ContextBucket::En, 10),
            None
        );
        assert_eq!(
            bias_from_store(&store, Direction::ToEn, "ye", "ну", bucket, 10),
            None
        );
        assert_eq!(
            bias_from_store(&store, dir, "ye", "ну", bucket, 10 + 400),
            None
        );
        // Wrong-key decode fails closed; a store opened under the wrong key
        // exposes no bias and matches the legacy decision byte-for-byte.
        let encoded = store.encode().unwrap();
        assert!(matches!(
            PersonalStore::decode(&PersonalKey::new([7u8; 16]), &encoded),
            Err(PersonalError::WrongKey)
        ));
        let wrong_key_store = PersonalStore::new(PersonalKey::new([7u8; 16]));
        let wrong_key = lng_core::decide_context_personal("ye", dir, ctx, 0.0, |candidate| {
            bias_from_store(&wrong_key_store, dir, "ye", candidate, bucket, 10)
        });
        assert_same_decision(&wrong_key, &legacy);
        // Disabled (zero) key also yields no bias and the identical legacy result.
        let disabled = PersonalStore::new(PersonalKey::zero());
        let unchanged = lng_core::decide_context_personal("ye", dir, ctx, 0.0, |candidate| {
            bias_from_store(&disabled, dir, "ye", candidate, bucket, 10)
        });
        assert_same_decision(&unchanged, &legacy);
    }

    #[test]
    fn two_corrected_events_produce_active_prefer_bias_through_engine() {
        use lng_core::personal::RecordOutcome;
        let dir = Direction::ToRu;
        let bucket = bucket_for_context("");
        assert_eq!(bucket, ContextBucket::Unknown);
        let mut store = PersonalStore::new(PersonalKey::new([9u8; 16]));
        let deps_key = tk(dir, "deps");
        for stamp in [1u32, 2u32] {
            let event = PersonalEvent {
                direction: dir,
                context: bucket,
                flags: EvidenceFlags::explicit_user_edit(),
                independent_stamp: stamp,
                evidence: PersonalEvidence::CorrectedTo {
                    typed_token: &deps_key,
                    candidate_output: "вузы",
                },
            };
            assert!(matches!(
                store.record(&event, 10),
                RecordOutcome::Recorded { .. }
            ));
        }
        let delta =
            bias_from_store(&store, dir, "deps", "вузы", bucket, 10).expect("active prefer bias");
        assert!(delta.is_finite());
        assert!((0.5..=0.8).contains(&delta));
        assert_eq!(
            bias_from_store(&store, dir, "deps", "сфер", bucket, 10),
            None
        );

        let legacy = lng_core::decide_context("deps", dir, "", 0.0);
        assert_eq!(legacy.action, lng_core::Action::Keep);
        assert_eq!(lng_core::correction_context("deps", dir, "", 0.0), None);

        let personalized = lng_core::decide_context_personal("deps", dir, "", 0.0, |candidate| {
            bias_from_store(&store, dir, "deps", candidate, bucket, 10)
        });
        assert_eq!(personalized.action, lng_core::Action::Replace);
        assert_eq!(personalized.output, "вузы");
        assert_eq!(personalized.reason, "personal_prefer_rescued");
        assert!(personalized.features.personal_bias_applied > 0.0);
        assert!((0.0..=1.0).contains(&personalized.confidence));
        assert_eq!(
            lng_core::correction_context_personal("deps", dir, "", 0.0, |candidate| {
                bias_from_store(&store, dir, "deps", candidate, bucket, 10)
            })
            .as_deref(),
            Some("вузы")
        );

        // Candidate mismatch stays legacy Keep; disabled/wrong bucket no bias.
        let mismatch = lng_core::decide_context_personal("deps", dir, "", 0.0, |candidate| {
            if candidate == "сфер" {
                bias_from_store(&store, dir, "deps", candidate, bucket, 10)
            } else {
                None
            }
        });
        assert_same_decision(&mismatch, &legacy);
        assert_eq!(
            bias_from_store(&store, dir, "deps", "вузы", ContextBucket::En, 10),
            None
        );
        assert_eq!(
            bias_from_store(&store, Direction::ToEn, "deps", "вузы", bucket, 10),
            None
        );
    }

    #[test]
    fn canonical_keys_are_injective_script_checked_and_punctuation_safe() {
        use lng_core::personal::RecordOutcome;
        // Candidate keys preserve target letters (ю/б/ё/х etc) and strip only
        // real outer sentence punctuation/quotes/brackets; script must match
        // direction.
        assert_eq!(candidate_key(Direction::ToRu, "«Привет!»").as_deref(), Some("привет"));
        assert_eq!(candidate_key(Direction::ToRu, "привет.").as_deref(), Some("привет"));
        assert_eq!(candidate_key(Direction::ToRu, "приветю").as_deref(), Some("приветю"));
        assert_eq!(candidate_key(Direction::ToRu, "ghbdtn"), None);
        assert_eq!(candidate_key(Direction::ToEn, "привет"), None);
        assert_eq!(candidate_key(Direction::ToEn, "Hello!").as_deref(), Some("hello"));
        for bad in ["", "!!!", "gh.bdtn", "ghbdtn_var", "ghbdtn42", "ghbdtnпривет", "αβγ", &"a".repeat(33)] {
            assert_eq!(candidate_key(Direction::ToRu, bad), None, "ToRu {bad:?}");
        }

        // Typed keys map the full ToRu key sequence (including layout
        // punctuation keys) injectively and tag the result so it is distinct
        // from target candidates.
        assert_eq!(typed_key(Direction::ToRu, "to`").as_deref(), Some("яещё"));
        assert_eq!(typed_key(Direction::ToRu, "to").as_deref(), Some("яещ"));
        assert_ne!(typed_key(Direction::ToRu, "to`"), typed_key(Direction::ToRu, "to"));
        assert_eq!(typed_key(Direction::ToRu, "ghbdtn;").as_deref(), Some("яприветж"));
        assert_eq!(typed_key(Direction::ToRu, "ghbdtn").as_deref(), Some("япривет"));
        assert_eq!(typed_key(Direction::ToRu, "ghbdtn.").as_deref(), Some("яприветю"));
        assert_ne!(typed_key(Direction::ToRu, "ghbdtn;"), typed_key(Direction::ToRu, "ghbdtn"));
        assert_ne!(typed_key(Direction::ToRu, "ghbdtn."), typed_key(Direction::ToRu, "ghbdtn"));
        assert_eq!(typed_key(Direction::ToRu, "k.,k.").as_deref(), Some("ялюблю"));
        assert_eq!(typed_key(Direction::ToRu, "cgfcb,j").as_deref(), Some("яспасибо"));
        for suffix in ["!", "?", "…", "—", "–"] {
            assert_eq!(
                typed_key(Direction::ToRu, &format!("ghbdtn{suffix}")).as_deref(),
                Some("япривет"),
                "{suffix}"
            );
        }
        assert_eq!(typed_key(Direction::ToRu, "«ghbdtn!»").as_deref(), Some("япривет"));
        assert_eq!(typed_key(Direction::ToRu, "ghbdtn.com"), None);
        assert_eq!(typed_key(Direction::ToRu, "www.ghbdtn"), None);
        assert_eq!(typed_key(Direction::ToRu, "user.name"), None);
        assert!(typed_key(Direction::ToRu, "ghbdtn;").is_some());
        assert!(typed_key(Direction::ToRu, "ghbdtn.").is_some());
        assert!(typed_key(Direction::ToEn, "Привет!").is_some());
        assert_eq!(typed_key(Direction::ToEn, "ghbdtn"), None);
        for bad in ["", "!!!", "ghbdtn_var", "ghbdtn!/", "αβγ"] {
            assert_eq!(typed_key(Direction::ToRu, bad), None, "typed ToRu {bad:?}");
        }
        for key in [
            tk(Direction::ToRu, "ghbdtn"),
            tk(Direction::ToRu, "ghbdtn."),
            tk(Direction::ToRu, "to`"),
            tk(Direction::ToRu, "k.,k."),
            tk(Direction::ToEn, "привет"),
        ] {
            assert!(is_canonical_typed_key(&key), "{key:?}");
            assert_ne!(key, ck(Direction::ToRu, "привет"));
            assert_ne!(key, ck(Direction::ToRu, "приветю"));
        }
        assert!(!is_canonical_typed_key("ghbdtn"));
        assert!(!is_canonical_typed_key("я"));

        // Punctuation-suffix typed `ghbdtn.` maps through the dot key to
        // `приветю`, while output `привет.` strips the real suffix to `привет`.
        let surface = test_surface(7);
        let snap = capture_snapshot(&request(surface, "I know ", "ghbdtn.", "привет.")).unwrap();
        assert_eq!(snap.typed, tk(Direction::ToRu, "ghbdtn."));
        assert_eq!(snap.output, "привет");

        let mut s = snap.clone();
        let obs = observation(surface, "I know привет. ", "world");
        assert_eq!(evaluate_feedback(&mut s, &obs), FeedbackVerdict::NoChange);

        let mut s = snap.clone();
        let obs = observation(surface, "I know ", "ghbdtn.");
        assert_eq!(evaluate_feedback(&mut s, &obs), FeedbackVerdict::Reversion);

        // `ghbdtn` is a different canonical typed key from `ghbdtn.`.
        let mut short = capture_snapshot(&request(surface, "I know ", "ghbdtn", "привет")).unwrap();
        let obs = observation(surface, "I know ", "ghbdtn.");
        assert_eq!(evaluate_feedback(&mut short, &obs), FeedbackVerdict::Ignore);

        let mut s = snap.clone();
        let obs = observation(surface, "I know ", "пока!");
        assert_eq!(
            evaluate_feedback(&mut s, &obs),
            FeedbackVerdict::Correction {
                token: "пока".to_string()
            }
        );

        let mut s = snap.clone();
        let obs = observation(surface, "I know пока! ", "world");
        assert_eq!(
            evaluate_feedback(&mut s, &obs),
            FeedbackVerdict::Correction {
                token: "пока".to_string()
            }
        );

        // Lookup canonicalizes raw typed/candidate tokens with case and real
        // trailing punctuation; an injective typed key does not match `ghbdtn`.
        let mut store = PersonalStore::new(PersonalKey::new([0x12; 16]));
        let typed = tk(Direction::ToRu, "ghbdtn.");
        for stamp in [1u32, 2u32] {
            let event = PersonalEvent {
                direction: Direction::ToRu,
                context: ContextBucket::En,
                flags: EvidenceFlags::explicit_user_edit(),
                independent_stamp: stamp,
                evidence: PersonalEvidence::CorrectedTo {
                    typed_token: &typed,
                    candidate_output: "привет",
                },
            };
            assert!(matches!(
                store.record(&event, 30),
                RecordOutcome::Recorded { .. }
            ));
        }
        assert!(bias_from_store(
            &store,
            Direction::ToRu,
            "Ghbdtn.",
            "Привет!",
            ContextBucket::En,
            30
        )
        .is_some());
        assert_eq!(
            bias_from_store(
                &store,
                Direction::ToRu,
                "ghbdtn",
                "Привет!",
                ContextBucket::En,
                30
            ),
            None
        );
        assert_eq!(
            bias_from_store(
                &store,
                Direction::ToRu,
                "Ghbdtn.",
                "привет_var",
                ContextBucket::En,
                30
            ),
            None
        );
        let bytes = store.encode().unwrap();
        assert!(!bytes.windows(7).any(|w| w == b"ghbdtn"));
        assert!(!bytes.windows("привет".len()).any(|w| w == "привет".as_bytes()));
        let debug_snapshot = format!("{:?}", snap);
        assert!(!debug_snapshot.contains("ghbdtn"));
        assert!(!debug_snapshot.contains("привет"));
    }

    #[test]
    fn take_two_stamps_are_atomic_and_monotonic() {
        let mut next = Some(10u32);
        assert_eq!(take_two_stamps(&mut next), Some((10, 11)));
        assert_eq!(next, Some(12));

        let mut next = Some(u32::MAX - 1);
        assert_eq!(take_two_stamps(&mut next), Some((u32::MAX - 1, u32::MAX)));
        assert_eq!(next, None);

        let mut next = Some(u32::MAX);
        assert_eq!(take_two_stamps(&mut next), None);
        assert_eq!(next, Some(u32::MAX));

        let mut next = None;
        assert_eq!(take_two_stamps(&mut next), None);
        assert_eq!(next, None);
    }

    #[test]
    fn correction_feedback_records_both_keep_and_prefer_with_two_stamps() {
        use lng_core::personal::RecordOutcome;
        let dir = Direction::ToRu;
        let day = 10;
        let surface = test_surface(7);
        let mut store = PersonalStore::new(PersonalKey::new([0x13; 16]));
        let mut next = Some(1u32);
        let snap = capture_snapshot(&request(surface, "I know ", "ghbdtn.", "привет.")).unwrap();

        let mut first = snap.clone();
        let verdict = evaluate_feedback(&mut first, &observation(surface, "I know ", "пока!"));
        assert_eq!(
            verdict,
            FeedbackVerdict::Correction {
                token: "пока".to_string()
            }
        );
        let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, day);
        assert!(outcome.recorded());
        assert_eq!(
            outcome,
            FeedbackRecordOutcome::Recorded {
                keep: RecordOutcome::Recorded { weight: 1 },
                prefer: Some(RecordOutcome::Recorded { weight: 1 }),
            }
        );
        assert_eq!(next, Some(3));
        assert_eq!(store.len(), 2);
        // Single correction is below threshold for both Keep and Prefer.
        assert_eq!(
            bias_from_store(&store, dir, "ghbdtn", "привет", ContextBucket::En, day),
            None
        );
        assert_eq!(
            bias_from_store(&store, dir, "gjrf", "пока", ContextBucket::En, day),
            None
        );

        let mut second = snap.clone();
        let verdict = evaluate_feedback(&mut second, &observation(surface, "I know ", "пока!"));
        let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, day);
        assert_eq!(
            outcome,
            FeedbackRecordOutcome::Recorded {
                keep: RecordOutcome::Recorded { weight: 2 },
                prefer: Some(RecordOutcome::Recorded { weight: 2 }),
            }
        );
        assert_eq!(next, Some(5));
        assert_eq!(store.len(), 2);

        let keep = bias_from_store(
            &store,
            dir,
            "Ghbdtn.",
            "Привет!",
            ContextBucket::En,
            day,
        )
        .expect("active Keep bias");
        assert!((-1.2..=-0.8).contains(&keep));
        assert_eq!(
            typed_key_for_candidate(dir, "пока").as_deref(),
            Some(tk(dir, "gjrf").as_str())
        );
        let prefer = bias_from_store(&store, dir, "gjrf", "пока", ContextBucket::En, day)
            .expect("active Prefer bias for corrected candidate");
        assert!((0.5..=0.8).contains(&prefer));
    }

    #[test]
    fn real_feedback_correction_flow_suppresses_marginal_engine_candidate() {
        use lng_core::personal::RecordOutcome;
        let ru = "Я хочу сказать ";
        let bucket = bucket_for_context(ru);
        assert_eq!(bucket, ContextBucket::Ru);
        let day = 20;
        let surface = test_surface(7);
        let snap = capture_snapshot(&request(surface, ru, "ye", "ну")).unwrap();
        assert_eq!(snap.typed, tk(Direction::ToRu, "ye"));
        assert_eq!(snap.output, "ну");
        let legacy = lng_core::decide_context("ye", Direction::ToRu, ru, 0.0);
        assert_eq!(legacy.action, lng_core::Action::Replace);
        assert_eq!(legacy.output, "ну");

        let mut store = PersonalStore::new(PersonalKey::new([0x14; 16]));
        let mut next = Some(1u32);
        for round in 0..2usize {
            let mut observation_snapshot = snap.clone();
            let verdict = evaluate_feedback(
                &mut observation_snapshot,
                &observation(surface, ru, "да!"),
            );
            assert_eq!(
                verdict,
                FeedbackVerdict::Correction {
                    token: "да".to_string()
                }
            );
            let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, day);
            assert!(matches!(
                outcome,
                FeedbackRecordOutcome::Recorded {
                    keep: RecordOutcome::Recorded { .. },
                    prefer: Some(RecordOutcome::Recorded { .. }),
                }
            ));
            if round == 0 {
                assert_eq!(
                    bias_from_store(&store, Direction::ToRu, "ye", "ну", bucket, day),
                    None
                );
                let d = lng_core::decide_context_personal(
                    "ye",
                    Direction::ToRu,
                    ru,
                    0.0,
                    |candidate| {
                        bias_from_store(
                            &store,
                            Direction::ToRu,
                            "ye",
                            candidate,
                            bucket,
                            day,
                        )
                    },
                );
                assert_eq!(d.action, lng_core::Action::Replace);
                assert_eq!(d.output, "ну");
            }
        }
        assert_eq!(next, Some(5));
        let keep = bias_from_store(&store, Direction::ToRu, "ye", "ну", bucket, day)
            .expect("active Keep bias");
        assert!((-1.2..=-0.8).contains(&keep));
        let prefer = bias_from_store(&store, Direction::ToRu, "lf", "да", bucket, day)
            .expect("active Prefer bias");
        assert!((0.5..=0.8).contains(&prefer));

        let suppressed = lng_core::decide_context_personal(
            "ye",
            Direction::ToRu,
            ru,
            0.0,
            |candidate| {
                bias_from_store(
                    &store,
                    Direction::ToRu,
                    "ye",
                    candidate,
                    bucket,
                    day,
                )
            },
        );
        assert_eq!(suppressed.action, lng_core::Action::Keep);
        assert_eq!(suppressed.output, "ye");
        assert_eq!(suppressed.reason, "personal_keep_preference");
        assert!(suppressed.features.personal_bias_applied < 0.0);

        let preferred = lng_core::decide_context_personal(
            "lf",
            Direction::ToRu,
            ru,
            0.0,
            |candidate| {
                bias_from_store(
                    &store,
                    Direction::ToRu,
                    "lf",
                    candidate,
                    bucket,
                    day,
                )
            },
        );
        assert_eq!(preferred.action, lng_core::Action::Replace);
        assert_eq!(preferred.output, "да");
        assert!(preferred.features.personal_bias_applied > 0.0);
    }

    #[test]
    fn reversion_feedback_records_keep_through_real_flow() {
        use lng_core::personal::RecordOutcome;
        let ru = "Я хочу сказать ";
        let bucket = bucket_for_context(ru);
        let day = 21;
        let surface = test_surface(7);
        let snap = capture_snapshot(&request(surface, ru, "ye", "ну")).unwrap();
        let mut store = PersonalStore::new(PersonalKey::new([0x15; 16]));
        let mut next = Some(1u32);
        for round in 0..2usize {
            let mut observation_snapshot = snap.clone();
            let verdict = evaluate_feedback(
                &mut observation_snapshot,
                &observation(surface, ru, "ye"),
            );
            assert_eq!(verdict, FeedbackVerdict::Reversion);
            let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, day);
            assert_eq!(
                outcome,
                FeedbackRecordOutcome::Recorded {
                    keep: RecordOutcome::Recorded {
                        weight: round as u16 + 1
                    },
                    prefer: None,
                }
            );
            if round == 0 {
                assert_eq!(
                    bias_from_store(&store, Direction::ToRu, "ye", "ну", bucket, day),
                    None
                );
            }
        }
        assert_eq!(next, Some(3));
        assert_eq!(store.len(), 1);
        let keep = bias_from_store(&store, Direction::ToRu, "ye", "ну", bucket, day)
            .expect("active Keep bias");
        assert!((-1.2..=-0.8).contains(&keep));
        let suppressed = lng_core::decide_context_personal(
            "ye",
            Direction::ToRu,
            ru,
            0.0,
            |candidate| {
                bias_from_store(
                    &store,
                    Direction::ToRu,
                    "ye",
                    candidate,
                    bucket,
                    day,
                )
            },
        );
        assert_eq!(suppressed.action, lng_core::Action::Keep);
        assert_eq!(suppressed.reason, "personal_keep_preference");
    }

    #[test]
    fn no_learning_for_code_identifiers_and_mixed_scripts() {
        let surface = test_surface(7);
        for (typed, output) in [
            ("ghbdtn_var", "привет"),
            ("ghbdtn.com", "привет"),
            ("ghbdtn.com!", "привет"),
            ("ghbdtn42", "привет"),
            ("ghbdtnпривет", "привет"),
            ("ghbdtn", "привет_var"),
            ("ghbdtn", "ghbdtn.com"),
            ("ghbdtn", "ghbdtn42"),
            ("ghbdtn", "ghbdtnпривет"),
            ("αβγ", "привет"),
        ] {
            assert!(
                capture_snapshot(&request(surface, "I know ", typed, output)).is_none(),
                "{typed:?} -> {output:?}"
            );
        }

        let base = snapshot();
        for bad in [
            "ghbdtn_var",
            "ghbdtn.com",
            "foo/bar",
            "ghbdtn42",
            "ghbdtnпривет",
            "gh,bdtn",
            "αβγ",
            &"a".repeat(33),
        ] {
            let mut s = base.clone();
            let obs = observation(surface, "I know ", bad);
            assert_eq!(evaluate_feedback(&mut s, &obs), FeedbackVerdict::Ignore, "{bad}");
        }

        let mut store = PersonalStore::new(PersonalKey::new([0x16; 16]));
        let mut next = Some(7u32);
        let mut bad_snapshot = base.clone();
        bad_snapshot.typed = "ghbdtn_var".to_string();
        assert_eq!(
            record_feedback_verdict(
                &mut store,
                &bad_snapshot,
                &FeedbackVerdict::Correction {
                    token: "пока!".to_string()
                },
                &mut next,
                22
            ),
            FeedbackRecordOutcome::NoEvidence
        );
        assert_eq!(next, Some(7));
        assert!(store.is_empty());
        assert_eq!(
            record_feedback_verdict(
                &mut store,
                &base,
                &FeedbackVerdict::Correction {
                    token: "пока_var".to_string()
                },
                &mut next,
                22
            ),
            FeedbackRecordOutcome::NoEvidence
        );
        assert_eq!(next, Some(7));
        assert!(store.is_empty());
    }

    #[test]
    fn correction_stamp_exhaustion_fails_closed() {
        use lng_core::personal::RecordOutcome;
        let snap = snapshot();
        let verdict = FeedbackVerdict::Correction {
            token: "пока".to_string(),
        };
        let mut store = PersonalStore::new(PersonalKey::new([0x17; 16]));
        let mut next = Some(u32::MAX);
        assert_eq!(
            record_feedback_verdict(&mut store, &snap, &verdict, &mut next, 23),
            FeedbackRecordOutcome::StampsExhausted
        );
        assert_eq!(next, Some(u32::MAX));
        assert!(store.is_empty());

        let mut next = Some(u32::MAX - 1);
        let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, 23);
        assert_eq!(
            outcome,
            FeedbackRecordOutcome::Recorded {
                keep: RecordOutcome::Recorded { weight: 1 },
                prefer: Some(RecordOutcome::Recorded { weight: 1 }),
            }
        );
        assert_eq!(next, None);
        assert_eq!(store.len(), 2);
        assert_eq!(
            record_feedback_verdict(&mut store, &snap, &verdict, &mut next, 23),
            FeedbackRecordOutcome::StampsExhausted
        );
    }

    #[test]
    fn full_store_lookup_with_mutex_stays_below_budget() {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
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
        let day = 0u32;
        let mut store = PersonalStore::new(PersonalKey::new([0x18; 16]));
        let candidate = ck(Direction::ToRu, "ну");
        for index in 0..511usize {
            let typed = tk(Direction::ToRu, &synthetic_word(index, 't'));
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
        let ye_key = tk(Direction::ToRu, "ye");
        for stamp in [512u32, 513u32] {
            let event = PersonalEvent {
                direction: Direction::ToRu,
                context: ContextBucket::Ru,
                flags: EvidenceFlags::explicit_user_edit(),
                independent_stamp: stamp,
                evidence: PersonalEvidence::RevertedToTyped {
                    typed_token: &ye_key,
                },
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
            let d = lng_core::decide_context_personal(
                "ye",
                Direction::ToRu,
                ru,
                0.0,
                |candidate| {
                    let guard = store.lock().ok()?;
                    bias_from_store(
                        &guard,
                        Direction::ToRu,
                        "ye",
                        candidate,
                        ContextBucket::Ru,
                        day,
                    )
                },
            );
            let elapsed = start.elapsed();
            assert_eq!(d.action, lng_core::Action::Keep);
            assert_eq!(d.reason, "personal_keep_preference");
            samples.push(elapsed);
        }
        samples.sort();
        let p95 = samples[samples.len() * 95 / 100];
        assert!(p95 < Duration::from_millis(5), "p95={p95:?}");
    }


    #[test]
    fn correction_candidates_with_layout_punctuation_activate_keep_and_prefer() {
        use lng_core::personal::RecordOutcome;
        let dir = Direction::ToRu;
        let day = 31;
        let surface = test_surface(7);
        let ctx = "Я хочу сказать ";
        let bucket = bucket_for_context(ctx);
        for (corrected, reverse_raw) in [
            ("спасибо", "cgfcb,j"),
            ("люблю", "k.,k."),
            ("приветю", "ghbdtn."),
            ("пока", "gjrf"),
            ("да", "lf"),
        ] {
            let snap = capture_snapshot(&request(surface, ctx, "ye", "ну")).unwrap();
            let mut store = PersonalStore::new(PersonalKey::new([0x20; 16]));
            let mut next = Some(1u32);
            for round in 0..2usize {
                let mut s = snap.clone();
                let verdict = evaluate_feedback(&mut s, &observation(surface, ctx, corrected));
                assert_eq!(
                    verdict,
                    FeedbackVerdict::Correction {
                        token: corrected.to_string()
                    }
                );
                let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, day);
                assert!(outcome.recorded());
                assert_eq!(
                    outcome,
                    FeedbackRecordOutcome::Recorded {
                        keep: RecordOutcome::Recorded {
                            weight: round as u16 + 1
                        },
                        prefer: Some(RecordOutcome::Recorded {
                            weight: round as u16 + 1
                        }),
                    }
                );
                assert_eq!(store.len(), 2);
                if round == 0 {
                    assert_eq!(
                        bias_from_store(&store, dir, "ye", "ну", bucket, day),
                        None
                    );
                    assert_eq!(
                        bias_from_store(&store, dir, reverse_raw, corrected, bucket, day),
                        None
                    );
                }
            }
            assert_eq!(next, Some(5));
            let keep = bias_from_store(&store, dir, "ye", "ну", bucket, day)
                .expect("active Keep for original engine output");
            assert!((-1.2..=-0.8).contains(&keep));
            let prefer = bias_from_store(&store, dir, reverse_raw, corrected, bucket, day)
                .expect("active Prefer for corrected candidate");
            assert!((0.5..=0.8).contains(&prefer));
            assert_eq!(
                typed_key_for_candidate(dir, corrected).as_deref(),
                Some(tk(dir, reverse_raw).as_str())
            );
            assert_ne!(tk(dir, reverse_raw), ck(dir, corrected));

            let suppressed = lng_core::decide_context_personal(
                "ye",
                dir,
                ctx,
                0.0,
                |candidate| {
                    bias_from_store(&store, dir, "ye", candidate, bucket, day)
                },
            );
            assert_eq!(suppressed.action, lng_core::Action::Keep);
            assert_eq!(suppressed.reason, "personal_keep_preference");
        }

        // Candidate `приветю` reverse-maps to `ghbdtn.`; when the snapshot typed
        // token is also `ghbdtn.`, Prefer would share the Keep group, so it is
        // skipped instead of cancelling Keep forever.
        let coll = capture_snapshot(&request(surface, ctx, "ghbdtn.", "привет.")).unwrap();
        let mut store = PersonalStore::new(PersonalKey::new([0x21; 16]));
        let mut next = Some(1u32);
        for round in 0..2usize {
            let mut s = coll.clone();
            let verdict = evaluate_feedback(&mut s, &observation(surface, ctx, "приветю"));
            assert_eq!(
                verdict,
                FeedbackVerdict::Correction {
                    token: "приветю".to_string()
                }
            );
            let outcome = record_feedback_verdict(&mut store, &coll, &verdict, &mut next, day);
            assert_eq!(
                outcome,
                FeedbackRecordOutcome::Recorded {
                    keep: RecordOutcome::Recorded {
                        weight: round as u16 + 1
                    },
                    prefer: None,
                }
            );
        }
        assert_eq!(next, Some(3));
        assert_eq!(store.len(), 1);
        let keep = bias_from_store(&store, dir, "ghbdtn.", "привет.", bucket, day)
            .expect("active Keep for original engine output");
        assert!((-1.2..=-0.8).contains(&keep));
        let bias = store.lookup(
            dir,
            &tk(dir, "ghbdtn."),
            &ck(dir, "приветю"),
            bucket,
            day,
        );
        assert_eq!(bias.kind, BiasKind::Keep);
        assert!(bias.active);

        // Wrong-script corrections create no unreachable Prefer entry and do
        // not consume stamps.
        let mut next = Some(50u32);
        let before = store.len();
        let outcome = record_feedback_verdict(
            &mut store,
            &coll,
            &FeedbackVerdict::Correction {
                token: "hello".to_string(),
            },
            &mut next,
            day,
        );
        assert_eq!(outcome, FeedbackRecordOutcome::NoEvidence);
        assert_eq!(next, Some(50));
        assert_eq!(store.len(), before);
        assert_eq!(candidate_key(dir, "hello"), None);
        assert_eq!(candidate_key(Direction::ToEn, "привет"), None);
        assert_eq!(typed_key(dir, "привет"), None);
        assert_eq!(typed_key(Direction::ToEn, "ghbdtn"), None);
    }

    #[test]
    fn real_flow_layout_punctuation_tokens_reach_bias_and_engine() {
        use lng_core::personal::RecordOutcome;
        let dir = Direction::ToRu;
        let day = 32;
        let surface = test_surface(7);
        let ctx = "Я хочу сказать ";
        let bucket = bucket_for_context(ctx);
        for (raw_typed, output, corrected) in [
            ("to`", "ещё", "уже"),
            ("k.,k.", "люблю", "обожаю"),
            ("cgfcb,j", "спасибо", "пожалуйста"),
            ("ghbdtn.", "привет.", "пока"),
        ] {
            let snap = capture_snapshot(&request(surface, ctx, raw_typed, output)).unwrap();
            assert_eq!(snap.typed, tk(dir, raw_typed));
            assert_eq!(snap.output, ck(dir, output));

            let mut s = snap.clone();
            let after_output = format!("{ctx}{output} ");
            let obs = observation(surface, &after_output, "world");
            assert_eq!(evaluate_feedback(&mut s, &obs), FeedbackVerdict::NoChange);

            let mut s = snap.clone();
            let obs = observation(surface, ctx, raw_typed);
            assert_eq!(evaluate_feedback(&mut s, &obs), FeedbackVerdict::Reversion);

            let mut store = PersonalStore::new(PersonalKey::new([0x22; 16]));
            let mut next = Some(1u32);
            for round in 0..2usize {
                let mut s = snap.clone();
                let verdict = evaluate_feedback(&mut s, &observation(surface, ctx, corrected));
                assert_eq!(
                    verdict,
                    FeedbackVerdict::Correction {
                        token: corrected.to_string()
                    }
                );
                let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, day);
                assert!(outcome.recorded());
                assert_eq!(
                    outcome,
                    FeedbackRecordOutcome::Recorded {
                        keep: RecordOutcome::Recorded {
                            weight: round as u16 + 1
                        },
                        prefer: Some(RecordOutcome::Recorded {
                            weight: round as u16 + 1
                        }),
                    }
                );
            }
            assert_eq!(next, Some(5));
            assert_eq!(store.len(), 2);
            let keep_delta = bias_from_store(&store, dir, raw_typed, output, bucket, day)
                .expect("active Keep bias for original engine output");
            assert!((-1.2..=-0.8).contains(&keep_delta));

            let correct_key = ck(dir, corrected);
            let reverse = reverse_raw(dir, corrected);
            assert_eq!(
                typed_key_for_candidate(dir, corrected).as_deref(),
                Some(tk(dir, &reverse).as_str())
            );
            let prefer_delta = bias_from_store(&store, dir, &reverse, corrected, bucket, day)
                .expect("active Prefer bias for corrected candidate");
            assert!((0.5..=0.8).contains(&prefer_delta));

            // Injectivity: layout-key-distinct typed tokens do not share bias.
            if raw_typed == "to`" {
                assert_eq!(
                    bias_from_store(&store, dir, "to", output, bucket, day),
                    None
                );
            }
            if raw_typed == "ghbdtn." {
                assert_eq!(
                    bias_from_store(&store, dir, "ghbdtn", output, bucket, day),
                    None
                );
            }

            let legacy = lng_core::decide_context(raw_typed, dir, ctx, 0.0);
            let personalized = lng_core::decide_context_personal(
                raw_typed,
                dir,
                ctx,
                0.0,
                |candidate| {
                    bias_from_store(&store, dir, raw_typed, candidate, bucket, day)
                },
            );
            if legacy.action == lng_core::Action::Replace
                && f64::from(legacy.features.margin) + keep_delta < 1.5
            {
                assert_eq!(personalized.action, lng_core::Action::Keep);
                assert_eq!(personalized.reason, "personal_keep_preference");
            } else {
                assert_same_decision(&personalized, &legacy);
            }

            let bytes = store.encode().unwrap();
            assert!(!bytes.windows(raw_typed.len()).any(|w| w == raw_typed.as_bytes()));
            assert!(!bytes
                .windows(correct_key.len())
                .any(|w| w == correct_key.as_bytes()));
            let debug_snapshot = format!("{:?}", snap);
            assert!(!debug_snapshot.contains(raw_typed));
            assert!(!debug_snapshot.contains(output));
            assert!(!debug_snapshot.contains(corrected));
            let debug_verdict = format!(
                "{:?}",
                FeedbackVerdict::Correction {
                    token: corrected.to_string()
                }
            );
            assert!(!debug_verdict.contains(corrected));
        }
    }

    #[test]
    fn canonical_key_32_char_limit_and_prefer_skip() {
        use lng_core::personal::RecordOutcome;
        let raw31 = "a".repeat(31);
        let key31 = typed_key(Direction::ToRu, &raw31).unwrap();
        assert_eq!(key31.chars().count(), 32);
        assert!(typed_key(Direction::ToRu, &"a".repeat(32)).is_none());
        let cand32 = "а".repeat(32);
        assert_eq!(
            candidate_key(Direction::ToRu, &cand32)
                .unwrap()
                .chars()
                .count(),
            32
        );
        assert!(candidate_key(Direction::ToRu, &"а".repeat(33)).is_none());
        assert!(typed_key_for_candidate(Direction::ToRu, &cand32).is_none());

        let surface = test_surface(7);
        assert!(capture_snapshot(&request(
            surface,
            "Я хочу сказать ",
            &"a".repeat(32),
            "ну"
        ))
        .is_none());
        let long_snap = capture_snapshot(&request(
            surface,
            "Я хочу сказать ",
            &raw31,
            &cand32,
        ))
        .unwrap();
        assert_eq!(long_snap.typed.chars().count(), 32);
        assert_eq!(long_snap.output, cand32);

        // 32-char corrected candidate has no distinct in-bounds Prefer key:
        // Keep is still learned with one stamp and Prefer is skipped.
        let snap = snapshot();
        let mut store = PersonalStore::new(PersonalKey::new([0x23; 16]));
        let mut next = Some(1u32);
        let verdict = FeedbackVerdict::Correction {
            token: cand32.clone(),
        };
        let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, 33);
        assert_eq!(
            outcome,
            FeedbackRecordOutcome::Recorded {
                keep: RecordOutcome::Recorded { weight: 1 },
                prefer: None,
            }
        );
        assert_eq!(next, Some(2));
        assert_eq!(store.len(), 1);
        let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, 33);
        assert_eq!(
            outcome,
            FeedbackRecordOutcome::Recorded {
                keep: RecordOutcome::Recorded { weight: 2 },
                prefer: None,
            }
        );
        assert_eq!(next, Some(3));
        assert_eq!(store.len(), 1);
        assert!(bias_from_store(
            &store,
            Direction::ToRu,
            "ghbdtn",
            "привет",
            ContextBucket::En,
            33
        )
        .is_some());

        let mut next = Some(9u32);
        let before = store.len();
        let outcome = record_feedback_verdict(
            &mut store,
            &snap,
            &FeedbackVerdict::Correction {
                token: "а".repeat(33),
            },
            &mut next,
            33,
        );
        assert_eq!(outcome, FeedbackRecordOutcome::NoEvidence);
        assert_eq!(next, Some(9));
        assert_eq!(store.len(), before);
    }


    #[test]
    fn sentence_suffix_tokens_capture_learn_and_drive_engine() {
        use lng_core::personal::RecordOutcome;
        use std::cell::Cell;
        let dir = Direction::ToRu;
        let day = 34;
        let ru = "Я хочу сказать ";
        let bucket = bucket_for_context(ru);
        let surface = test_surface(7);

        for suffix in ["!", "?", "…", "—"] {
            let raw = format!("ghbdtn{suffix}");
            let legacy = lng_core::decide_context(&raw, dir, ru, 0.0);
            assert_eq!(legacy.action, lng_core::Action::Replace, "{raw}");
            assert!(legacy.output.starts_with("привет"), "{raw}: {}", legacy.output);

            let snap = capture_snapshot(&request(surface, ru, &raw, &legacy.output)).unwrap();
            assert_eq!(snap.typed, tk(dir, "ghbdtn"));
            assert_eq!(snap.output, "привет");

            let mut s = snap.clone();
            let after_output = format!("{ru}{} ", legacy.output);
            let obs = observation(surface, &after_output, "world");
            assert_eq!(evaluate_feedback(&mut s, &obs), FeedbackVerdict::NoChange);

            // Reversion to the sentence-suffixed typed token learns Keep.
            let mut store = PersonalStore::new(PersonalKey::new([0x24; 16]));
            let mut next = Some(1u32);
            for round in 0..2usize {
                let mut obs_snap = snap.clone();
                let verdict = evaluate_feedback(&mut obs_snap, &observation(surface, ru, &raw));
                assert_eq!(verdict, FeedbackVerdict::Reversion, "{raw}");
                let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, day);
                assert_eq!(
                    outcome,
                    FeedbackRecordOutcome::Recorded {
                        keep: RecordOutcome::Recorded {
                            weight: round as u16 + 1
                        },
                        prefer: None,
                    }
                );
            }
            assert_eq!(next, Some(3));
            assert_eq!(store.len(), 1);
            let keep = bias_from_store(&store, dir, &raw, &legacy.output, bucket, day)
                .expect("active Keep for suffixed token");
            assert!((-1.2..=-0.8).contains(&keep));

            // Correction to a different output records Keep + Prefer.
            let mut store = PersonalStore::new(PersonalKey::new([0x25; 16]));
            let mut next = Some(1u32);
            for round in 0..2usize {
                let mut obs_snap = snap.clone();
                let verdict = evaluate_feedback(&mut obs_snap, &observation(surface, ru, "пока!"));
                assert_eq!(
                    verdict,
                    FeedbackVerdict::Correction {
                        token: "пока".to_string()
                    }
                );
                let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, day);
                assert_eq!(
                    outcome,
                    FeedbackRecordOutcome::Recorded {
                        keep: RecordOutcome::Recorded {
                            weight: round as u16 + 1
                        },
                        prefer: Some(RecordOutcome::Recorded {
                            weight: round as u16 + 1
                        }),
                    }
                );
            }
            assert_eq!(next, Some(5));
            assert_eq!(store.len(), 2);
            assert!(bias_from_store(&store, dir, &raw, &legacy.output, bucket, day).is_some());
            assert!(bias_from_store(&store, dir, "gjrf", "пока", bucket, day).is_some());

            let calls = Cell::new(0usize);
            let personalized =
                lng_core::decide_context_personal(&raw, dir, ru, 0.0, |candidate| {
                    calls.set(calls.get() + 1);
                    bias_from_store(&store, dir, &raw, candidate, bucket, day)
                });
            assert!(calls.get() > 0, "{raw}");
            // High-margin ghbdtn conversion stays legacy even with active Keep.
            assert_same_decision(&personalized, &legacy);
        }

        // Marginal engine token with non-layout suffix: active Keep suppresses
        // the replacement through the real callback path.
        for suffix in ["!", "?", "…", "—"] {
            let raw = format!("ye{suffix}");
            let legacy = lng_core::decide_context(&raw, dir, ru, 0.0);
            assert_eq!(legacy.action, lng_core::Action::Replace, "{raw}");
            let snap = capture_snapshot(&request(surface, ru, &raw, &legacy.output)).unwrap();
            assert_eq!(snap.typed, tk(dir, "ye"));
            assert_eq!(snap.output, "ну");
            let mut store = PersonalStore::new(PersonalKey::new([0x26; 16]));
            let mut next = Some(1u32);
            for _ in 0..2 {
                let mut obs_snap = snap.clone();
                let verdict = evaluate_feedback(&mut obs_snap, &observation(surface, ru, &raw));
                assert_eq!(verdict, FeedbackVerdict::Reversion);
                let outcome = record_feedback_verdict(&mut store, &snap, &verdict, &mut next, day);
                assert!(outcome.recorded());
            }
            let suppressed =
                lng_core::decide_context_personal(&raw, dir, ru, 0.0, |candidate| {
                    bias_from_store(&store, dir, &raw, candidate, bucket, day)
                });
            assert_eq!(suppressed.action, lng_core::Action::Keep, "{raw}");
            assert_eq!(suppressed.reason, "personal_keep_preference");
            assert_eq!(suppressed.output, raw);
        }

        // Layout punctuation keys remain distinct and learnable.
        assert_ne!(tk(Direction::ToRu, "to`"), tk(Direction::ToRu, "to"));
        assert_ne!(tk(Direction::ToRu, "ghbdtn;"), tk(Direction::ToRu, "ghbdtn"));
        assert_ne!(tk(Direction::ToRu, "ghbdtn."), tk(Direction::ToRu, "ghbdtn"));
        let semi = capture_snapshot(&request(surface, "I know ", "ghbdtn;", "приветж")).unwrap();
        assert_eq!(semi.typed, tk(Direction::ToRu, "ghbdtn;"));
        assert_eq!(semi.output, "приветж");
        let mut s = semi.clone();
        let obs = observation(surface, "I know ", "ghbdtn;");
        assert_eq!(evaluate_feedback(&mut s, &obs), FeedbackVerdict::Reversion);
    }

}
