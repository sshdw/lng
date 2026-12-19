//! Bounded, local-only personalization from explicit user edits.
//!
//! This module learns only from explicit, independent user edits of LNG
//! output. It never stores raw tokens, sentences, context text, or the secret
//! key. Everything persisted is keyed-derived identifiers, small counters and
//! stamps, and a keyed integrity tag.
//!
//! # Learning model
//!
//! * [`PersonalEvidence::RevertedToTyped`]: the user explicitly reverted an
//!   LNG correction back to the originally typed token. This produces a
//!   `Keep` preference for `(direction, typed token, context bucket)` and
//!   yields a negative `log10_delta` bias against any candidate.
//! * [`PersonalEvidence::CorrectedTo`]: the user explicitly changed LNG's
//!   output to a different token. This produces a `Prefer` preference for
//!   `(direction, typed token, candidate, context bucket)` and yields a
//!   positive `log10_delta` bias for that candidate.
//!
//! Events are accepted only when [`EvidenceFlags::explicit_user_edit`] is
//! true and every exclusion flag (`sensitive_surface`, `pasted`,
//! `lng_injected_output`, `command_or_code`) is false. Absence of undo,
//! timeouts, ordinary typing, and LNG's own injected output are never
//! evidence and have no API here.
//!
//! Each entry needs at least [`ACTIVE_EVIDENCE_THRESHOLD`] independent events
//! (distinct `independent_stamp` values, at most the recent
//! [`STAMP_RING_LEN`] stamps are remembered per entry) for bias to be active.
//! Each accepted event for one target decrements conflicting sibling targets
//! in the same `(direction, typed token, context bucket)` group by one, so
//! alternating or conflicting edits neutralize each other and repeated
//! reversals can turn a preference around. Stored weights saturate at
//! [`MAX_WEIGHT`].
//!
//! Lookup combines effective (decayed) sibling weights:
//!
//! ```text
//! prefer_net(candidate) = prefer(candidate) - keep - sum(prefer(other))
//! keep_net              = keep - sum(prefer(all))
//! ```
//!
//! Bias is active only when the winning entry has at least
//! [`ACTIVE_EVIDENCE_THRESHOLD`] stored events and its net effective weight is
//! at least `1.0`. Therefore ties, sub-threshold, expired, decayed, or
//! conflicting states return an inactive bias. Magnitudes:
//!
//! * `Prefer`: `log10_delta = 0.5 + 0.3 * confidence` in `[0.5, +0.8]`.
//! * `Keep`: `log10_delta = -(0.8 + 0.4 * confidence)` in `[-1.2, -0.8]`.
//! * `confidence = clamp(net / 6.0, 0.0, 1.0)`.
//!
//! This module never creates candidate outputs. The engine/caller must apply
//! all safety and hard-exclusion guards first, then add the returned
//! `log10_delta` only when `active` is true.
//!
//! # Decay and bounds
//!
//! Time is an explicit `now_day: u32` supplied by the host; this module never
//! reads a system clock. Weight decays with a 30-day half-life. Entries idle
//! for 180 days expire; `record` and `prune` remove them and `lookup` ignores
//! them. At most [`MAX_ENTRIES`] entries are kept; inserting into a full
//! store deterministically evicts the entry with the lowest stored weight,
//! then oldest `last_day`, then lexicographically smallest identifier.
//! Lookup and record are O(n) with n <= 512.
//!
//! # Keyed identifiers
//!
//! [`PersonalKey`] is a 128-bit key supplied by host key custody. A zero key
//! disables the store completely; there is no unkeyed fallback. Identifiers
//! are 128-bit outputs of a domain-separated construction built from
//! SipHash-2-4 (128-bit key, two domain-separated 64-bit outputs). SipHash is
//! implemented directly from its public specification with no new crates.
//!
//! Normalization: tokens must be non-empty, at most [`MAX_TOKEN_BYTES`] UTF-8
//! bytes and [`MAX_TOKEN_CHARS`] characters, contain only Latin ASCII or
//! Cyrillic (U+0400..=U+04FF) alphabetic characters of one script, and are
//! case-folded to lowercase (ASCII and Cyrillic simple lowercase). Anything
//! else is rejected before an identifier is derived.
//!
//! Separate identifiers are derived for:
//! * `(direction, typed normalized token, context bucket)` (`group_id`), and
//! * `(direction, typed normalized token, target, target normalized token or
//!   empty keep sentinel, context bucket)` (`entry_id`).
//!
//! Context buckets are coarse only: English, Russian, Other, Unknown.
//!
//! # Persistence format (schema version 1)
//!
//! All integers are little-endian. The layout is fixed-size:
//!
//! ```text
//! offset  size  field
//! 0       8     magic "LNGPERS\0"
//! 8       2     schema_version = 1
//! 10      2     entry_count (<= 512)
//! 12      4     reserved = 0
//! 16      8     key fingerprint tag (non-secret keyed check value)
//! 24      56*n  entries, sorted by entry_id when encoded
//! 24+56n  16    keyed MAC (128-bit, SipHash-based PRF over all prior bytes)
//! ```
//!
//! Each 56-byte entry holds `group_id` (16), `entry_id` (16), target byte
//! (0 = keep, 1 = prefer), weight (`u16`), `last_day` (`u32`), four
//! `independent_stamp` values (`u32` each), and stamp count (`u8`).
//!
//! Decoding enforces the 64 KiB serialized bound, exact lengths (no trailing
//! bytes), magic, version, count, reserved field, key fingerprint, keyed MAC
//! in constant time, and per-entry field invariant checks. Schema v0 and
//! unknown/future versions return [`PersonalError::UnsupportedVersion`].
//! There is currently no older supported schema; a future migration should
//! dispatch on the version before parsing the current layout and report
//! `DecodeStatus::migrated_from`.
//!
//! [`PersonalStore::load_or_recover`] reads at most the size bound, returns a
//! fresh empty store when the file is absent, leaves the file untouched on a
//! wrong key, and quarantines corrupt/truncated/unsupported files under a
//! fixed sibling name (no tokens in file names) before returning an empty
//! store. Leftover temp files from interrupted writes are ignored on load.
//!
//! [`PersonalStore::reset`] clears all entries while keeping the key and
//! fingerprint. Disabling personalization is host-controlled (simply do not
//! call `record`/`lookup`, or use a zero key); this module has no hidden
//! enable switch.
//!
//! # Threat model and limitations
//!
//! * Keyed identifiers prevent casual plaintext recovery from the file, but
//!   low-entropy words are vulnerable to offline dictionary attacks by anyone
//!   who obtains both the file and the key (or can test candidate keys via the
//!   fingerprint/MAC). This is not a legal or absolute anonymity guarantee.
//! * Host key custody (for example Windows DPAPI) is planned outside this
//!   portable core. Losing the key makes old data unreadable; a different key
//!   is rejected via the fingerprint rather than silently reused.
//! * The file leaks bounded frequency and timing patterns: entry count,
//!   weights, last-use days, recent stamps, and coarse context buckets. It
//!   contains no raw text, sentences, context, logs, or telemetry.
//! * On a shared machine/profile, anyone who can invoke LNG under the same OS
//!   account and key shares the learned preferences. Separate profiles need
//!   separate keys or files.
//! * Integrity is keyed, so accidental corruption and unauthenticated edits
//!   are detected. Written files do not contain the secret key itself, but
//!   the 8-byte fingerprint allows checking a candidate key offline.
//! * [`atomic_write`] uses a sibling temp file with `sync_all` and `rename`
//!   for Unix-style atomic replacement. On Windows, `std::fs::rename` does
//!   not atomically replace an existing destination; the Windows host layer
//!   is expected to provide platform-specific replacement semantics.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

