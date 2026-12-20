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
//!   positive `log10_delta` bias for that candidate. A correction whose
//!   normalized candidate equals the normalized typed token is rejected
//!   (`CandidateEqualsTyped`); it can never create an active `Prefer`.
//!
//! Events are accepted only when [`EvidenceFlags::explicit_user_edit`] is
//! true and every exclusion flag (`sensitive_surface`, `pasted`,
//! `lng_injected_output`, `command_or_code`) is false. Absence of undo,
//! timeouts, ordinary typing, and LNG's own injected output are never
//! evidence and have no API here.
//!
//! Each entry needs at least [`ACTIVE_EVIDENCE_THRESHOLD`] independent events
//! for bias to be active. `independent_stamp` is a host-supplied globally
//! strictly monotonic edit-instance counter, not a per-entry counter. The
//! store persists one global high-water mark (`max_stamp` + `has_stamp`) in
//! its header and rejects any event with `stamp <= max_stamp` as
//! `DuplicateStamp`, even after the relevant entry was removed by conflict,
//! prune, or eviction. This prevents replayed old stamps from resurrecting
//! preferences. Counters must not wrap within a store's lifetime: wrapped
//! stamps are conservatively rejected forever; at 32-bit exhaustion the host
//! must rotate the key or explicitly reset the store (which clears entries
//! and the high-water mark) and restart its edit counter. Each accepted event
//! for one target decrements conflicting sibling targets in the same
//! `(direction, typed token, context bucket)` group by one, so alternating or
//! conflicting edits neutralize each other and repeated reversals can turn a
//! preference around. Stored weights saturate at [`MAX_WEIGHT`].
//!
//! Lookup combines effective (decayed) sibling weights:
//!
//! ```text
//! prefer_net(candidate) = prefer(candidate) - keep - sum(prefer(other))
//! keep_net              = keep - sum(prefer(all))
//! ```
//!
//! Bias is active only when the winning entry has at least
//! [`ACTIVE_EVIDENCE_THRESHOLD`] stored events and its net effective
//! (decayed) weight is at least `1.0`. Therefore ties, sub-threshold,
//! expired, decayed, or conflicting states return an inactive bias.
//! Magnitudes:
//!
//! * `Prefer`: `log10_delta = 0.5 + 0.3 * confidence` in `[0.5, +0.8]`.
//! * `Keep`: `log10_delta = -(0.8 + 0.4 * confidence)` in `[-1.2, -0.8]`.
//! * `confidence = clamp(net / 6.0, 0.0, 1.0)`.
//!
//! This module never creates candidate outputs. The engine/caller must apply
//! all safety and hard-exclusion guards first, then add the returned
//! `log10_delta` only when `active` is true.
//!
//! # Decay, rollback, and bounds
//!
//! Time is an explicit `now_day: u32` supplied by the host; this module never
//! reads a system clock. Weight decays with a 30-day half-life. Entries idle
//! for 180 days expire; `record` and `prune` remove them and `lookup` ignores
//! them. If `now_day` moves backwards relative to an entry's `last_day`
//! (host clock/counter rollback), that entry is conservatively treated as
//! expired: `prune` removes it, `lookup` ignores it, and it never freezes at
//! full weight or gains weight. At most [`MAX_ENTRIES`] entries are kept;
//! inserting into a full store deterministically evicts the entry with the
//! lowest effective (decayed) weight at `now_day`, then oldest `last_day`,
//! then lexicographically smallest identifier. Lookup and record are O(n)
//! with n <= 512.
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
//! # Persistence format (schema version 3)
//!
//! All integers are little-endian. The layout is fixed-size:
//!
//! ```text
//! offset  size  field
//! 0       8     magic "LNGPERS\0"
//! 8       2     schema_version = 3
//! 10      2     entry_count (<= 512)
//! 12      4     global max_stamp (u32)
//! 16      1     has_stamp (0 or 1)
//! 17      7     reserved (must be zero)
//! 24      8     key fingerprint tag (non-secret keyed check value)
//! 32      56*n  entries, sorted by entry_id when encoded
//! 32+56n  16    integrity tag (two SipHash-2-4 halves over all prior bytes)
//! ```
//!
//! When `has_stamp` is 0, `max_stamp` must be 0 (no accepted event since
//! creation/reset). When `has_stamp` is 1, `max_stamp` is the greatest stamp
//! of any accepted event, including events whose entries were later removed.
//!
//! Each 56-byte entry holds `group_id` (16), `entry_id` (16), target byte
//! (0 = keep, 1 = prefer), weight (`u16`), `last_day` (`u32`), and 17 reserved
//! bytes (must be zero). Schema versions 0, 1, and 2 (unshipped earlier
//! layouts with a per-entry stamp ring or per-entry high-water mark) are
//! rejected like any other unsupported version.
//!
//! Decoding enforces the 64 KiB serialized bound, exact lengths (no trailing
//! bytes), magic, version, count, header/entry reserved fields, header stamp
//! invariants, per-entry field invariants, integrity tag, and fingerprint.
//! On integrity-tag failure the stored fingerprint is compared with the
//! supplied key's derived fingerprint: a match means the key is right and the
//! file is corrupt ([`PersonalError::ChecksumMismatch`]); a mismatch returns
//! [`PersonalError::WrongKey`], which covers both a wrong key and a corrupted
//! fingerprint byte (ambiguous without the key). A valid-tag file with a
//! mismatched fingerprint is also [`PersonalError::WrongKey`]. Schema v0,
//! v1, v2, and unknown/future versions return
//! [`PersonalError::UnsupportedVersion`]. There is currently no older
//! supported schema; a future migration should dispatch on the version before
//! parsing the current layout and report `DecodeStatus::migrated_from`.
//!
//! The 16-byte integrity tag is formed from two SipHash-2-4 evaluations for
//! local corruption/tamper detection. It is not a standardized 128-bit MAC.
//!
//! [`PersonalStore::load_or_recover`] reads at most the size bound, returns a
//! fresh empty store when the file is absent, and never includes tokens in
//! quarantine names. [`PersonalError::WrongKey`] (wrong key, or a possibly
//! corrupted fingerprint byte) is non-destructive: the main file is left
//! untouched and the result is [`LoadStatus::WrongKey`], so a later load with
//! the rightful key recovers every entry. Corruption with a matching
//! fingerprint is preserved under a uniquely reserved `.corrupt[.N]` sibling
//! name; unsupported-version files are preserved under unique
//! `.unsupported-v{version}[.N]` names and reported through
//! [`LoadStatus::UnsupportedVersion`]. Quarantine reservation uses
//! `create_new` marker files and atomic replacement so concurrent processes
//! cannot overwrite each other's preserved files; if quarantine cannot be
//! performed the status still reports the error (and `UnsupportedVersion`
//! carries `quarantine: None`). Leftover temp files from interrupted writes
//! are ignored on load.
//!
//! [`PersonalStore::reset`] clears all entries and the global stamp
//! high-water mark while keeping the key and fingerprint; the host must also
//! restart its edit counter (or rotate the key) after reset. Disabling
//! personalization is host-controlled (simply do not call `record`/`lookup`,
//! or use a zero key); this module has no hidden enable switch.
//!
//! # Threat model and limitations
//!
//! * Keyed identifiers prevent casual plaintext recovery from the file, but
//!   low-entropy words are vulnerable to offline dictionary attacks by anyone
//!   who obtains both the file and the key (or can test candidate keys via the
//!   fingerprint/integrity tag). This is not a legal or absolute anonymity
//!   guarantee.
//! * Host key custody (for example Windows DPAPI) is planned outside this
//!   portable core. Losing the key makes old data unreadable. On integrity
//!   failure, a fingerprint mismatch (wrong key, or possibly a corrupted
//!   fingerprint byte) returns `WrongKey` and leaves the file untouched, so a
//!   later load with the rightful key recovers it; corruption with a matching
//!   fingerprint returns `ChecksumMismatch` and is quarantined.
//! * The file leaks bounded frequency and timing patterns: entry count,
//!   weights, last-use days, the global stamp high-water mark, and coarse
//!   context buckets. It contains no raw text, sentences, context, logs, or
//!   telemetry. `Debug` formatting of keys, events, and evidence is redacted
//!   to kinds and lengths.
//! * On a shared machine/profile, anyone who can invoke LNG under the same OS
//!   account and key shares the learned preferences. Separate profiles need
//!   separate keys or files.
//! * Integrity uses two SipHash-2-4 halves as a local keyed tamper/corruption
//!   check, not a standardized 128-bit MAC construction. It does not contain
//!   the secret key itself, but the 8-byte fingerprint allows checking a
//!   candidate key offline.
//! * [`atomic_write`] uses a sibling temp file created exclusively (mode 0600
//!   on Unix) with `sync_all`, then platform replacement: `rename` on Unix
//!   and `MoveFileExW(REPLACE_EXISTING | WRITE_THROUGH)` on Windows. The
//!   temp file is removed if replacement fails. [`atomic_write_with`] and
//!   [`PersonalStore::save_atomic_with`] let a host supply its own atomic
//!   replace callback. On Unix the parent directory is also synced. Windows
//!   replacement guarantees depend on the underlying filesystem; no
//!   cross-platform power-loss transaction is claimed.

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
pub const SCHEMA_VERSION: u16 = 3;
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

