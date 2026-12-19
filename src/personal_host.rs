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
    normalize_token, ContextBucket, EvidenceFlags, PersonalEvidence, PersonalStore,
    MAX_TOKEN_CHARS,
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

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Transient surface/field identity. Raw class/process strings are hashed
/// and never retained in the feedback snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceId {
    pub root: usize,
    pub input: usize,
    pub class_hash: u64,
    pub process_hash: u64,
}

/// Build a bounded component identity from HWNDs and bounded class/process
/// strings already normalized by `edit_guard::SurfaceKey`.
pub(crate) fn surface_id(
    root: usize,
    input: usize,
    root_class: &str,
    input_class: &str,
    process: &str,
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
    if !valid_snapshot_token(request.typed) || !valid_snapshot_token(request.output) {
        return None;
    }
    let (context_tail, context_truncated) =
        tail_chars(request.context_before, FEEDBACK_MAX_CONTEXT_CHARS);
    let context_bucket = bucket_for_context(&context_tail);
    Some(FeedbackSnapshot {
        surface: request.surface,
        context_tail,
        context_truncated,
        typed: request.typed.to_string(),
        output: request.output.to_string(),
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

fn tokens_equal(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    match (normalize_token(left), normalize_token(right)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn is_correction_token(token: &str) -> bool {
    let count = token.chars().count();
    count > 0
        && count <= FEEDBACK_MAX_CORRECTION_CHARS
        && token.chars().all(char::is_alphabetic)
        && normalize_token(token).is_some()
}

fn classify_token(snapshot: &FeedbackSnapshot, token: &str) -> FeedbackVerdict {
    if !valid_snapshot_token(token) {
        return FeedbackVerdict::Ignore;
    }
    if tokens_equal(token, &snapshot.output) {
        return FeedbackVerdict::NoChange;
    }
    if tokens_equal(token, &snapshot.typed) {
        return FeedbackVerdict::Reversion;
    }
    if is_correction_token(token) {
        FeedbackVerdict::Correction {
            token: token.to_string(),
        }
    } else {
        FeedbackVerdict::Ignore
    }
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
    if obs.context.chars().count() > FEEDBACK_MAX_OBSERVATION_CONTEXT_CHARS {
        return FeedbackVerdict::Ignore;
    }
    if obs.word.chars().count() > FEEDBACK_MAX_SNAPSHOT_TOKEN_CHARS {
        return FeedbackVerdict::Ignore;
    }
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
    // A check on another surface/field is not evidence either way; the host
    // keeps the snapshot (unless stale) so returning to the field can still
    // be evaluated.
    if obs.surface != snapshot.surface {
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

/// Map a core lookup to the host's optional log10 bias. Only an active,
/// finite bias is returned; the host never synthesizes a bias.
#[allow(dead_code)] // Pure mapping used by deferred bias_for and unit tests.
pub(crate) fn bias_from_store(
    store: &PersonalStore,
    direction: Direction,
    typed: &str,
    candidate: &str,
    context: ContextBucket,
    now_day: u32,
) -> Option<f64> {
    let bias = store.lookup(direction, typed, candidate, context, now_day);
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
    use lng_core::personal::{
        atomic_write, EvidenceFlags, LoadStatus, PersonalEvent, PersonalKey, PersonalStore,
        RecordOutcome,
    };
    use std::fs::{self, File};
    use std::io::Read;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        BCryptGenRandom, CryptProtectData, CryptUnprotectData, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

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
        glass::preference(glass::AUTO) == 1
            && glass::preference(DISABLE_PERSONALIZATION) != 1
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
            // Core already quarantined the bad file and returned an empty store.
            LoadStatus::Recovered(_) => set_loaded_store(host, store),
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
        if !preference_enabled() {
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
        let Ok(mut guard) = HOST.lock() else {
            return;
        };
        let host = guard.get_or_insert_with(Host::new);
        if preference_enabled() {
            activate(host);
        } else {
            clear_memory(host);
        }
        drop(guard);
        if !preference_enabled() {
            revoke_feedback();
        }
    }

    /// Re-evaluate preferences (AutoCorrect / DisablePersonalization).
    /// Disabling drops the in-memory store immediately and revokes feedback;
    /// re-enabling reloads the store from disk (or activates key custody the
    /// first time if disabled at startup).
    pub(crate) fn refresh() {
        let enabled = preference_enabled();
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
                if preference_enabled() {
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
    ) {
        let active = automatic && host_is_active();
        let epoch = current_paste_epoch();
        if !active {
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
            paste_epoch: epoch,
            surface_admitted: true,
            sensitive_surface: false,
            command_or_code: false,
            lng_injected: false,
        });
        match FEEDBACK.lock() {
            Ok(mut slot) => *slot = snapshot,
            Err(_) => {}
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
            if current.surface != *surface {
                if snapshot_stale(current, at_ms) {
                    *slot = None;
                }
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
        let Some(evidence) = evidence_for_verdict(&snapshot, &verdict) else {
            return;
        };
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
        let Some(stamp) = take_stamp(&mut host.next_stamp) else {
            return;
        };
        let event = PersonalEvent {
            direction: snapshot.direction,
            context: snapshot.context_bucket,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: stamp,
            evidence,
        };
        let day = current_unix_days();
        let outcome = match host.store.as_mut() {
            Some(store) => store.record(&event, day),
            None => return,
        };
        if matches!(outcome, RecordOutcome::Recorded { .. }) {
            // Atomic save only after an accepted event; failures are ignored
            // without logging any token/context.
            if let (Some(store), Some(paths)) = (host.store.as_ref(), host.paths.as_ref()) {
                let _ = store.save_atomic(&paths.data);
            }
        }
        if host.next_stamp.is_none() {
            // u32::MAX was just consumed: disable cleanly rather than wrap.
            clear_memory(host);
            host.blocked = Some(BlockKind::StampExhausted);
        }
    }

    /// Host-side lookup hook for the engine personalization API. Returns the
    /// core's active log10 delta only (never a synthesized/fake bias).
    ///
    /// Deferred wiring: `crates/lng-core` engine integration is a separate
    /// follow-up; until then `auto_edit` does not call this function.
    #[allow(dead_code)] // Host lookup is exposed; engine wiring is the follow-up.
    pub(crate) fn bias_for(
        direction: Direction,
        typed: &str,
        candidate: &str,
        context: ContextBucket,
    ) -> Option<f64> {
        if !preference_enabled() {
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
    capture_verified_edit, learning_enabled_preference, observe_check, refresh, reset_learning,
    set_learning_enabled, startup, CheckFlags,
};
// Host lookup is implemented and unit-tested; engine wiring to call `bias_for`
// is the only deferred piece, so silence only its unused re-export here.
#[cfg(windows)]
#[allow(unused_imports)]
pub(crate) use host::bias_for;

#[cfg(test)]
mod tests {
    use super::*;
    use lng_core::personal::{
        BiasKind, IgnoreReason, LoadStatus, PersonalError, PersonalEvent, PersonalKey,
        RecordOutcome,
    };

    fn test_surface(input: usize) -> SurfaceId {
        surface_id(0x100, input, "chromewidgetwin", "chrome_renderwidgethost", "chrome.exe")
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
    fn surface_identity_uses_hwnds_and_class_process_hashes() {
        let base = test_surface(7);
        assert_eq!(base, test_surface(7));
        assert_ne!(base, test_surface(8));
        let other_class = surface_id(0x100, 7, "other", "chrome_renderwidgethost", "chrome.exe");
        assert_ne!(base.class_hash, other_class.class_hash);
        let other_process = surface_id(0x100, 7, "chromewidgetwin", "chrome_renderwidgethost", "msedge.exe");
        assert_ne!(base.process_hash, other_process.process_hash);
        assert_ne!(base, other_process);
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
    fn surface_change_keeps_snapshot_pending_for_return() {
        let mut snap = snapshot();
        let obs = observation(test_surface(8), "I know ", "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Ignore);
        assert_eq!(snap.state, FeedbackState::Pending);
        let obs = observation(test_surface(7), "I know ", "ghbdtn");
        assert_eq!(evaluate_feedback(&mut snap, &obs), FeedbackVerdict::Reversion);
    }

    #[test]
    fn non_alphabetic_or_too_long_replacements_are_ignored() {
        let surface = test_surface(7);
        for token in ["123", "пока!", "ghbdtn!", &"a".repeat(33), "αβγ"] {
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
        let bias = store.lookup(Direction::ToRu, "ghbdtn", "привет", ContextBucket::En, 10);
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

        let correction = PersonalEvidence::CorrectedTo {
            typed_token: "ghbdtn",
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
            typed_token: "ghbdtn",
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
}