use crate::Direction;

/// Maximum number of entries kept in a store.
pub const MAX_ENTRIES: usize = 512;
/// Maximum serialized store size in bytes (64 KiB).
pub const MAX_SERIALIZED_BYTES: usize = 64 * 1024;
/// Current persistence schema version.
pub const SCHEMA_VERSION: u16 = 1;
/// Idle half-life for weight decay, in days.
pub const HALF_LIFE_DAYS: u32 = 30;
/// Idle age after which an entry expires, in days.
pub const EXPIRE_DAYS: u32 = 180;
/// Independent events required before a target can become active.
pub const ACTIVE_EVIDENCE_THRESHOLD: u16 = 2;
/// Saturation cap for a single entry's stored weight.
pub const MAX_WEIGHT: u16 = 32;
/// Maximum token length in UTF-8 bytes accepted by normalization.
pub const MAX_TOKEN_BYTES: usize = 64;
/// Maximum token length in characters accepted by normalization.
pub const MAX_TOKEN_CHARS: usize = 32;
/// Maximum positive `log10_delta` returned by lookup.
pub const PREFER_LOG10_CAP: f64 = 0.8;
/// Maximum negative `log10_delta` returned by lookup.
pub const KEEP_LOG10_CAP: f64 = -1.2;

const STAMP_RING_LEN: usize = 4;
const CONFLICT_DECREMENT: u16 = 1;
const ACTIVE_MIN_NET: f64 = 1.0;
const SATURATION_EVENTS: f64 = 6.0;
const PREFER_LOG10_MIN: f64 = 0.5;
const PREFER_LOG10_SPAN: f64 = 0.3;
const KEEP_LOG10_MIN_MAG: f64 = 0.8;
const KEEP_LOG10_SPAN_MAG: f64 = 0.4;

const MAGIC: [u8; 8] = *b"LNGPERS\0";
const HEADER_LEN: usize = 24;
const MAC_LEN: usize = 16;
const ENTRY_LEN: usize = 56;
const TARGET_KEEP: u8 = 0;
const TARGET_PREFER: u8 = 1;

// Compile-time guarantee that a maximal store fits the serialized bound.
const _: () = assert!(HEADER_LEN + MAX_ENTRIES * ENTRY_LEN + MAC_LEN <= MAX_SERIALIZED_BYTES);

const DOMAIN_ENTRY_ID: &[u8] = b"LNGv10.personal.entry-id.v1";
const DOMAIN_GROUP_ID: &[u8] = b"LNGv10.personal.group-id.v1";
const DOMAIN_KEY_TAG: &[u8] = b"LNGv10.personal.key-tag.v1";
const DOMAIN_MAC: &[u8] = b"LNGv10.personal.mac.v1";
const PRF_PREFIX: &[u8] = b"LNGP10KDFv1";

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// 128-bit key supplied by host OS key custody.
///
/// A zero key disables all personalization. The key is never serialized and
/// its `Debug` representation is redacted. Cloning copies the key material;
/// dropping wipes this copy with volatile writes on a best-effort basis.
#[derive(Clone)]
pub struct PersonalKey([u8; 16]);

impl PersonalKey {
    /// Wrap 16 bytes from host key custody.
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// An unavailable/zero key. Stores created with it are disabled.
    pub const fn zero() -> Self {
        Self([0u8; 16])
    }

    /// Wrap 16 bytes from host key custody.
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Borrow the raw key bytes for host custody use.
    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// False when the key is all zero (disabled).
    pub fn is_available(&self) -> bool {
        self.0.iter().any(|&b| b != 0)
    }
}

impl From<[u8; 16]> for PersonalKey {
    fn from(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }
}

impl fmt::Debug for PersonalKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PersonalKey(<redacted>)")
    }
}

impl PartialEq for PersonalKey {
    fn eq(&self, other: &Self) -> bool {
        ct_eq(&self.0, &other.0)
    }
}

impl Eq for PersonalKey {}

impl Drop for PersonalKey {
    fn drop(&mut self) {
        for byte in self.0.iter_mut() {
            // Best-effort wipe; volatile keeps the write from being elided.
            unsafe {
                std::ptr::write_volatile(byte, 0);
            }
        }
    }
}

/// Coarse surrounding-language bucket. Raw context text is never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContextBucket {
    En,
    Ru,
    Other,
    Unknown,
}

impl ContextBucket {
    fn code(self) -> u8 {
        match self {
            ContextBucket::En => 0,
            ContextBucket::Ru => 1,
            ContextBucket::Other => 2,
            ContextBucket::Unknown => 3,
        }
    }
}

/// Evidence provenance flags supplied by the host for one explicit edit.
///
/// All exclusion flags must be false and `explicit_user_edit` must be true
/// for an event to be considered. Hard exclusions always win.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvidenceFlags {
    /// Edit occurred on a sensitive surface (password, payment, etc.).
    pub sensitive_surface: bool,
    /// Edit involved pasted content.
    pub pasted: bool,
    /// Edit involved LNG's own injected output rather than a user edit.
    pub lng_injected_output: bool,
    /// Edit occurred in a command, terminal, or code surface.
    pub command_or_code: bool,
    /// Host attests this was an explicit user edit.
    pub explicit_user_edit: bool,
}

impl EvidenceFlags {
    /// Convenience constructor for a clean explicit-user-edit event.
    pub const fn explicit_user_edit() -> Self {
        Self {
            sensitive_surface: false,
            pasted: false,
            lng_injected_output: false,
            command_or_code: false,
            explicit_user_edit: true,
        }
    }

    /// True if any hard exclusion flag is set.
    pub const fn has_forbidden_flag(&self) -> bool {
        self.sensitive_surface || self.pasted || self.lng_injected_output || self.command_or_code
    }
}