const CONFLICT_DECREMENT: u16 = 1;
const ACTIVE_MIN_NET: f64 = 1.0;
const SATURATION_EVENTS: f64 = 6.0;
const PREFER_LOG10_MIN: f64 = 0.5;
const PREFER_LOG10_SPAN: f64 = 0.3;
const KEEP_LOG10_MIN_MAG: f64 = 0.8;
const KEEP_LOG10_SPAN_MAG: f64 = 0.4;

const MAGIC: [u8; 8] = *b"LNGPERS\0";
const HEADER_LEN: usize = 32;
const HEADER_RESERVED_START: usize = 17;
const HEADER_KEY_TAG_OFFSET: usize = 24;
const MAC_LEN: usize = 16;
const ENTRY_LEN: usize = 56;
const ENTRY_RESERVED_START: usize = 39;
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
///
/// `Debug` is redacted: it prints only variant kind and token byte lengths,
/// never raw tokens.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PersonalEvidence<'a> {
    /// User reverted an LNG correction back to the originally typed token.
    RevertedToTyped { typed_token: &'a str },
    /// User corrected LNG's output to a different token. Normalized equality
    /// with the typed token is rejected by `record`.
    CorrectedTo {
        typed_token: &'a str,
        candidate_output: &'a str,
    },
}