/// Explicit user edit evidence accepted by [`PersonalStore::record`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PersonalEvidence<'a> {
    /// User reverted an LNG correction back to the originally typed token.
    RevertedToTyped { typed_token: &'a str },
    /// User corrected LNG's output to a different token.
    CorrectedTo {
        typed_token: &'a str,
        candidate_output: &'a str,
    },
}

impl<'a> PersonalEvidence<'a> {
    fn parts(&self) -> (u8, &'a str, &'a str) {
        match self {
            PersonalEvidence::RevertedToTyped { typed_token } => (TARGET_KEEP, *typed_token, ""),
            PersonalEvidence::CorrectedTo {
                typed_token,
                candidate_output,
            } => (TARGET_PREFER, *typed_token, *candidate_output),
        }
    }
}

/// One explicit-user-edit evidence event.
#[derive(Clone, Copy, Debug)]
pub struct PersonalEvent<'a> {
    pub direction: Direction,
    pub context: ContextBucket,
    pub flags: EvidenceFlags,
    /// Host edit instance id / monotonic counter. Repeats for the same entry
    /// are ignored (bounded recent-stamp ring).
    pub independent_stamp: u32,
    pub evidence: PersonalEvidence<'a>,
}

/// Why an event was not learned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IgnoreReason {
    KeyUnavailable,
    ForbiddenEvidenceFlag,
    ExplicitEditMissing,
    InvalidToken,
    DuplicateStamp,
}

/// Result of recording one event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordOutcome {
    Recorded { weight: u16 },
    Ignored(IgnoreReason),
}

/// Kind of active bias returned by lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiasKind {
    None,
    Prefer,
    Keep,
}

/// Bounded optional bias for caller-provided direction, typed token,
/// candidate, and coarse context bucket.
///
/// When `active` is false, `kind` is `None` and `log10_delta` is `0.0`.
/// When active, `log10_delta` is always finite and within
/// `[+0.5, +0.8]` for `Prefer` or `[-1.2, -0.8]` for `Keep`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PersonalBias {
    pub log10_delta: f64,
    pub kind: BiasKind,
    /// Net effective weight in independent-event units.
    pub weight: f64,
    /// Normalized confidence in `[0.0, 1.0]`.
    pub confidence: f64,
    pub active: bool,
}

impl PersonalBias {
    /// Inactive zero bias.
    pub const fn none() -> Self {
        Self {
            log10_delta: 0.0,
            kind: BiasKind::None,
            weight: 0.0,
            confidence: 0.0,
            active: false,
        }
    }

    /// Effective score delta, always `0.0` when inactive.
    pub fn delta(&self) -> f64 {
        if self.active {
            self.log10_delta
        } else {
            0.0
        }
    }
}

/// Typed errors from persistence, decoding, and file helpers.
#[derive(Debug)]
pub enum PersonalError {
    /// Zero/unavailable key; personalization is disabled.
    Disabled,
    /// Input or output exceeds [`MAX_SERIALIZED_BYTES`].
    TooLarge {
        len: usize,
    },
    /// Input ended before the minimum or expected size.
    Truncated {
        actual: usize,
        minimum: usize,
    },
    /// Input had bytes beyond the exact expected layout.
    TrailingBytes {
        expected: usize,
        actual: usize,
    },
    BadMagic,
    /// Schema v0 or an unknown/future version. Host should recover empty.
    UnsupportedVersion(u16),
    /// Entry count exceeds [`MAX_ENTRIES`].
    InvalidCount {
        count: u16,
    },
    /// Non-entry header field invariant failed.
    InvalidHeader(&'static str),
    /// Entry field invariant failed.
    InvalidEntry {
        index: usize,
        reason: &'static str,
    },
    /// Two entries had the same identifier.
    DuplicateEntry {
        index: usize,
    },
    /// Key fingerprint did not match the supplied key.
    WrongKey,
    /// Keyed MAC verification failed.
    ChecksumMismatch,
    /// File I/O failure.
    Io(io::Error),
}

impl fmt::Display for PersonalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PersonalError::Disabled => f.write_str("personalization disabled (key unavailable)"),
            PersonalError::TooLarge { len } => {
                write!(f, "personal store too large: {len} bytes")
            }
            PersonalError::Truncated { actual, minimum } => {
                write!(f, "personal store truncated: {actual} < {minimum} bytes")
            }
            PersonalError::TrailingBytes { expected, actual } => {
                write!(
                    f,
                    "personal store length mismatch: expected {expected}, got {actual}"
                )
            }
            PersonalError::BadMagic => f.write_str("personal store bad magic"),
            PersonalError::UnsupportedVersion(v) => {
                write!(f, "personal store unsupported schema version {v}")
            }
            PersonalError::InvalidCount { count } => {
                write!(f, "personal store invalid entry count {count}")
            }
            PersonalError::InvalidHeader(reason) => {
                write!(f, "personal store invalid header: {reason}")
            }
            PersonalError::InvalidEntry { index, reason } => {
                write!(f, "personal store invalid entry {index}: {reason}")
            }
            PersonalError::DuplicateEntry { index } => {
                write!(f, "personal store duplicate entry at {index}")
            }
            PersonalError::WrongKey => f.write_str("personal store key mismatch"),
            PersonalError::ChecksumMismatch => f.write_str("personal store integrity check failed"),
            PersonalError::Io(err) => write!(f, "personal store I/O error: {err}"),
        }
    }
}

impl std::error::Error for PersonalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PersonalError::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl PartialEq for PersonalError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (PersonalError::Disabled, PersonalError::Disabled) => true,
            (PersonalError::TooLarge { len: a }, PersonalError::TooLarge { len: b }) => a == b,
            (
                PersonalError::Truncated {
                    actual: a1,
                    minimum: a2,
                },
                PersonalError::Truncated {
                    actual: b1,
                    minimum: b2,
                },
            ) => a1 == b1 && a2 == b2,
            (
                PersonalError::TrailingBytes {
                    expected: a1,
                    actual: a2,
                },
                PersonalError::TrailingBytes {
                    expected: b1,
                    actual: b2,
                },
            ) => a1 == b1 && a2 == b2,
            (PersonalError::BadMagic, PersonalError::BadMagic) => true,
            (PersonalError::UnsupportedVersion(a), PersonalError::UnsupportedVersion(b)) => a == b,
            (
                PersonalError::InvalidCount { count: a },
                PersonalError::InvalidCount { count: b },
            ) => a == b,
            (PersonalError::InvalidHeader(a), PersonalError::InvalidHeader(b)) => a == b,
            (
                PersonalError::InvalidEntry {
                    index: a1,
                    reason: a2,
                },
                PersonalError::InvalidEntry {
                    index: b1,
                    reason: b2,
                },
            ) => a1 == b1 && a2 == b2,
            (
                PersonalError::DuplicateEntry { index: a },
                PersonalError::DuplicateEntry { index: b },
            ) => a == b,
            (PersonalError::WrongKey, PersonalError::WrongKey) => true,
            (PersonalError::ChecksumMismatch, PersonalError::ChecksumMismatch) => true,
            (PersonalError::Io(a), PersonalError::Io(b)) => {
                a.kind() == b.kind() && a.raw_os_error() == b.raw_os_error()
            }
            _ => false,
        }
    }
}

impl Eq for PersonalError {}

/// Status of a successful decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeStatus {
    /// Schema version that was decoded.
    pub schema_version: u16,
    /// Number of entries loaded.
    pub entries: usize,
    /// Set when a legacy schema was migrated on load. No legacy schema is
    /// currently supported, so this is `None` for schema v1.
    pub migrated_from: Option<u16>,
}

/// Outcome of [`PersonalStore::load_or_recover`].
#[derive(Debug)]
pub enum LoadStatus {
    /// No store file existed; fresh empty store returned.
    Fresh,
    /// Existing file decoded successfully.
    Loaded(DecodeStatus),
    /// File was corrupt, truncated, oversized, or unsupported. It was
    /// quarantined under a fixed sibling name (best effort) and an empty
    /// store is returned.
    Recovered(PersonalError),
    /// Supplied key did not match the file's fingerprint. The file is left
    /// untouched and an empty store is returned.
    WrongKey,
    /// I/O error reading the file. The file is left untouched and an empty
    /// store is returned.
    IoError,
    /// Zero/unavailable key; empty disabled store returned.
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    group_id: [u8; 16],
    id: [u8; 16],
    target: u8,
    weight: u16,
    last_day: u32,
    stamps: [u32; STAMP_RING_LEN],
    stamp_count: u8,
}

/// Bounded local personalization store.
///
/// Owns the in-memory key so `encode` can authenticate and `lookup`/`record`
/// can derive identifiers without re-supplying it. The key itself is never
/// serialized.
pub struct PersonalStore {
    key: PersonalKey,
    key_tag: [u8; 8],
    entries: Vec<Entry>,
}

impl fmt::Debug for PersonalStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersonalStore")
            .field("disabled", &self.is_disabled())
            .field("entries", &self.entries.len())
            .finish()
    }
}

impl PersonalStore {
    /// Create an empty store bound to `key`. A zero key yields a disabled
    /// store: lookups return inactive bias, records are ignored, and encode
    /// returns [`PersonalError::Disabled`].
    pub fn new(key: PersonalKey) -> Self {
        let key_tag = key_tag(&key);
        Self {
            key,
            key_tag,
            entries: Vec::new(),
        }
    }

    /// True when the key is zero/unavailable.
    pub fn is_disabled(&self) -> bool {
        !self.key.is_available()
    }

    /// Number of stored entries (including any decayed/expired entries not
    /// yet pruned).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no entries are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Clear all learned entries. The key and fingerprint are retained.
    pub fn reset(&mut self) {
        self.entries.clear();
    }