impl fmt::Debug for PersonalEvidence<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PersonalEvidence::RevertedToTyped { typed_token } => f
                .debug_struct("RevertedToTyped")
                .field("typed_bytes", &typed_token.len())
                .finish(),
            PersonalEvidence::CorrectedTo {
                typed_token,
                candidate_output,
            } => f
                .debug_struct("CorrectedTo")
                .field("typed_bytes", &typed_token.len())
                .field("candidate_bytes", &candidate_output.len())
                .finish(),
        }
    }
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
///
/// `Debug` is redacted (see [`PersonalEvidence`]); it never prints raw tokens.
#[derive(Clone, Copy)]
pub struct PersonalEvent<'a> {
    pub direction: Direction,
    pub context: ContextBucket,
    pub flags: EvidenceFlags,
    /// Host edit instance id / globally strictly monotonic counter. Any
    /// stamp `<=` the store's persisted global high-water mark is ignored as
    /// a duplicate, replay, or counter wrap (even after the target entry was
    /// removed by conflict, prune, or eviction; events are not accepted after
    /// a wrap; reset the store and restart the counter, or rotate the key, at
    /// counter exhaustion).
    pub independent_stamp: u32,
    pub evidence: PersonalEvidence<'a>,
}

impl fmt::Debug for PersonalEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersonalEvent")
            .field("direction", &self.direction)
            .field("context", &self.context)
            .field("flags", &self.flags)
            .field("independent_stamp", &self.independent_stamp)
            .field("evidence", &self.evidence)
            .finish()
    }
}

/// Why an event was not learned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IgnoreReason {
    KeyUnavailable,
    ForbiddenEvidenceFlag,
    ExplicitEditMissing,
    InvalidToken,
    /// `CorrectedTo` candidate normalized equal to the typed token.
    CandidateEqualsTyped,
    /// Stamp was not strictly greater than the store's persisted global
    /// high-water mark (duplicate, replay, out-of-order, or counter wrap).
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
    /// Schema v0, superseded v1/v2, or an unknown/future version. Host should
    /// recover empty and preserve/quarantine the file under a clearly named
    /// unsupported-version sibling.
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
    /// Stored fingerprint did not match the supplied key's derived
    /// fingerprint: covers a wrong key and a possibly corrupted fingerprint
    /// byte (ambiguous without the key). File is non-destructive in
    /// `load_or_recover`.
    WrongKey,
    /// Integrity tag failed while the stored fingerprint matched the supplied
    /// key: corruption with the right key.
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
    /// currently supported, so this is `None` for schema v3.
    pub migrated_from: Option<u16>,
}

/// Outcome of [`PersonalStore::load_or_recover`].
#[derive(Debug)]
pub enum LoadStatus {
    /// No store file existed; fresh empty store returned.
    Fresh,
    /// Existing file decoded successfully.
    Loaded(DecodeStatus),
    /// File had a structural, format, or integrity failure with a matching
    /// key fingerprint (therefore corruption). It was preserved under a
    /// uniquely reserved `.corrupt[.N]` sibling name when possible, and an
    /// empty store is returned. If quarantine reservation/replacement fails,
    /// the original main file is left in place and this status still reports
    /// the decode error.
    Recovered(PersonalError),
    /// Stored fingerprint did not match the supplied key (wrong key, or a
    /// possibly corrupted fingerprint byte). The main file is left completely
    /// untouched (no rename/quarantine) and an empty store is returned, so a
    /// later load with the rightful key recovers all entries.
    WrongKey,
    /// File declared an unsupported/unknown schema version (including v0,
    /// superseded v1/v2, or a future version). It is preserved via a uniquely
    /// reserved `.unsupported-v{version}[.N]` sibling when possible, the
    /// returned `quarantine` path is set on success (or `None` if reservation/
    /// replacement failed, leaving the main file in place), and an empty store
    /// is returned.
    UnsupportedVersion {
        version: u16,
        quarantine: Option<PathBuf>,
    },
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
}

/// Bounded local personalization store.
///
/// Owns the in-memory key so `encode` can authenticate and `lookup`/`record`
/// can derive identifiers without re-supplying it. The key itself is never
/// serialized.
pub struct PersonalStore {
    key: PersonalKey,
    key_tag: [u8; 8],
    /// Global strictly-increasing accepted-event high-water mark.
    max_stamp: u32,
    has_stamp: bool,
    entries: Vec<Entry>,
}

impl fmt::Debug for PersonalStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersonalStore")
            .field("disabled", &self.is_disabled())
            .field("entries", &self.entries.len())
            .field("has_stamp", &self.has_stamp)
            .field("max_stamp", &self.max_stamp)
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
            max_stamp: 0,
            has_stamp: false,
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

    /// Global stamp high-water mark, or `None` if no event has been accepted
    /// since creation/reset. Any future accepted event must use a stamp
    /// strictly greater than this value.
    pub fn max_stamp(&self) -> Option<u32> {
        if self.has_stamp {
            Some(self.max_stamp)
        } else {
            None
        }
    }

    /// Clear all learned entries and the global stamp high-water mark. The
    /// key and fingerprint are retained. The host must restart its edit
    /// counter (or rotate the key) when resetting, including after 32-bit
    /// counter exhaustion; reset intentionally discards the replay floor.
    pub fn reset(&mut self) {
        self.entries.clear();
        self.max_stamp = 0;
        self.has_stamp = false;
    }

    /// Remove expired entries (including entries whose `last_day` is in the
    /// future relative to `now_day`, treated conservatively as rollback
    /// expiry), returning how many were removed.
    pub fn prune(&mut self, now_day: u32) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|e| match elapsed_days(e.last_day, now_day) {
                Some(idle) => idle < EXPIRE_DAYS,
                None => false,
            });
        before - self.entries.len()
    }

    /// Record one explicit-user-edit evidence event at `now_day`.
    ///
    /// Invalid/forbidden events are ignored and do not modify the store.
    /// `CorrectedTo` whose normalized candidate equals the normalized typed
    /// token is ignored as `CandidateEqualsTyped`. `independent_stamp` is a
    /// global strictly monotonic edit-instance counter: it must be strictly
    /// greater than the store's persisted high-water mark (including after
    /// entry removal), otherwise the event is ignored as `DuplicateStamp`
    /// without mutating entries or the mark.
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
        if target == TARGET_PREFER && target_norm == typed_norm {
            return RecordOutcome::Ignored(IgnoreReason::CandidateEqualsTyped);
        }

        let stamp = event.independent_stamp;
        // Global replay floor: checked before any mutation so rejected events
        // neither prune nor alter entries or sibling weights.
        if self.has_stamp && stamp <= self.max_stamp {
            return RecordOutcome::Ignored(IgnoreReason::DuplicateStamp);
        }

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

        // Conflicting targets in the same group lose one unit of support.
        self.entries.retain_mut(|e| {
            if e.group_id == group_id && e.id != entry_id {
                e.weight = e.weight.saturating_sub(CONFLICT_DECREMENT);
                e.weight > 0
            } else {
                true
            }
        });

        let weight = if let Some(idx) = self.entries.iter().position(|e| e.id == entry_id) {
            let e = &mut self.entries[idx];
            e.weight = e.weight.saturating_add(1).min(MAX_WEIGHT);
            // prune(now_day) removed future-dated entries, so last_day <= now_day.
            e.last_day = now_day;
            e.weight
        } else {
            while self.entries.len() >= MAX_ENTRIES {
                evict_weakest_oldest(&mut self.entries, now_day);
            }
            self.entries.push(Entry {
                group_id,
                id: entry_id,
                target,
                weight: 1,
                last_day: now_day,
            });
            1
        };

        // Only accepted, fully processed events advance the global mark.
        self.max_stamp = stamp;
        self.has_stamp = true;
        RecordOutcome::Recorded { weight }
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
            let idle = match elapsed_days(e.last_day, now_day) {
                Some(idle) if idle < EXPIRE_DAYS => idle,
                // Expired or future-dated (rollback): inactive, never frozen.
                _ => continue,
            };
            if e.weight == 0 {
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

    /// Encode the store into the versioned binary format with a keyed
    /// integrity tag (two SipHash-2-4 halves for local tamper detection).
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
        out.extend_from_slice(&self.max_stamp.to_le_bytes());
        out.push(if self.has_stamp { 1 } else { 0 });
        out.extend_from_slice(&[0u8; 7]);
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
    /// Strictly validates length, magic, schema version, count, header stamp
    /// fields, reserved fields, entry invariants, integrity tag, and key
    /// fingerprint. On integrity-tag failure, a matching fingerprint means
    /// corruption ([`PersonalError::ChecksumMismatch`]); a mismatching
    /// fingerprint returns [`PersonalError::WrongKey`] (wrong key, or a
    /// possibly corrupted fingerprint byte). A valid-tag file with a
    /// mismatching fingerprint is also [`PersonalError::WrongKey`]. On error
    /// the caller can simply start from [`PersonalStore::new`] with a clone of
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
            // the current layout. Schema v0, superseded v1/v2, and unknown
            // versions are rejected so the host can recover an empty store and
            // preserve the file under a clearly named unsupported-version
            // quarantine.
            return Err(PersonalError::UnsupportedVersion(version));
        }
        let count = u16::from_le_bytes([bytes[10], bytes[11]]);
        if count as usize > MAX_ENTRIES {
            return Err(PersonalError::InvalidCount { count });
        }
        let global_max_stamp = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        let has_stamp = match bytes[16] {
            0 => false,
            1 => true,
            _ => return Err(PersonalError::InvalidHeader("invalid has_stamp flag")),
        };
        if !has_stamp && global_max_stamp != 0 {
            return Err(PersonalError::InvalidHeader(
                "max_stamp must be zero when has_stamp is unset",
            ));
        }
        if !has_stamp && count != 0 {
            return Err(PersonalError::InvalidHeader("entries require has_stamp"));
        }
        if bytes[HEADER_RESERVED_START..HEADER_KEY_TAG_OFFSET]
            .iter()
            .any(|&b| b != 0)
        {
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

        // Verify the keyed integrity tag, then classify failures using the
        // stored fingerprint against the supplied key's derived fingerprint.
        //  * MAC fail + fingerprint match    => key is right, data corrupt.
        //  * MAC fail + fingerprint mismatch => wrong key OR corrupted
        //    fingerprint byte (ambiguous; non-destructive WrongKey).
        //  * MAC valid + fingerprint mismatch => WrongKey (tag-valid file with
        //    a fingerprint that does not match the key).
        let payload_len = bytes.len() - MAC_LEN;
        let (payload, supplied_mac) = bytes.split_at(payload_len);
        let stored_tag = &bytes[HEADER_KEY_TAG_OFFSET..HEADER_KEY_TAG_OFFSET + 8];
        let expected_tag = key_tag(key);
        let tag_matches = ct_eq(stored_tag, &expected_tag);
        let expected_mac = compute_mac(key, payload);
        if !ct_eq(supplied_mac, &expected_mac) {
            if tag_matches {
                return Err(PersonalError::ChecksumMismatch);
            }
            return Err(PersonalError::WrongKey);
        }
        if !tag_matches {
            return Err(PersonalError::WrongKey);
        }

        let mut entries = Vec::with_capacity(count as usize);
        let body = &payload[HEADER_LEN..];
        for i in 0..count as usize {
            let start = i * ENTRY_LEN;
            let raw = &body[start..start + ENTRY_LEN];
            entries.push(decode_entry(raw, i)?);
        }
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        for (pair_index, pair) in entries.windows(2).enumerate() {
            if pair[0].id == pair[1].id {
                return Err(PersonalError::DuplicateEntry {
                    index: pair_index + 1,
                });
            }
        }

        let store = PersonalStore {
            key: key.clone(),
            key_tag: expected_tag,
            max_stamp: global_max_stamp,
            has_stamp,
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

    /// Encode and atomically write the store to `path` using the platform
    /// replacement primitive (`rename` on Unix,
    /// `MoveFileExW(REPLACE_EXISTING | WRITE_THROUGH)` on Windows).
    pub fn save_atomic(&self, path: &Path) -> Result<(), PersonalError> {
        let bytes = self.encode()?;
        atomic_write(path, &bytes).map_err(PersonalError::Io)
    }

    /// Encode and atomically write the store using a host-supplied replacement
    /// callback `replace(temp_path, destination_path)`. The callback must
    /// atomically move `temp_path` over `destination_path` (replacing an
    /// existing destination) or return an error. If it returns an error, panics,
    /// or returns `Ok` while leaving the temp file in place, the temp file is
    /// removed and the operation fails (or resumes the panic); the destination
    /// is expected to be unchanged on error.
    pub fn save_atomic_with<F>(&self, path: &Path, replace: F) -> Result<(), PersonalError>
    where
        F: FnOnce(&Path, &Path) -> io::Result<()>,
    {
        let bytes = self.encode()?;
        atomic_write_with(path, &bytes, replace).map_err(PersonalError::Io)
    }

    /// Load a store from `path`, recovering cleanly from missing or bad files.
    ///
    /// See [`LoadStatus`] for the outcome. Never returns raw file contents.
    /// Quarantine names are reserved with `create_new` markers and unique
    /// `[.N]` suffixes so concurrent processes preserve prior files rather
    /// than overwriting them:
    /// * corruption with matching key fingerprint -> `.corrupt[.N]`;
    /// * unsupported versions -> `.unsupported-v{version}[.N]`;
    /// * wrong key (or possibly corrupted fingerprint byte) -> file untouched,
    ///   no quarantine, [`LoadStatus::WrongKey`].
    ///
    /// If quarantine reservation/replacement fails, the main file is left in
    /// place; the error is still reported (`Recovered(error)` or
    /// `UnsupportedVersion { quarantine: None, .. }`).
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
            Err(PersonalError::UnsupportedVersion(version)) => {
                let quarantine = quarantine_file(path, &format!("unsupported-v{version}")).ok();
                (
                    empty,
                    LoadStatus::UnsupportedVersion {
                        version,
                        quarantine,
                    },
                )
            }
            Err(err) => {
                // Structural/format failure or integrity failure with a
                // matching fingerprint: preserve under `.corrupt[.N]`.
                let _ = quarantine_file(path, "corrupt");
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
/// the platform replacement primitive. The temp file name contains only the
/// destination file name, process id, and a counter (never store contents or
/// tokens), is created exclusively with mode 0600 on Unix, and is removed on
/// failure.
///
/// Enforces [`MAX_SERIALIZED_BYTES`]. On Unix replacement uses `rename` and
/// best-effort parent directory sync. On Windows replacement uses
/// `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)` so an
/// existing destination is atomically replaced rather than failing. For a
/// host-provided replacement mechanism use [`atomic_write_with`].
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    atomic_write_with(path, bytes, replace_file)
}

/// Like [`atomic_write`], but uses `replace(temp_path, destination_path)` to
/// move the synced temp file over the destination. The callback must replace
/// an existing destination atomically (or fail without relying on partial
/// state). If it returns an error, panics, or returns `Ok` while leaving the
/// temp file in place, the temp file is removed and an error (or resumed
/// panic) is produced; success is never reported while the destination is
/// unchanged.
pub fn atomic_write_with<F>(path: &Path, bytes: &[u8], replace: F) -> io::Result<()>
where
    F: FnOnce(&Path, &Path) -> io::Result<()>,
{
    if bytes.len() > MAX_SERIALIZED_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "payload exceeds personal store size bound",
        ));
    }
    let (temp_path, mut file) = create_temp_sibling(path)?;
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        replace(&temp_path, path)?;
        if temp_path.exists() {
            let _ = fs::remove_file(&temp_path);
            return Err(io::Error::new(
                io::ErrorKind::Other,
                "replace callback returned Ok but left the temp file in place",
            ));
        }
        Ok(())
    }));
    match outcome {
        Ok(Ok(())) => {
            #[cfg(unix)]
            {
                let parent = parent_dir(path);
                if let Ok(dir) = fs::File::open(parent) {
                    let _ = dir.sync_all();
                }
            }
            Ok(())
        }
        Ok(Err(err)) => {
            let _ = fs::remove_file(&temp_path);
            Err(err)
        }
        Err(panic_payload) => {
            let _ = fs::remove_file(&temp_path);
            std::panic::resume_unwind(panic_payload);
        }
    }
}