    /// Remove expired entries, returning how many were removed.
    pub fn prune(&mut self, now_day: u32) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|e| now_day.saturating_sub(e.last_day) < EXPIRE_DAYS);
        before - self.entries.len()
    }

    /// Record one explicit-user-edit evidence event at `now_day`.
    ///
    /// Invalid/forbidden events are ignored and do not modify the store.
    pub fn record(&mut self, event: &PersonalEvent<'_>, now_day: u32) -> RecordOutcome {
        if self.is_disabled() {
            return RecordOutcome::Ignored(IgnoreReason::KeyUnavailable);
        }
        if event.flags.has_forbidden_flag() {
            return RecordOutcome::Ignored(IgnoreReason::ForbiddenEvidenceFlag);
        }
        if !event.flags.explicit_user_edit {
            return RecordOutcome::Ignored(IgnoreReason::ExplicitEditMissing);
        }

        let (target, typed_raw, target_raw) = event.evidence.parts();
        let typed_norm = match normalize_token(typed_raw) {
            Some(t) => t,
            None => return RecordOutcome::Ignored(IgnoreReason::InvalidToken),
        };
        let target_norm = if target == TARGET_PREFER {
            match normalize_token(target_raw) {
                Some(t) => t,
                None => return RecordOutcome::Ignored(IgnoreReason::InvalidToken),
            }
        } else {
            String::new()
        };

        self.prune(now_day);

        let group_id = derive_group_id(&self.key, event.direction, &typed_norm, event.context);
        let entry_id = derive_entry_id(
            &self.key,
            event.direction,
            &typed_norm,
            target,
            &target_norm,
            event.context,
        );
        let stamp = event.independent_stamp;

        if let Some(existing) = self.entries.iter().find(|e| e.id == entry_id) {
            if stamp_seen(existing, stamp) {
                return RecordOutcome::Ignored(IgnoreReason::DuplicateStamp);
            }
        }

        // Conflicting targets in the same group lose one unit of support.
        self.entries.retain_mut(|e| {
            if e.group_id == group_id && e.id != entry_id {
                e.weight = e.weight.saturating_sub(CONFLICT_DECREMENT);
                e.weight > 0
            } else {
                true
            }
        });

        if let Some(idx) = self.entries.iter().position(|e| e.id == entry_id) {
            let e = &mut self.entries[idx];
            e.weight = e.weight.saturating_add(1).min(MAX_WEIGHT);
            e.last_day = e.last_day.max(now_day);
            push_stamp(e, stamp);
            return RecordOutcome::Recorded { weight: e.weight };
        }

        while self.entries.len() >= MAX_ENTRIES {
            evict_weakest_oldest(&mut self.entries);
        }
        let mut stamps = [0u32; STAMP_RING_LEN];
        stamps[0] = stamp;
        self.entries.push(Entry {
            group_id,
            id: entry_id,
            target,
            weight: 1,
            last_day: now_day,
            stamps,
            stamp_count: 1,
        });
        RecordOutcome::Recorded { weight: 1 }
    }

    /// Return bounded optional bias for the caller-provided correction.
    ///
    /// The caller must have already applied hard safety guards. This method
    /// validates the key and tokens but never creates or changes candidate
    /// output. Returns [`PersonalBias::none`] for unknown, invalid, expired,
    /// decayed, conflicting, or sub-threshold states.
    pub fn lookup(
        &self,
        direction: Direction,
        typed_token: &str,
        candidate_output: &str,
        context: ContextBucket,
        now_day: u32,
    ) -> PersonalBias {
        if self.is_disabled() {
            return PersonalBias::none();
        }
        let typed_norm = match normalize_token(typed_token) {
            Some(t) => t,
            None => return PersonalBias::none(),
        };
        let candidate_norm = match normalize_token(candidate_output) {
            Some(t) => t,
            None => return PersonalBias::none(),
        };

        let group_id = derive_group_id(&self.key, direction, &typed_norm, context);
        let keep_id = derive_entry_id(&self.key, direction, &typed_norm, TARGET_KEEP, "", context);
        let prefer_id = derive_entry_id(
            &self.key,
            direction,
            &typed_norm,
            TARGET_PREFER,
            &candidate_norm,
            context,
        );

        let mut keep_eff = 0.0f64;
        let mut keep_raw = 0u16;
        let mut prefer_eff = 0.0f64;
        let mut prefer_raw = 0u16;
        let mut other_eff = 0.0f64;

        for e in &self.entries {
            if e.group_id != group_id {
                continue;
            }
            let idle = now_day.saturating_sub(e.last_day);
            if idle >= EXPIRE_DAYS || e.weight == 0 {
                continue;
            }
            let eff = effective_weight(e.weight, idle);
            if e.target == TARGET_KEEP && e.id == keep_id {
                keep_eff += eff;
                keep_raw = keep_raw.saturating_add(e.weight);
            } else if e.target == TARGET_PREFER && e.id == prefer_id {
                prefer_eff += eff;
                prefer_raw = prefer_raw.saturating_add(e.weight);
            } else if e.target == TARGET_PREFER {
                other_eff += eff;
            }
        }

        let prefer_net = prefer_eff - keep_eff - other_eff;
        let keep_net = keep_eff - prefer_eff - other_eff;

        if prefer_raw >= ACTIVE_EVIDENCE_THRESHOLD && prefer_net >= ACTIVE_MIN_NET {
            let confidence = (prefer_net / SATURATION_EVENTS).clamp(0.0, 1.0);
            let delta =
                (PREFER_LOG10_MIN + PREFER_LOG10_SPAN * confidence).clamp(0.0, PREFER_LOG10_CAP);
            return PersonalBias {
                log10_delta: delta,
                kind: BiasKind::Prefer,
                weight: prefer_net,
                confidence,
                active: true,
            };
        }

        if keep_raw >= ACTIVE_EVIDENCE_THRESHOLD && keep_net >= ACTIVE_MIN_NET {
            let confidence = (keep_net / SATURATION_EVENTS).clamp(0.0, 1.0);
            let delta = -(KEEP_LOG10_MIN_MAG + KEEP_LOG10_SPAN_MAG * confidence);
            let delta = delta.clamp(KEEP_LOG10_CAP, 0.0);
            return PersonalBias {
                log10_delta: delta,
                kind: BiasKind::Keep,
                weight: keep_net,
                confidence,
                active: true,
            };
        }

        PersonalBias::none()
    }

    /// Encode the store into the versioned binary format with keyed MAC.
    ///
    /// Deterministic for a given entry set: entries are sorted by identifier.
    pub fn encode(&self) -> Result<Vec<u8>, PersonalError> {
        if self.is_disabled() {
            return Err(PersonalError::Disabled);
        }
        if self.entries.len() > MAX_ENTRIES {
            return Err(PersonalError::InvalidCount {
                count: self.entries.len().min(u16::MAX as usize) as u16,
            });
        }
        let total = HEADER_LEN + self.entries.len() * ENTRY_LEN + MAC_LEN;
        if total > MAX_SERIALIZED_BYTES {
            return Err(PersonalError::TooLarge { len: total });
        }
        let count = self.entries.len() as u16;
        let mut sorted: Vec<&Entry> = self.entries.iter().collect();
        sorted.sort_by(|a, b| a.id.cmp(&b.id));

        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&SCHEMA_VERSION.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&self.key_tag);
        for entry in sorted {
            encode_entry(entry, &mut out);
        }
        let mac = compute_mac(&self.key, &out);
        out.extend_from_slice(&mac);
        Ok(out)
    }

    /// Decode and authenticate bytes with the supplied key.
    ///
    /// Strictly validates length, magic, schema version, count, reserved
    /// field, key fingerprint, keyed MAC, and entry invariants. On error the
    /// caller can simply start from [`PersonalStore::new`] with a clone of
    /// the key.
    pub fn decode(
        key: &PersonalKey,
        bytes: &[u8],
    ) -> Result<(PersonalStore, DecodeStatus), PersonalError> {
        if !key.is_available() {
            return Err(PersonalError::Disabled);
        }
        let minimum = HEADER_LEN + MAC_LEN;
        if bytes.len() > MAX_SERIALIZED_BYTES {
            return Err(PersonalError::TooLarge { len: bytes.len() });
        }
        if bytes.len() < minimum {
            return Err(PersonalError::Truncated {
                actual: bytes.len(),
                minimum,
            });
        }
        if bytes[0..8] != MAGIC {
            return Err(PersonalError::BadMagic);
        }
        let version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if version != SCHEMA_VERSION {
            // Future migrations dispatch legacy versions here before parsing
            // the current layout. Schema v0 and unknown versions are rejected
            // so the host can recover an empty store and quarantine the file.
            return Err(PersonalError::UnsupportedVersion(version));
        }
        let count = u16::from_le_bytes([bytes[10], bytes[11]]);
        if count as usize > MAX_ENTRIES {
            return Err(PersonalError::InvalidCount { count });
        }
        let reserved = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        if reserved != 0 {
            return Err(PersonalError::InvalidHeader("reserved field is non-zero"));
        }
        let expected = HEADER_LEN + count as usize * ENTRY_LEN + MAC_LEN;
        if expected > MAX_SERIALIZED_BYTES {
            return Err(PersonalError::TooLarge { len: expected });
        }
        if bytes.len() < expected {
            return Err(PersonalError::Truncated {
                actual: bytes.len(),
                minimum: expected,
            });
        }
        if bytes.len() > expected {
            return Err(PersonalError::TrailingBytes {
                expected,
                actual: bytes.len(),
            });
        }

        let expected_tag = key_tag(key);
        if !ct_eq(&bytes[16..24], &expected_tag) {
            return Err(PersonalError::WrongKey);
        }
        let payload_len = bytes.len() - MAC_LEN;
        let (payload, supplied_mac) = bytes.split_at(payload_len);
        let expected_mac = compute_mac(key, payload);
        if !ct_eq(supplied_mac, &expected_mac) {
            return Err(PersonalError::ChecksumMismatch);
        }

        let mut entries = Vec::with_capacity(count as usize);
        let body = &payload[HEADER_LEN..];
        for i in 0..count as usize {
            let start = i * ENTRY_LEN;
            let raw = &body[start..start + ENTRY_LEN];
            entries.push(decode_entry(raw, i)?);
        }
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        for pair in entries.windows(2) {
            if pair[0].id == pair[1].id {
                let index = entries.iter().position(|e| e.id == pair[1].id).unwrap_or(0);
                return Err(PersonalError::DuplicateEntry { index });
            }
        }

        let store = PersonalStore {
            key: key.clone(),
            key_tag: expected_tag,
            entries,
        };
        Ok((
            store,
            DecodeStatus {
                schema_version: version,
                entries: count as usize,
                migrated_from: None,
            },
        ))
    }

    /// Encode and atomically write the store to `path`.
    pub fn save_atomic(&self, path: &Path) -> Result<(), PersonalError> {
        let bytes = self.encode()?;
        atomic_write(path, &bytes).map_err(PersonalError::Io)
    }

    /// Load a store from `path`, recovering cleanly from missing or bad files.
    ///
    /// See [`LoadStatus`] for the outcome. Never returns raw file contents.
    pub fn load_or_recover(key: &PersonalKey, path: &Path) -> (PersonalStore, LoadStatus) {
        let empty = PersonalStore::new(key.clone());
        if !key.is_available() {
            return (empty, LoadStatus::Disabled);
        }
        let file = match fs::File::open(path) {
            Ok(f) => f,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return (empty, LoadStatus::Fresh),
            Err(_) => return (empty, LoadStatus::IoError),
        };
        let mut bytes = Vec::new();
        let read_result = file
            .take((MAX_SERIALIZED_BYTES as u64) + 1)
            .read_to_end(&mut bytes);
        if read_result.is_err() {
            return (empty, LoadStatus::IoError);
        }
        let decoded = if bytes.len() > MAX_SERIALIZED_BYTES {
            Err(PersonalError::TooLarge { len: bytes.len() })
        } else {
            PersonalStore::decode(key, &bytes)
        };
        match decoded {
            Ok((store, status)) => (store, LoadStatus::Loaded(status)),
            Err(PersonalError::Disabled) => (empty, LoadStatus::Disabled),
            Err(PersonalError::WrongKey) => (empty, LoadStatus::WrongKey),
            Err(err) => {
                if let Ok(quarantine) = quarantine_sibling_path(path) {
                    let _ = fs::rename(path, quarantine);
                }
                (empty, LoadStatus::Recovered(err))
            }
        }
    }
}

/// Normalize and validate a token for keyed identifier derivation.
///
/// Accepts only non-empty, bounded (<= 64 UTF-8 bytes, <= 32 chars) tokens
/// consisting entirely of Latin ASCII letters or entirely of Cyrillic
/// (U+0400..=U+04FF) letters, and returns the lowercase form. Rejects mixed
/// scripts, whitespace, punctuation, digits, and other characters.
pub fn normalize_token(token: &str) -> Option<String> {
    if token.is_empty() || token.len() > MAX_TOKEN_BYTES {
        return None;
    }
    let mut chars = 0usize;
    let mut has_latin = false;
    let mut has_cyrillic = false;
    let mut out = String::with_capacity(token.len());
    for ch in token.chars() {
        chars += 1;
        if chars > MAX_TOKEN_CHARS {
            return None;
        }
        if ch.is_ascii_alphabetic() {
            has_latin = true;
            out.push(ch.to_ascii_lowercase());
        } else if ('\u{0400}'..='\u{04FF}').contains(&ch) && ch.is_alphabetic() {
            has_cyrillic = true;
            let mut lower = ch.to_lowercase();
            let lowered = lower.next()?;
            if lower.next().is_some() {
                return None;
            }
            out.push(lowered);
        } else {
            return None;
        }
    }
    if out.is_empty() || out.len() > MAX_TOKEN_BYTES || (has_latin && has_cyrillic) {
        return None;
    }
    Some(out)
}

/// Atomically write `bytes` to `path` via a sibling temp file, `sync_all`, and
/// `rename`. The temp file name contains only the destination file name,
/// process id, and a counter (never store contents or tokens), is created
/// exclusively with mode 0600 on Unix, and is removed on failure.
///
/// Enforces [`MAX_SERIALIZED_BYTES`]. On Unix this replaces the destination
/// atomically; on Windows `std::fs::rename` does not overwrite an existing
/// destination, so the Windows host layer must supply its own atomic replace.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_SERIALIZED_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "payload exceeds personal store size bound",
        ));
    }
    let (temp_path, mut file) = create_temp_sibling(path)?;
    let result = (|| -> io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    if result.is_ok() {
        #[cfg(unix)]
        {
            let parent = parent_dir(path);
            if let Ok(dir) = fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
    }
    result
}

fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

fn sibling_path(path: &Path, suffix: &str) -> io::Result<PathBuf> {
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let mut name = std::ffi::OsString::from(".");
    name.push(file_name);
    name.push(suffix);
    Ok(parent_dir(path).join(name))
}

fn create_temp_sibling(path: &Path) -> io::Result<(PathBuf, fs::File)> {
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let parent = parent_dir(path);
    for _ in 0..32 {
        let seq = TEMP_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
        let mut name = std::ffi::OsString::from(".");
        name.push(file_name);
        name.push(format!(".lngtmp-{}-{}", std::process::id(), seq));
        let candidate = parent.join(name);
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate unique temp file",
    ))
}

fn quarantine_sibling_path(path: &Path) -> io::Result<PathBuf> {
    sibling_path(path, ".corrupt")
}

// ---------------------------------------------------------------------------
// Identifier derivation and crypto primitives
// ---------------------------------------------------------------------------

#[inline]
fn sip_round(v0: &mut u64, v1: &mut u64, v2: &mut u64, v3: &mut u64) {
    *v0 = v0.wrapping_add(*v1);
    *v1 = v1.rotate_left(13);
    *v1 ^= *v0;
    *v0 = v0.rotate_left(32);
    *v2 = v2.wrapping_add(*v3);
    *v3 = v3.rotate_left(16);
    *v3 ^= *v2;
    *v0 = v0.wrapping_add(*v3);
    *v3 = v3.rotate_left(21);
    *v3 ^= *v0;
    *v2 = v2.wrapping_add(*v1);
    *v1 = v1.rotate_left(17);
    *v1 ^= *v2;
    *v2 = v2.rotate_left(32);
}