#[cfg(not(windows))]
fn replace_file(temp: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(temp, destination)
}

#[cfg(windows)]
fn replace_file(temp: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    const MOVEFILE_REPLACE_EXISTING: u32 = 0x0000_0001;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x0000_0008;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(
            lp_existing_file_name: *const u16,
            lp_new_file_name: *const u16,
            dw_flags: u32,
        ) -> i32;
    }

    let from: Vec<u16> = temp
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let to: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: both paths are NUL-terminated UTF-16 buffers that live for the
    // duration of the call; MoveFileExW does not retain the pointers.
    let ok = unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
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

/// Preserve `path` under a unique sibling name `.<file>.<label>[.N]`.
///
/// A `create_new(true)` marker reserves the unique name without an
/// exists-then-rename race, then the platform atomic replacement overwrites
/// that marker with the original file. Concurrent processes cannot overwrite
/// each other's quarantined files. If replacement fails, the marker is
/// removed and the original main file is left in place. Caller-supplied
/// labels contain only fixed text or a numeric schema version, never tokens.
fn quarantine_file(path: &Path, label: &str) -> io::Result<PathBuf> {
    for attempt in 0..=9999u32 {
        let suffix = if attempt == 0 {
            format!(".{label}")
        } else {
            format!(".{label}.{attempt}")
        };
        let candidate = sibling_path(path, &suffix)?;
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(marker) => {
                drop(marker);
                match replace_file(path, &candidate) {
                    Ok(()) => return Ok(candidate),
                    Err(err) => {
                        let _ = fs::remove_file(&candidate);
                        return Err(err);
                    }
                }
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free quarantine filename",
    ))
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

/// Elapsed days for an entry, or `None` when `now_day` moved backwards
/// relative to `last_day` (rollback is conservatively treated as expiry).
fn elapsed_days(last_day: u32, now_day: u32) -> Option<u32> {
    if now_day < last_day {
        None
    } else {
        Some(now_day - last_day)
    }
}

fn effective_weight(weight: u16, idle_days: u32) -> f64 {
    if idle_days == 0 {
        return weight as f64;
    }
    (weight as f64) * 2.0f64.powf(-(idle_days as f64) / (HALF_LIFE_DAYS as f64))
}

fn entry_effective_weight(entry: &Entry, now_day: u32) -> f64 {
    match elapsed_days(entry.last_day, now_day) {
        Some(idle) if idle < EXPIRE_DAYS => effective_weight(entry.weight, idle),
        _ => 0.0,
    }
}

/// Deterministically evict the entry with the lowest effective (decayed)
/// weight at `now_day`, then oldest `last_day`, then lexicographically
/// smallest entry identifier.
fn evict_weakest_oldest(entries: &mut Vec<Entry>, now_day: u32) {
    if entries.is_empty() {
        return;
    }
    let mut victim = 0usize;
    for i in 1..entries.len() {
        let a = &entries[i];
        let b = &entries[victim];
        let a_eff = entry_effective_weight(a, now_day);
        let b_eff = entry_effective_weight(b, now_day);
        let ordering = a_eff
            .total_cmp(&b_eff)
            .then_with(|| a.last_day.cmp(&b.last_day))
            .then_with(|| a.id.cmp(&b.id));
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
    // Layout (56 bytes): group_id(16), id(16), target(1), weight(2),
    // last_day(4), reserved(17 zero bytes).
    out.extend_from_slice(&entry.group_id);
    out.extend_from_slice(&entry.id);
    out.push(entry.target);
    out.extend_from_slice(&entry.weight.to_le_bytes());
    out.extend_from_slice(&entry.last_day.to_le_bytes());
    out.extend_from_slice(&[0u8; ENTRY_LEN - ENTRY_RESERVED_START]);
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
    if raw[ENTRY_RESERVED_START..].iter().any(|&b| b != 0) {
        return Err(PersonalError::InvalidEntry {
            index,
            reason: "non-zero entry reserved bytes",
        });
    }
    Ok(Entry {
        group_id,
        id,
        target,
        weight,
        last_day,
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
        let expected: [u64; 32] = [
            0x726fdb47dd0e0e31,
            0x74f839c593dc67fd,
            0x0d6c8009d9a94f5a,
            0x85676696d7fb7e2d,
            0xcf2794e0277187b7,
            0x18765564cd99a68d,
            0xcbc9466e58fee3ce,
            0xab0200f58b01d137,
            0x93f5f5799a932462,
            0x9e0082df0ba9e4b0,
            0x7a5dbbc594ddb9f3,
            0xf4b32f46226bada7,
            0x751e8fbc860ee5fb,
            0x14ea5627c0843d90,
            0xf723ca908e7af2ee,
            0xa129ca6149be45e5,
            0x3f2acc7f57c29bdb,
            0x699ae9f52cbe4794,
            0x4bc1b3f0968dd39c,
            0xbb6dc91da77961bd,
            0xbed65cf21aa2ee98,
            0xd0f2cbb02e3b67c7,
            0x93536795e3a33e88,
            0xa80c038ccd5ccec8,
            0xb8ad50c6f649af94,
            0xbce192de8a85b8ea,
            0x17d835b85bbb15f3,
            0x2f2e6163076bcfad,
            0xde4daaaca71dc9a5,
            0xa6a2506687956571,
            0xad87a3535c49ef28,
            0x32d892fad841c342,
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

    fn forge_with_valid_tag(key: &PersonalKey, payload: &[u8]) -> Vec<u8> {
        let mut forged = payload.to_vec();
        let tag = compute_mac(key, payload);
        forged.extend_from_slice(&tag);
        forged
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
        let payload = good[..good.len() - MAC_LEN].to_vec();
        assert_eq!(compute_mac(&key, &payload), good[good.len() - MAC_LEN..]);

        // Header schema v3 fields: max_stamp=2, has_stamp=1, reserved=0, key tag at offset 24.
        assert_eq!(
            u32::from_le_bytes([payload[12], payload[13], payload[14], payload[15]]),
            2
        );
        assert_eq!(payload[16], 1);
        let cases: [(usize, u8, &str); 3] = [
            (HEADER_LEN + 33, 0, "weight out of range"),
            (HEADER_LEN + 32, 9, "unknown target tag"),
            (
                HEADER_LEN + ENTRY_RESERVED_START,
                1,
                "non-zero entry reserved bytes",
            ),
        ];
        for (offset, value, reason) in cases {
            let mut mutated = payload.clone();
            mutated[offset] = value;
            if offset == HEADER_LEN + 33 {
                // weight is u16 LE; zero both bytes
                mutated[offset + 1] = 0;
            }
            let forged = forge_with_valid_tag(&key, &mutated);
            assert_eq!(
                PersonalStore::decode(&key, &forged).unwrap_err(),
                PersonalError::InvalidEntry { index: 0, reason }
            );
        }

        // Header reserved bytes must be zero.
        let mut reserved = payload.clone();
        reserved[HEADER_RESERVED_START] = 1;
        let forged = forge_with_valid_tag(&key, &reserved);
        assert_eq!(
            PersonalStore::decode(&key, &forged).unwrap_err(),
            PersonalError::InvalidHeader("reserved field is non-zero")
        );
        // Invalid has_stamp flag.
        for bad_flag in [2u8, 255] {
            let mut mutated = payload.clone();
            mutated[16] = bad_flag;
            let forged = forge_with_valid_tag(&key, &mutated);
            assert_eq!(
                PersonalStore::decode(&key, &forged).unwrap_err(),
                PersonalError::InvalidHeader("invalid has_stamp flag")
            );
        }
        // has_stamp unset with non-zero max_stamp is non-canonical.
        let mut bad_max = payload.clone();
        bad_max[16] = 0;
        let forged = forge_with_valid_tag(&key, &bad_max);
        assert_eq!(
            PersonalStore::decode(&key, &forged).unwrap_err(),
            PersonalError::InvalidHeader("max_stamp must be zero when has_stamp is unset")
        );
        // Entries cannot exist without a global stamp mark.
        let mut no_stamp = payload.clone();
        no_stamp[16] = 0;
        no_stamp[12..16].fill(0);
        let forged = forge_with_valid_tag(&key, &no_stamp);
        assert_eq!(
            PersonalStore::decode(&key, &forged).unwrap_err(),
            PersonalError::InvalidHeader("entries require has_stamp")
        );
        // Tampering max_stamp without updating the tag is integrity failure
        // with a matching fingerprint.
        let mut bad_stamp = good.clone();
        bad_stamp[12] ^= 0x01;
        assert_eq!(
            PersonalStore::decode(&key, &bad_stamp).unwrap_err(),
            PersonalError::ChecksumMismatch
        );

        // Duplicate entry identifiers (valid tag and valid entry fields).
        let mut pair = PersonalStore::new(key.clone());
        let e1 = PersonalEvent {
            direction: Direction::ToRu,
            context: ContextBucket::En,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: 1,
            evidence: PersonalEvidence::CorrectedTo {
                typed_token: "ghbdtn",
                candidate_output: "привет",
            },
        };
        let e2 = PersonalEvent {
            direction: Direction::ToEn,
            context: ContextBucket::Ru,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: 2,
            evidence: PersonalEvidence::CorrectedTo {
                typed_token: "руддщ",
                candidate_output: "hello",
            },
        };
        assert!(matches!(
            pair.record(&e1, 0),
            RecordOutcome::Recorded { .. }
        ));
        assert!(matches!(
            pair.record(&e2, 0),
            RecordOutcome::Recorded { .. }
        ));
        let pair_bytes = pair.encode().unwrap();
        let mut dup_payload = pair_bytes[..pair_bytes.len() - MAC_LEN].to_vec();
        let first_entry = dup_payload[HEADER_LEN..HEADER_LEN + ENTRY_LEN].to_vec();
        dup_payload[HEADER_LEN + ENTRY_LEN..HEADER_LEN + 2 * ENTRY_LEN]
            .copy_from_slice(&first_entry);
        let forged = forge_with_valid_tag(&key, &dup_payload);
        assert_eq!(
            PersonalStore::decode(&key, &forged).unwrap_err(),
            PersonalError::DuplicateEntry { index: 1 }
        );

        // MAC-valid fingerprint mismatch is WrongKey.
        let mut bad_tag_payload = payload.clone();
        bad_tag_payload[HEADER_KEY_TAG_OFFSET] ^= 0x01;
        let forged = forge_with_valid_tag(&key, &bad_tag_payload);
        assert_eq!(
            PersonalStore::decode(&key, &forged).unwrap_err(),
            PersonalError::WrongKey
        );
        // A payload corruption with a matching fingerprint is integrity
        // failure (ChecksumMismatch), not WrongKey.
        let mut corrupt_payload = good.clone();
        corrupt_payload[HEADER_LEN + 33] ^= 0x01;
        assert_eq!(
            PersonalStore::decode(&key, &corrupt_payload).unwrap_err(),
            PersonalError::ChecksumMismatch
        );

        // Corrupt fingerprint byte with the correct key fails the tag and
        // mismatches the fingerprint => non-destructive WrongKey classification.
        let mut corrupt_tag = good.clone();
        corrupt_tag[HEADER_KEY_TAG_OFFSET] ^= 0x01;
        assert_eq!(
            PersonalStore::decode(&key, &corrupt_tag).unwrap_err(),
            PersonalError::WrongKey
        );

        // Wrong key on a valid file fails the tag and mismatches the
        // fingerprint => WrongKey (file remains usable by the rightful key).
        let other_key = PersonalKey::new([0x42; 16]);
        assert_eq!(
            PersonalStore::decode(&other_key, &good).unwrap_err(),
            PersonalError::WrongKey
        );
    }

    #[test]
    fn personal_load_or_recover_valid_tag_fingerprint_mismatch_is_wrong_key() {
        let key = test_key();
        let mut store = PersonalStore::new(key.clone());
        let ev = PersonalEvent {
            direction: Direction::ToRu,
            context: ContextBucket::En,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: 1,
            evidence: PersonalEvidence::CorrectedTo {
                typed_token: "ghbdtn",
                candidate_output: "привет",
            },
        };
        assert!(matches!(
            store.record(&ev, 0),
            RecordOutcome::Recorded { .. }
        ));
        let good = store.encode().unwrap();
        let mut payload = good[..good.len() - MAC_LEN].to_vec();
        payload[HEADER_KEY_TAG_OFFSET] ^= 0x01;
        let forged = forge_with_valid_tag(&key, &payload);
        assert_eq!(
            PersonalStore::decode(&key, &forged).unwrap_err(),
            PersonalError::WrongKey
        );

        let seq = TEMP_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "lng-personal-unit-wrongkey-{}-{}.bin",
            std::process::id(),
            seq
        ));
        let _ = fs::write(&path, &forged);
        let (loaded, status) = PersonalStore::load_or_recover(&key, &path);
        assert!(loaded.is_empty());
        assert!(matches!(status, LoadStatus::WrongKey));
        assert_eq!(fs::read(&path).unwrap(), forged);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn personal_global_high_water_survives_encode_decode() {
        let key = test_key();
        let mut store = PersonalStore::new(key.clone());
        assert_eq!(store.max_stamp(), None);
        let event = PersonalEvent {
            direction: Direction::ToRu,
            context: ContextBucket::En,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: 10,
            evidence: PersonalEvidence::CorrectedTo {
                typed_token: "ghbdtn",
                candidate_output: "привет",
            },
        };
        assert!(matches!(
            store.record(&event, 0),
            RecordOutcome::Recorded { weight: 1 }
        ));
        let mut ev2 = event;
        ev2.independent_stamp = 20;
        assert!(matches!(
            store.record(&ev2, 0),
            RecordOutcome::Recorded { weight: 2 }
        ));
        assert_eq!(store.max_stamp(), Some(20));
        let bytes = store.encode().unwrap();
        assert_eq!(
            u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            20
        );
        assert_eq!(bytes[16], 1);

        let (mut decoded, _) = PersonalStore::decode(&key, &bytes).unwrap();
        assert_eq!(decoded.max_stamp(), Some(20));
        // Replay of an old stamp is rejected even after decode.
        assert_eq!(
            decoded.record(&ev2, 0),
            RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
        );
        let mut ev3 = event;
        ev3.independent_stamp = 21;
        assert_eq!(
            decoded.record(&ev3, 0),
            RecordOutcome::Recorded { weight: 3 }
        );
        assert_eq!(decoded.max_stamp(), Some(21));

        // Authenticated header change of max_stamp (valid tag) is honored.
        let mut raised_payload = bytes[..bytes.len() - MAC_LEN].to_vec();
        raised_payload[12..16].copy_from_slice(&50u32.to_le_bytes());
        let raised = forge_with_valid_tag(&key, &raised_payload);
        let (mut raised_store, _) = PersonalStore::decode(&key, &raised).unwrap();
        assert_eq!(raised_store.max_stamp(), Some(50));
        assert_eq!(
            raised_store.record(&ev3, 0),
            RecordOutcome::Ignored(IgnoreReason::DuplicateStamp)
        );
    }

    #[test]
    fn personal_event_debug_is_redacted() {
        let evidence = PersonalEvidence::CorrectedTo {
            typed_token: "ZxqwyvSecret",
            candidate_output: "ПриветСекрет",
        };
        let evidence_dbg = format!("{evidence:?}");
        assert!(!evidence_dbg.contains("ZxqwyvSecret"));
        assert!(!evidence_dbg.contains("ПриветСекрет"));
        assert!(evidence_dbg.contains("typed_bytes"));
        assert!(evidence_dbg.contains("candidate_bytes"));

        let keep = PersonalEvidence::RevertedToTyped {
            typed_token: "KeepSecret",
        };
        let keep_dbg = format!("{keep:?}");
        assert!(!keep_dbg.contains("KeepSecret"));
        assert!(keep_dbg.contains("RevertedToTyped"));

        let event = PersonalEvent {
            direction: Direction::ToRu,
            context: ContextBucket::En,
            flags: EvidenceFlags::explicit_user_edit(),
            independent_stamp: 7,
            evidence,
        };
        let event_dbg = format!("{event:?}");
        assert!(!event_dbg.contains("ZxqwyvSecret"));
        assert!(!event_dbg.contains("ПриветСекрет"));
        assert!(event_dbg.contains("independent_stamp: 7"));
    }
}