/// Clean-room SipHash-2-4 with a 128-bit key and 64-bit output.
fn siphash24(k0: u64, k1: u64, data: &[u8]) -> u64 {
    let mut v0 = 0x736f_6d65_7073_6575u64 ^ k0;
    let mut v1 = 0x646f_7261_6e64_6f6du64 ^ k1;
    let mut v2 = 0x6c79_6765_6e65_7261u64 ^ k0;
    let mut v3 = 0x7465_6462_7974_6573u64 ^ k1;

    let mut chunks = data.chunks_exact(8);
    for chunk in &mut chunks {
        let mut block = [0u8; 8];
        block.copy_from_slice(chunk);
        let m = u64::from_le_bytes(block);
        v3 ^= m;
        sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
        sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
        v0 ^= m;
    }

    let remainder = chunks.remainder();
    let mut last = ((data.len() as u64) & 0xff) << 56;
    for (i, &byte) in remainder.iter().enumerate() {
        last |= (byte as u64) << (8 * i);
    }
    v3 ^= last;
    sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
    sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
    v0 ^= last;

    v2 ^= 0xff;
    for _ in 0..4 {
        sip_round(&mut v0, &mut v1, &mut v2, &mut v3);
    }
    v0 ^ v1 ^ v2 ^ v3
}

/// Domain-separated 128-bit keyed PRF built from two SipHash-2-4 evaluations
/// with distinct output-index suffixes and an unambiguous length-prefixed
/// transcript.
fn prf128(key: &PersonalKey, domain: &[u8], parts: &[&[u8]]) -> [u8; 16] {
    let mut k0_bytes = [0u8; 8];
    let mut k1_bytes = [0u8; 8];
    k0_bytes.copy_from_slice(&key.0[0..8]);
    k1_bytes.copy_from_slice(&key.0[8..16]);
    let k0 = u64::from_le_bytes(k0_bytes);
    let k1 = u64::from_le_bytes(k1_bytes);

    let capacity = PRF_PREFIX.len()
        + 2
        + domain.len()
        + 1
        + parts.iter().map(|p| 4 + p.len()).sum::<usize>()
        + 1;
    let mut transcript = Vec::with_capacity(capacity);
    transcript.extend_from_slice(PRF_PREFIX);
    transcript.extend_from_slice(&(domain.len() as u16).to_le_bytes());
    transcript.extend_from_slice(domain);
    transcript.push(parts.len() as u8);
    for part in parts {
        transcript.extend_from_slice(&(part.len() as u32).to_le_bytes());
        transcript.extend_from_slice(part);
    }

    let mut out = [0u8; 16];
    for index in 0..2u8 {
        transcript.push(index);
        let block = siphash24(k0, k1, &transcript);
        transcript.pop();
        let start = index as usize * 8;
        out[start..start + 8].copy_from_slice(&block.to_le_bytes());
    }
    out
}

fn key_tag(key: &PersonalKey) -> [u8; 8] {
    let full = prf128(key, DOMAIN_KEY_TAG, &[]);
    let mut tag = [0u8; 8];
    tag.copy_from_slice(&full[0..8]);
    tag
}

fn compute_mac(key: &PersonalKey, payload: &[u8]) -> [u8; 16] {
    prf128(key, DOMAIN_MAC, &[payload])
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= std::hint::black_box(*x ^ *y);
    }
    diff == 0
}

fn direction_code(direction: Direction) -> u8 {
    match direction {
        Direction::ToRu => 0,
        Direction::ToEn => 1,
    }
}

fn derive_group_id(
    key: &PersonalKey,
    direction: Direction,
    typed_norm: &str,
    context: ContextBucket,
) -> [u8; 16] {
    let dir = [direction_code(direction)];
    let bucket = [context.code()];
    prf128(
        key,
        DOMAIN_GROUP_ID,
        &[&dir, typed_norm.as_bytes(), &bucket],
    )
}

fn derive_entry_id(
    key: &PersonalKey,
    direction: Direction,
    typed_norm: &str,
    target: u8,
    target_norm: &str,
    context: ContextBucket,
) -> [u8; 16] {
    let dir = [direction_code(direction)];
    let target_tag = [target];
    let bucket = [context.code()];
    prf128(
        key,
        DOMAIN_ENTRY_ID,
        &[
            &dir,
            typed_norm.as_bytes(),
            &target_tag,
            target_norm.as_bytes(),
            &bucket,
        ],
    )
}

// ---------------------------------------------------------------------------
// Entry helpers, decay, eviction
// ---------------------------------------------------------------------------

fn effective_weight(weight: u16, idle_days: u32) -> f64 {
    if idle_days == 0 {
        return weight as f64;
    }
    (weight as f64) * 2.0f64.powf(-(idle_days as f64) / (HALF_LIFE_DAYS as f64))
}

fn stamp_seen(entry: &Entry, stamp: u32) -> bool {
    let count = (entry.stamp_count as usize).min(STAMP_RING_LEN);
    entry.stamps[..count].contains(&stamp)
}

fn push_stamp(entry: &mut Entry, stamp: u32) {
    let count = (entry.stamp_count as usize).min(STAMP_RING_LEN);
    if count < STAMP_RING_LEN {
        entry.stamps[count] = stamp;
        entry.stamp_count = (count + 1) as u8;
    } else {
        entry.stamps.rotate_left(1);
        entry.stamps[STAMP_RING_LEN - 1] = stamp;
    }
}

fn evict_weakest_oldest(entries: &mut Vec<Entry>) {
    if entries.is_empty() {
        return;
    }
    let mut victim = 0usize;
    for i in 1..entries.len() {
        let a = &entries[i];
        let b = &entries[victim];
        let ordering = (a.weight, a.last_day, a.id).cmp(&(b.weight, b.last_day, b.id));
        if ordering == std::cmp::Ordering::Less {
            victim = i;
        }
    }
    entries.remove(victim);
}

// ---------------------------------------------------------------------------
// Binary serialization
// ---------------------------------------------------------------------------

fn encode_entry(entry: &Entry, out: &mut Vec<u8>) {
    out.extend_from_slice(&entry.group_id);
    out.extend_from_slice(&entry.id);
    out.push(entry.target);
    out.extend_from_slice(&entry.weight.to_le_bytes());
    out.extend_from_slice(&entry.last_day.to_le_bytes());
    for stamp in entry.stamps {
        out.extend_from_slice(&stamp.to_le_bytes());
    }
    out.push(entry.stamp_count);
}

fn decode_entry(raw: &[u8], index: usize) -> Result<Entry, PersonalError> {
    debug_assert_eq!(raw.len(), ENTRY_LEN);
    let mut group_id = [0u8; 16];
    group_id.copy_from_slice(&raw[0..16]);
    let mut id = [0u8; 16];
    id.copy_from_slice(&raw[16..32]);
    let target = raw[32];
    if target != TARGET_KEEP && target != TARGET_PREFER {
        return Err(PersonalError::InvalidEntry {
            index,
            reason: "unknown target tag",
        });
    }
    let weight = u16::from_le_bytes([raw[33], raw[34]]);
    if weight == 0 || weight > MAX_WEIGHT {
        return Err(PersonalError::InvalidEntry {
            index,
            reason: "weight out of range",
        });
    }
    let last_day = u32::from_le_bytes([raw[35], raw[36], raw[37], raw[38]]);
    let mut stamps = [0u32; STAMP_RING_LEN];
    for (i, slot) in stamps.iter_mut().enumerate() {
        let start = 39 + i * 4;
        *slot = u32::from_le_bytes([raw[start], raw[start + 1], raw[start + 2], raw[start + 3]]);
    }
    let stamp_count = raw[55];
    if stamp_count == 0 || stamp_count as usize > STAMP_RING_LEN {
        return Err(PersonalError::InvalidEntry {
            index,
            reason: "invalid stamp count",
        });
    }
    for &unused in &stamps[stamp_count as usize..] {
        if unused != 0 {
            return Err(PersonalError::InvalidEntry {
                index,
                reason: "non-zero unused stamp slot",
            });
        }
    }
    Ok(Entry {
        group_id,
        id,
        target,
        weight,
        last_day,
        stamps,
        stamp_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key() -> PersonalKey {
        PersonalKey::new([
            0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
            0xee, 0xff,
        ])
    }

    #[test]
    fn personal_siphash24_reference_vectors() {
        let key: [u8; 16] = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ];
        let k0 = u64::from_le_bytes(key[0..8].try_into().unwrap());
        let k1 = u64::from_le_bytes(key[8..16].try_into().unwrap());
        let expected: [u64; 5] = [
            0x726fdb47dd0e0e31,
            0x74f839c593dc67fd,
            0x0d6c8009d9a94f5a,
            0x85676696d7fb7e2d,
            0xcf2794e0277187b7,
        ];
        for (len, want) in expected.iter().enumerate() {
            let msg: Vec<u8> = (0..len as u8).collect();
            assert_eq!(siphash24(k0, k1, &msg), *want, "siphash len {len}");
        }
    }

    #[test]
    fn personal_prf_is_deterministic_domain_separated_and_keyed() {
        let k1 = test_key();
        let k2 = PersonalKey::new([0x42; 16]);
        let a = prf128(&k1, b"domain-a", &[b"alpha", b"beta"]);
        let a2 = prf128(&k1, b"domain-a", &[b"alpha", b"beta"]);
        let b = prf128(&k1, b"domain-b", &[b"alpha", b"beta"]);
        let c = prf128(&k2, b"domain-a", &[b"alpha", b"beta"]);
        assert_eq!(a, a2);
        assert_ne!(a, b);
        assert_ne!(a, c);
        // Length-prefixing prevents part-boundary ambiguity.
        let split1 = prf128(&k1, b"domain-a", &[b"ab", b"c"]);
        let split2 = prf128(&k1, b"domain-a", &[b"a", b"bc"]);
        assert_ne!(split1, split2);
    }

    #[test]
    fn personal_normalization_rules() {
        assert_eq!(normalize_token("Hello").as_deref(), Some("hello"));
        assert_eq!(normalize_token("ПРИВЕТ").as_deref(), Some("привет"));
        assert_eq!(normalize_token("Ёлка").as_deref(), Some("ёлка"));
        assert_eq!(normalize_token("GHbdtn").as_deref(), Some("ghbdtn"));
        assert_eq!(normalize_token(""), None);
        assert_eq!(normalize_token(" two"), None);
        assert_eq!(normalize_token("word!"), None);
        assert_eq!(normalize_token("abc123"), None);
        assert_eq!(normalize_token("abcПривет"), None);
        assert_eq!(normalize_token("naïve"), None);
        assert_eq!(normalize_token(&"a".repeat(MAX_TOKEN_BYTES + 1)), None);
        assert_eq!(normalize_token(&"a".repeat(MAX_TOKEN_CHARS + 1)), None);
    }

    #[test]
    fn personal_key_debug_redacts_and_zero_is_disabled() {
        let key = test_key();
        assert!(key.is_available());
        assert_eq!(format!("{key:?}"), "PersonalKey(<redacted>)");
        assert!(!PersonalKey::zero().is_available());
        let store = PersonalStore::zero_disabled_for_test();
        assert!(store.is_disabled());
        assert_eq!(store.encode(), Err(PersonalError::Disabled));
    }

    impl PersonalStore {
        fn zero_disabled_for_test() -> Self {
            PersonalStore::new(PersonalKey::zero())
        }
    }

    #[test]
    fn personal_decode_rejects_malformed_authenticated_entries() {
        let key = test_key();
        let mut store = PersonalStore::new(key.clone());
        let event = PersonalEvent {
            direction: Direction::ToRu,
            context: ContextBucket::En,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: 1,
            evidence: PersonalEvidence::CorrectedTo {
                typed_token: "ghbdtn",
                candidate_output: "привет",
            },
        };
        for stamp in 1..=2 {
            let mut ev = event;
            ev.independent_stamp = stamp;
            assert!(matches!(
                store.record(&ev, 0),
                RecordOutcome::Recorded { .. }
            ));
        }
        let good = store.encode().unwrap();

        // Forge entries with a valid keyed MAC to exercise structural checks.
        let mut payload = good[..good.len() - MAC_LEN].to_vec();
        let bad_mac = compute_mac(&key, &payload);
        assert_eq!(&good[good.len() - MAC_LEN..], &bad_mac);

        // Weight zero.
        let mut zero_weight = payload.clone();
        zero_weight[HEADER_LEN + 33] = 0;
        zero_weight[HEADER_LEN + 34] = 0;
        let mut forged = zero_weight.clone();
        forged.extend_from_slice(&compute_mac(&key, &zero_weight));
        assert_eq!(
            PersonalStore::decode(&key, &forged).unwrap_err(),
            PersonalError::InvalidEntry {
                index: 0,
                reason: "weight out of range"
            }
        );

        // Unknown target tag.
        payload[HEADER_LEN + 32] = 9;
        let mut forged = payload.clone();
        forged.extend_from_slice(&compute_mac(&key, &payload));
        assert_eq!(
            PersonalStore::decode(&key, &forged).unwrap_err(),
            PersonalError::InvalidEntry {
                index: 0,
                reason: "unknown target tag"
            }
        );

        // Non-zero reserved header field.
        let mut reserved = good[..good.len() - MAC_LEN].to_vec();
        reserved[12] = 1;
        let mut forged = reserved.clone();
        forged.extend_from_slice(&compute_mac(&key, &reserved));
        assert_eq!(
            PersonalStore::decode(&key, &forged).unwrap_err(),
            PersonalError::InvalidHeader("reserved field is non-zero")
        );
    }
}
