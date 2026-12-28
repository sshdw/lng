//! LNG v9 correction engine: hybrid frequency lexicons, character trigram
//! models, physical layout mapping, context and transliteration protection.

use crate::context::{self, ContextInfo};
use crate::decision::{self, Action, Decision, DecisionFeatures, Trigger};
use crate::guard;
use crate::kazakh;
use crate::layout::{self, Mapping};
use crate::personal::{KEEP_LOG10_CAP, PREFER_LOG10_CAP};
use crate::score::{self, Analysis};
use crate::tables;
use crate::translit;
use crate::typo;
use crate::{Direction, Lang};

// --- Tunable decision thresholds (log10 units unless noted) ---
const UNKNOWN_ALT_FLOOR: f64 = -7.4;
const COLLISION_TARGET_CTX: f64 = 0.30;
const COLLISION_FREQ_DEFICIT: f64 = 1.5;
/// Two-letter collisions with no sentence evidence may use a directional
/// session prior only when both readings are nearly tied in frequency and the
/// target is a low-frequency slang/abbreviation reading; dominant frequency
/// asymmetries and common words require actual sentence context.
const COLLISION_PRIOR_ONLY_MAX_FREQ_GAP: f64 = 1.0;
const LEN2_TARGET_CTX: f64 = 0.12;
const LEN2_NO_CTX_MARGIN: f64 = 3.0;
const LEN3_MARGIN: f64 = 1.5;
const LEN3_STRONG_MARGIN: f64 = 4.0;
const LEN3_CTX_MARGIN: f64 = 0.8;
const LEN3_CTX_SUPPORT: f64 = 0.55;
const KNOWN_MARGIN_4: f64 = 1.6;
const KNOWN_MARGIN_5: f64 = 1.2;
const KNOWN_MARGIN_6: f64 = 1.0;
const UNKNOWN_AVG_FLOOR: f64 = -1.9;
/// Strong Russian/English context allows a lower floor for ordinary lowercase
/// unknown targets of length >= 4 (rare words and product names such as
/// axolotl/duckdb/vmware/кедр) while Title/Upper remain stricter.
const UNKNOWN_LOWER_STRONG_AVG_FLOOR: f64 = -2.3;
/// A deeper floor is allowed only when the target trigram is clearly better
/// than the source (e.g. qemu: avg -2.89, diff +1.20).
const UNKNOWN_LOWER_DEEP_AVG_FLOOR: f64 = -2.9;
const UNKNOWN_DEEP_MIN_DIFF: f64 = 0.5;
const UNKNOWN_TITLE_AVG_FLOOR: f64 = -2.65;
const UNKNOWN_UPPER_AVG_FLOOR: f64 = -2.65;
/// Proper Title-case names may have a slightly worse trigram average than the
/// source token when target-language context is strong (e.g. Frnfe -> Актау).
const UNKNOWN_TITLE_DIFF_AVG_FLOOR: f64 = -2.15;
const UNKNOWN_TITLE_DIFF_MIN: f64 = -0.15;
const UNKNOWN_NEG_SUPPORT_PAD: f64 = 0.30;
/// Unknown source strings whose source-trigram average is more plausible than
/// this are treated as valid source-language words and are not rewritten by
/// the unknown-target fallback (keeps e.g. English/Russian valid words safe
/// while wrong-layout gibberish has much lower averages).
const UNKNOWN_SRC_AVG_CEIL: f64 = -1.85;
/// All-caps conversions into known exact targets require the target to be a
/// reasonably common word; rare slang/acronym entries stay protected.
const ALLCAPS_COMMON_TARGET_SCORE: f64 = -5.0;
const ALLCAPS_SHORT_TOEN_TARGET_SCORE: f64 = -4.5;
const ALLCAPS_LONG_COMMON_TARGET_SCORE: f64 = -6.5;
const COLLISION_STRONG_TARGET_CTX: f64 = 0.65;
const COLLISION_STRONG_MIN_CONFIDENCE: f32 = 0.3;
/// Common source words (collisions) are protected from being flipped into
/// rarer/acronym-like targets.
const COLLISION_COMMON_SOURCE_SCORE: f64 = -4.5;
const UNKNOWN_NEED_AVG_3: f64 = 0.30;
const UNKNOWN_NEED_AVG_4: f64 = 0.32;
const UNKNOWN_NEED_AVG_5: f64 = 0.22;
const UNKNOWN_NEED_AVG_6: f64 = 0.16;
/// Strong current target-language evidence required before typo search.
const TYPO_MIN_CURRENT_CONF: f32 = 0.5;
const TYPO_MIN_CURRENT_SUPPORT: f64 = 0.55;
const TYPO_MIN_GAIN_OVER_LITERAL: f64 = 0.60;
const TYPO_MAX_SRC_AVG: f64 = -2.2;
const TYPO_IMPOSSIBLE_LOCAL_STEP: f64 = -4.0;
const PLAUSIBLE_TYPO_MIN_TARGET_SCORE: f64 = -4.4;
/// Plausible transposition/substitution repairs are considered only when the
/// literal mapped form is less word-like than this trigram average.
const PLAUSIBLE_TYPO_LITERAL_AVG_FLOOR: f64 = -1.5;
/// Punctuation-key insertion repairs without an impossible local trigram or
/// stretched form need a very strong gain over the literal rare word.
const PUNCT_TYPO_INSERTION_MIN_GAIN: f64 = 6.0;
/// Short two-letter mappings require an exact lexicon target above a
/// calibrated commonness floor and a Russian-valid word initial.
const SHORT_TARGET_MIN_SCORE: f64 = -6.3;
/// Low-frequency short slang targets from unknown Latin sources require an
/// explicit casual/social address cue and no technical cue in the sentence.
const SHORT_SLANG_TARGET_FLOOR: f64 = -4.0;
/// Short tokens whose target trigram average is below this look like
/// abbreviation/slang collisions rather than ordinary prose words.
const SHORT_SLANG_TRIGRAM_FLOOR: f64 = -1.6;
/// Common known source words need stronger target support before flipping.
const COMMON_KNOWN_SOURCE_FLOOR: f64 = -5.8;
/// Common known source words should not flip to low-frequency targets without
/// an explicit casual/social address cue.
const COMMON_SOURCE_TARGET_FLOOR: f64 = -5.2;
/// Short punctuation-key exact targets are no longer gated by a blind -5.0
/// floor: strong current target-language context lowers the calibrated floor
/// slightly while still protecting very rare/backtick forms and wrappers.
const PUNCT_SHORT_STRONG_FLOOR: f64 = -5.8;
/// Layout-only certainty for an unknown target when there is no strong
/// context: source is implausible, target is plausible, and improvement is
/// clear enough to emit the literal physical conversion.
const LAYOUT_ALONE_ALT_AVG: f64 = -2.3;
const LAYOUT_ALONE_SRC_AVG: f64 = -3.0;
const LAYOUT_ALONE_DIFF: f64 = 1.4;
/// Personalization is layered after every hard guard. A negative (Keep) delta
/// may suppress a marginal conversion only when the adjusted whole-word
/// margin falls below this defensible floor; clear high-margin conversions
/// remain untouched.
const PERSONAL_KEEP_MIN_MARGIN: f64 = 1.5;

/// Mode used by the engine to consult optional active personalization bias.
/// Legacy entry points use `Disabled` so they never invoke a callback and keep
/// their original arithmetic byte-for-byte.
#[derive(Clone, Copy)]
enum PersonalMode<'a> {
    Disabled,
    Bias(&'a dyn Fn(&str) -> Option<f64>),
}

impl PersonalMode<'_> {
    fn is_disabled(self) -> bool {
        matches!(self, Self::Disabled)
    }

    fn clamp_delta(raw: Option<f64>) -> f64 {
        match raw {
            Some(delta) if delta.is_finite() => {
                delta.clamp(KEEP_LOG10_CAP, PREFER_LOG10_CAP)
            }
            _ => 0.0,
        }
    }

    fn delta(self, candidate: &str) -> f64 {
        match self {
            Self::Disabled => 0.0,
            Self::Bias(bias) => Self::clamp_delta(bias(candidate)),
        }
    }
}

/// Ask personalization about a mapping's proposed output. The common
/// suffix-free case borrows the already-built cased target, so a callback
/// returning `None` performs no extra output allocation.
fn personal_candidate_delta(personal: PersonalMode<'_>, m: &Mapping) -> f64 {
    match personal {
        PersonalMode::Disabled => 0.0,
        PersonalMode::Bias(bias) => {
            if m.suffix.is_empty() {
                PersonalMode::clamp_delta(bias(&m.cased_alt))
            } else {
                let candidate = m.cased_alt.clone() + &m.suffix;
                PersonalMode::clamp_delta(bias(&candidate))
            }
        }
    }
}

/// Records whether a negative personal bias suppressed an otherwise accepted
/// marginal candidate so the final Keep decision can explain the influence.
#[derive(Default)]
struct PersonalTrace {
    suppressed: Option<f64>,
}

impl PersonalTrace {
    fn suppress(&mut self, delta: f64) {
        if delta < 0.0 {
            self.suppressed = Some(match self.suppressed {
                Some(current) => current.min(delta),
                None => delta,
            });
        }
    }
}
fn has_structural_punct(raw: &str) -> bool {
    let chars: Vec<char> = raw.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if matches!(c, '/' | '\\' | '@' | '_') {
            return true;
        }
        // Internal colon is URL/key-value-like; a leading colon is the
        // uppercase Ж key and remains eligible for fuzzy validation.
        if c == ':' && i > 0 && i + 1 < chars.len() {
            return true;
        }
        if c == '.' && i + 1 < chars.len() {
            return true;
        }
    }
    false
}

/// If the raw core starts/ends with punctuation-key characters, mapping them
/// into letters must not turn a known target word into a different pseudo-word
/// (e.g. "'ghbdtn" -> "эпривет", "ghbdtn;" -> "приветж").
fn boundary_key_corrupts_known_word(raw: &str, alt: &str, lang: Lang) -> bool {
    let rc: Vec<char> = raw.chars().collect();
    let ac: Vec<char> = alt.chars().collect();
    if rc.len() != ac.len() {
        return false;
    }
    let mut lo = 0usize;
    let mut hi = rc.len();
    while lo < hi && !rc[lo].is_alphabetic() {
        lo += 1;
    }
    while hi > lo && !rc[hi - 1].is_alphabetic() {
        hi -= 1;
    }
    if (lo == 0 && hi == rc.len()) || lo >= hi {
        return false;
    }
    let stripped: String = ac[lo..hi].iter().collect();
    score::analyze(lang, &stripped).exact
}

fn punct_key_has_boundary_key(raw: &str) -> bool {
    raw.chars().next().is_some_and(|c| !c.is_alphabetic())
        || raw.chars().last().is_some_and(|c| !c.is_alphabetic())
}

/// A leading/trailing wrapper punctuation key (quote/bracket/etc.) may wrap
/// an otherwise known word: e.g. `"[jhjij` strips the quote wrapper to leave
/// `[jhjij` -> `хорошо` (exact known word). In that case abstain instead of
/// mapping the wrapper to a letter.
fn wrapper_strips_to_known_word(raw: &str, dir: Direction) -> bool {
    let rc: Vec<char> = raw.chars().collect();
    if rc.is_empty() {
        return false;
    }
    let mut lo = 0usize;
    while lo < rc.len() && !rc[lo].is_alphabetic() {
        lo += 1;
    }
    for k in 1..=lo {
        let rest: String = rc[k..].iter().collect();
        if rest.chars().filter(|c| c.is_alphabetic()).count() >= 2 {
            if let Some(m) = layout::map_core(&rest, dir) {
                if score::analyze(dir.target(), &m.alt).exact {
                    return true;
                }
            }
        }
    }
    let mut hi = rc.len();
    while hi > 0 && !rc[hi - 1].is_alphabetic() {
        hi -= 1;
    }
    let trailing = rc.len().saturating_sub(hi);
    for k in 1..=trailing {
        let rest: String = rc[..rc.len() - k].iter().collect();
        if rest.chars().filter(|c| c.is_alphabetic()).count() >= 2 {
            if let Some(m) = layout::map_core(&rest, dir) {
                if score::analyze(dir.target(), &m.alt).exact {
                    return true;
                }
            }
        }
    }
    false
}

/// Structural wrapper corruption shared by unknown and normalized
/// punctuation-key targets: quote/apostrophe/backtick leading keys, adjacent
/// punctuation keys, or a wrapper that strips to a known word.
fn punct_key_wrapper_corrupted(raw: &str, dir: Direction) -> bool {
    let rc: Vec<char> = raw.chars().collect();
    if rc.is_empty() {
        return true;
    }
    if matches!(rc[0], '\'' | '`') {
        return true;
    }
    if rc
        .windows(2)
        .any(|w| !w[0].is_alphabetic() && !w[1].is_alphabetic())
    {
        return true;
    }
    wrapper_strips_to_known_word(raw, dir)
}

/// Strict allowance for an unknown/normalized target from a punctuation-key
/// token: no structural dot/path shape, a boundary punctuation key, plausible
/// source reading, complete plausible target word (min length 4, valid
/// boundaries, strict local/boundary trigram floors), and no wrapper around a
/// known word.
fn punct_key_unknown_allowed(
    m: &Mapping,
    dir: Direction,
    raw: &Analysis,
    raw_steps: usize,
    alt: &Analysis,
) -> bool {
    if has_structural_punct(&m.raw) {
        return false;
    }
    let rc: Vec<char> = m.raw.chars().collect();
    if rc.is_empty() {
        return false;
    }
    // Quote/apostrophe/backtick-leading wrappers and adjacent punctuation
    // keys are not valid unknown words (e.g. "'gjcnb;tybt", "[[jhjij",
    // "hf,,jnf").
    let first = rc[0];
    if matches!(first, '\'' | '`') {
        return false;
    }
    if rc
        .windows(2)
        .any(|w| !w[0].is_alphabetic() && !w[1].is_alphabetic())
    {
        return false;
    }
    // Unknown targets require a genuine boundary punctuation key in the core;
    // a trailing suffix alone must not rescue an internal-key core.
    if !punct_key_has_boundary_key(&m.raw) {
        return false;
    }
    if !first.is_alphabetic() {
        // A leading punctuation key is an unusual word start: require a full
        // target length and reject a repeated leading key inside the core
        // (e.g. "[vty", "[hf,j", ";fyf;jpty").
        if m.len < 6 {
            return false;
        }
        if rc.iter().skip(1).any(|&c| c == first) {
            return false;
        }
    }
    if m.len < 4 || m.alt.ends_with('ъ') {
        return false;
    }
    // A trailing period/comma key that is itself the only sentence suffix must
    // not be appended as an extra ю/б to a word that already contains internal
    // punctuation keys (avoids "pf[hjvfkf." -> "захромалаю"); genuine suffix
    // splits are handled by the candidate's non-empty suffix.
    if m.suffix.is_empty()
        && (m.raw.ends_with('.') || m.raw.ends_with(','))
        && rc[..rc.len() - 1].iter().any(|c| !c.is_alphabetic())
    {
        return false;
    }
    if wrapper_strips_to_known_word(&m.raw, dir) {
        return false;
    }
    let Some(raw_model) = raw.model else {
        return false;
    };
    let raw_avg = raw_model / raw_steps.max(1) as f64;
    if raw_avg > UNKNOWN_SRC_AVG_CEIL {
        return false;
    }
    let Some(alt_model) = alt.model else {
        return false;
    };
    let alt_avg = alt_model / (m.len as f64 + 1.0);
    if alt_avg < -2.2 || alt_avg - raw_avg < 0.7 {
        return false;
    }
    if boundary_key_corrupts_known_word(&m.raw, &m.alt, dir.target()) {
        return false;
    }
    let tri = tables::trigram(dir.target());
    if !tri.min_step_logp(&m.alt).is_some_and(|v| v >= -4.2) {
        return false;
    }
    tri.min_boundary_step_logp(&m.alt)
        .is_some_and(|v| v >= -3.8)
}

pub(crate) fn current_evidence_support(info: &ContextInfo, dir: Direction) -> f64 {
    if info.current_words && info.current_confidence > 0.0001 {
        f64::from(info.current_bias) * 0.82 * dir.sign()
    } else {
        0.0
    }
}

impl Direction {
    pub fn source(self) -> Lang {
        match self {
            Direction::ToRu => Lang::En,
            Direction::ToEn => Lang::Ru,
        }
    }
    pub fn target(self) -> Lang {
        match self {
            Direction::ToRu => Lang::Ru,
            Direction::ToEn => Lang::En,
        }
    }
    fn sign(self) -> f64 {
        match self {
            Direction::ToRu => 1.0,
            Direction::ToEn => -1.0,
        }
    }
}

/// Small, temporary typing-session prior. It holds one decaying number, never
/// text. Updated after each completed word using the document context.
#[derive(Clone, Copy, Debug, Default)]
pub struct Session {
    prior: f32,
}

impl Session {
    pub fn prior(&self) -> f32 {
        self.prior
    }

    /// Observe the document text up to and including the just-finished word.
    pub fn observe(&mut self, context_before: &str, output_token: &str) {
        // Only the tail matters for context estimation.
        let start = context_before
            .char_indices()
            .rev()
            .nth(200)
            .map(|(i, _)| i)
            .unwrap_or(0);
        let mut text = String::with_capacity(context_before.len() - start + output_token.len() + 2);
        text.push_str(&context_before[start..]);
        text.push_str(output_token);
        text.push(' ');
        let (bias, confidence) = context::session_language(&text);
        if confidence > 0.2 {
            self.prior = (self.prior * 0.55 + bias * 0.45).clamp(-1.0, 1.0);
        } else {
            self.prior *= 0.9;
        }
    }
}

pub fn effective_support(info: &ContextInfo, session_prior: f32, dir: Direction) -> f64 {
    let blended = if info.confidence < 0.25 {
        f64::from(session_prior) * 0.85
    } else {
        f64::from(info.bias) * 0.82 + f64::from(session_prior) * 0.18
    };
    blended * dir.sign()
}

#[derive(Clone)]
struct Accepted {
    output: String,
    rank: (u8, u8, i64, i64, i64),
    reason: &'static str,
    confidence: f32,
    features: DecisionFeatures,
}

fn margin_bucket(margin: f64) -> i64 {
    (margin * 100.0) as i64
}

fn has_long_run(word: &str) -> bool {
    let mut last = None;
    let mut run = 0;
    for c in word.chars() {
        run = if last == Some(c) { run + 1 } else { 1 };
        if run >= 3 { return true; }
        last = Some(c);
    }
    false
}

fn valid_word_initial(lang: Lang, word: &str) -> bool {
    let Some(first) = word.chars().next() else {
        return false;
    };
    match lang {
        Lang::Ru => !matches!(first, 'ь' | 'ы' | 'ъ'),
        Lang::En => first.is_ascii_alphabetic(),
    }
}

/// A punctuation-key typo candidate can be considered only for a compact
/// word-like key shape: no path/URL/identifier punctuation, no wrappers, no
/// adjacent non-letter keys, no sentence-trailing dot/comma.
fn punct_key_typo_shape_ok(m: &Mapping, dir: Direction) -> bool {
    if !m.punct_keys {
        return true;
    }
    let rc: Vec<char> = m.raw.chars().collect();
    if rc.len() < 4 {
        return false;
    }
    if matches!(rc[0], '\'' | '`' | '"' | '.') || matches!(rc.last(), Some('.') | Some(',')) {
        return false;
    }
    if rc
        .windows(2)
        .any(|w| !w[0].is_alphabetic() && !w[1].is_alphabetic())
    {
        return false;
    }
    if m
        .raw
        .chars()
        .any(|c| matches!(c, '/' | '\\' | '@' | '_' | ':' | '\'' | '`' | '"'))
    {
        return false;
    }
    !punct_key_wrapper_corrupted(&m.raw, dir)
}

pub(crate) fn apply_candidate_case(candidate: &str, m: &Mapping) -> String {
    match m.case {
        layout::CaseMode::CapsPrefix => {
            let upper_prefix = m
                .cased_alt
                .chars()
                .take_while(|c| c.is_uppercase())
                .count();
            candidate
                .chars()
                .enumerate()
                .map(|(i, c)| {
                    if i < upper_prefix {
                        c.to_uppercase().collect::<String>()
                    } else {
                        c.to_string()
                    }
                })
                .collect()
        }
        case => layout::apply_case(candidate, case),
    }
}

fn decision_features(
    dir: Direction,
    n: usize,
    info: &ContextInfo,
    support: f64,
    current_support: f64,
    margin: f64,
    typo_corrected: bool,
    personal_bias: f64,
) -> DecisionFeatures {
    DecisionFeatures {
        support: support as f32,
        current_support: current_support as f32,
        previous_sentence_fallback: info.sentence_reset && !info.current_words,
        margin: margin as f32,
        typo_corrected,
        length: n,
        source: dir.source(),
        target: dir.target(),
        personal_bias_applied: personal_bias as f32,
    }
}

#[allow(clippy::too_many_arguments)]
fn accepted(
    output: String,
    rank: (u8, u8, i64, i64, i64),
    reason: &'static str,
    dir: Direction,
    n: usize,
    info: &ContextInfo,
    support: f64,
    current_support: f64,
    margin: f64,
    typo_corrected: bool,
    personal_bias: f64,
) -> Accepted {
    Accepted {
        output,
        rank,
        reason,
        confidence: decision::replace_confidence_biased(
            support,
            current_support,
            margin,
            typo_corrected,
            personal_bias,
        ),
        features: decision_features(
            dir,
            n,
            info,
            support,
            current_support,
            margin,
            typo_corrected,
            personal_bias,
        ),
    }
}

/// Bounded DL1 typo correction layered after physical layout mapping. Only
/// strong current target-language evidence plus a clear gain over the literal
/// mapped reading can replace an unknown (or merely stretched) literal form.
#[allow(clippy::too_many_arguments)]
fn maybe_typo(
    pool: &mut typo::HitPool,
    m: &Mapping,
    dir: Direction,
    raw: &Analysis,
    alt: &Analysis,
    info: &ContextInfo,
    support: f64,
    current_support: f64,
) -> Option<Accepted> {
    if raw.known || (alt.known && alt.exact) {
        return None;
    }
    if m.punct_keys && !m.suffix.is_empty() {
        return None;
    }
    if m.punct_keys && !punct_key_typo_shape_ok(m, dir) {
        return None;
    }
    if !info.current_words
        || info.current_confidence < TYPO_MIN_CURRENT_CONF
        || current_support < TYPO_MIN_CURRENT_SUPPORT
    {
        return None;
    }
    if has_long_run(&m.raw) || has_long_run(&m.alt) {
        return None;
    }
    if alt.unscorable {
        return None;
    }
    if !alt.known && typo::is_truncated_prefix(dir.target(), &m.alt) {
        return None;
    }
    // Typo correction requires positive evidence of a typo: a normalized
    // stretched literal, an impossible local trigram, an omitted-letter
    // (insertion) candidate, or a plausible transposition/substitution to a
    // common lowercase target that uniquely dominates the literal reading.
    // This avoids "fixing" valid rare words, names or slang.
    let candidate = pool.context(dir.target(), &m.alt)?;
    let src_len = if m.punct_keys {
        m.raw.chars().filter(|c| c.is_alphabetic()).count()
    } else {
        m.raw.chars().count()
    };
    let raw_avg = raw
        .model
        .map(|model| model / (src_len as f64 + 1.0))
        .unwrap_or_else(|| if m.punct_keys { -5.0 } else { 0.0 });
    if raw_avg > TYPO_MAX_SRC_AVG {
        return None;
    }
    let gain = candidate.lex_score - alt.score;
    let local_floor = tables::trigram(dir.target())
        .min_step_logp(&m.alt)
        .unwrap_or(0.0);
    let literal_avg = alt
        .model
        .map(|model| model / (m.alt.chars().count() as f64 + 1.0))
        .unwrap_or(0.0);
    if !alt.normalized && candidate.op == typo::TypoOp::Insertion && m.punct_keys {
        // Punctuation-key insertion can accidentally turn a valid rare
        // inflection ("межу") into a common word ("между"). Require either
        // impossible local trigram evidence or a very large frequency gain.
        let nonword_evidence = local_floor <= TYPO_IMPOSSIBLE_LOCAL_STEP;
        let strong_gain = gain >= PUNCT_TYPO_INSERTION_MIN_GAIN;
        if !(nonword_evidence || strong_gain) {
            return None;
        }
    }
    if !alt.normalized && candidate.op != typo::TypoOp::Insertion {
        let plausible_op = matches!(
            candidate.op,
            typo::TypoOp::Transposition | typo::TypoOp::Substitution
        ) && m.case == layout::CaseMode::Lower
            && candidate.lex_score >= PLAUSIBLE_TYPO_MIN_TARGET_SCORE
            && literal_avg < PLAUSIBLE_TYPO_LITERAL_AVG_FLOOR;
        if local_floor > TYPO_IMPOSSIBLE_LOCAL_STEP && !plausible_op {
            return None;
        }
    }
    if gain < TYPO_MIN_GAIN_OVER_LITERAL {
        return None;
    }
    let output = apply_candidate_case(&candidate.word, m) + &m.suffix;
    let suffix_chars = m.suffix.chars().count();
    let suffix_class =
        u8::from(!(suffix_chars >= 2 && m.suffix.chars().any(|c| matches!(c, '.' | ','))));
    let rank = (
        4,
        suffix_class,
        (candidate.lex_score * 100.0) as i64,
        -(suffix_chars as i64),
        margin_bucket(gain),
    );
    Some(accepted(
        output,
        rank,
        candidate.op.reason(),
        dir,
        m.len,
        info,
        support,
        current_support,
        gain,
        true,
        0.0,
    ))
}

/// Analyze the source reading of a mapping. For punctuation-key forms the
/// literal source string is not scorable by the letter model, so the best
/// source-side competitor is a word with trailing punctuation restored, or the
/// remaining letters treated as an unknown word (never as a lexicon hit via
/// accidental collapsing, e.g. "k.,k." must not protect slang "kk").
fn source_analysis(raw: &str, lang: Lang, punct_keys: bool) -> (Analysis, usize) {
    if !punct_keys {
        let n = raw.chars().count();
        return (score::analyze(lang, raw), n + 1);
    }
    if let Some(last) = raw.chars().last() {
        if matches!(last, '.' | ',') {
            let cut = raw.len() - last.len_utf8();
            let rest = &raw[..cut];
            if !rest.is_empty() && rest.chars().all(|c| c.is_alphabetic()) {
                let n = rest.chars().count();
                return (score::analyze(lang, rest), n + 1);
            }
        }
    }
    let letters: String = raw.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        let n = raw.chars().count();
        return (score::analyze(lang, raw), n + 1);
    }
    let mut a = score::analyze(lang, &letters);
    if a.known {
        let model = a.model;
        a.known = false;
        a.exact = false;
        a.normalized = false;
        a.score = match model {
            Some(m) => m - score::UNKNOWN_PENALTY,
            None => score::UNSCORABLE,
        };
    }
    let n = letters.chars().count();
    (a, n + 1)
}

fn analyze_target(lang: Lang, word: &str) -> Analysis {
    let mut alt = score::analyze(lang, word);
    // Possessive/contraction forms of unknown names ("Trang's") are valid
    // English patterns; score their letters when the apostrophe leaves the
    // trigram model unscorable.
    if !alt.known && alt.model.is_none() && word.contains('\'') {
        let letters: String = word.chars().filter(|c| *c != '\'').collect();
        if !letters.is_empty() {
            if let Some(model) = tables::trigram(lang).score(&letters) {
                alt.model = Some(model);
                alt.score = model - score::UNKNOWN_PENALTY;
                alt.unscorable = false;
            }
        }
    }
    alt
}

/// True when the source reading looks like intentional Latin transliteration
/// of Russian. Also check the letters before a trailing `.`/`,` key so an
/// unknown key-letter extension cannot bypass protection for the base token.
fn translit_blocked(m: &Mapping, dir: Direction) -> bool {
    if dir != Direction::ToRu {
        return false;
    }
    if translit::is_russian_transliteration(&m.raw) {
        return true;
    }
    if let Some(prefix) = m.raw.strip_suffix('.').or_else(|| m.raw.strip_suffix(',')) {
        if !prefix.is_empty() && translit::is_russian_transliteration(prefix) {
            return true;
        }
    }
    false
}

/// Apply bounded personalization to a typo candidate that already passed
/// every hard typo/safety guard. Negative (Keep) bias can suppress only a
/// marginal typo gain; positive (Prefer) bias adjusts bounded confidence and
/// the final rank margin component.
fn personalize_typo(
    mut typo: Accepted,
    personal: PersonalMode<'_>,
    trace: &mut PersonalTrace,
) -> Option<Accepted> {
    if personal.is_disabled() {
        return Some(typo);
    }
    let delta = personal.delta(&typo.output);
    if delta == 0.0 {
        return Some(typo);
    }
    let margin = f64::from(typo.features.margin);
    if delta < 0.0 {
        if margin + delta < PERSONAL_KEEP_MIN_MARGIN {
            trace.suppress(delta);
            return None;
        }
        // Clear typo gain: negative Keep has no effect on an unmarginal edit.
        return Some(typo);
    }
    typo.features.personal_bias_applied = delta as f32;
    typo.confidence = decision::replace_confidence_biased(
        f64::from(typo.features.support),
        f64::from(typo.features.current_support),
        margin,
        true,
        delta,
    );
    typo.rank.4 = margin_bucket(margin + delta);
    Some(typo)
}

use crate::tables::roles;

// A closed, physical grammar. Neither score::analyze nor the lexicon sees these as words.
fn grammar_pair(m: &Mapping, dir: Direction) -> bool {
    if m.len != 1 || m.punct_keys {
        return false;
    }
    match dir {
        Direction::ToEn => {
            m.suffix.is_empty()
                && matches!((m.raw.as_str(), m.alt.as_str()), ("ф", "a") | ("ш", "i"))
        }
        Direction::ToRu => matches!(
            (m.raw.as_str(), m.alt.as_str()),
            ("d", "в")
                | ("r", "к")
                | ("c", "с")
                | ("e", "у")
                | ("f", "а")
                | ("b", "и")
                | ("j", "о")
                | ("z", "я")
        ),
    }
}

fn adjacent_equal(s: &str) -> bool {
    s.chars().zip(s.chars().skip(1)).any(|(a, b)| a == b)
}

// A nonexact reading may not gain ordinary authority from a protected
// canonical word simply because the stretched bytes are absent from the veto.
fn forbidden_normalization(word: &str) -> bool {
    adjacent_equal(word)
        && [3, 2].into_iter().any(|run| {
            let base = score::collapse_runs(word, run);
            base != word && roles::forbidden_word(&base)
        })
}

fn denied_base(lang: Lang, w: &str) -> bool {
    if roles::denied(lang, w) {
        return true;
    }
    if adjacent_equal(w) {
        for run in [3, 2] {
            let s = score::collapse_runs(w, run);
            if s != w && roles::denied(lang, &s) {
                return true;
            }
        }
    }
    false
}

// A non-lexical long-run layout may proceed only when one excess physical keystroke
// inside a repeated run has an exact ordinary base. Never emit that canonical base.
fn single_excess(lang: Lang, word: &str) -> bool {
    let mut found = false;
    let mut run = 0;
    let mut prev = None;
    for (i, c) in word.char_indices() {
        run = if prev == Some(c) { run + 1 } else { 1 };
        prev = Some(c);
        if run == 3 {
            let mut s = String::from(&word[..i]);
            s.push_str(&word[i + c.len_utf8()..]);
            if roles::denied(lang, &s) || roles::forbidden_word(&s) {
                return false;
            }
            if tables::lexicon(lang).lookup(&s).is_some() {
                if found {
                    return false;
                }
                found = true;
            }
        }
    }
    found
}

fn grammar_decide(
    m: &Mapping,
    dir: Direction,
    info: &ContextInfo,
    prior: f32,
    personal: PersonalMode<'_>,
    trace: &mut PersonalTrace,
    observation: Option<&mut BurstEvidence>,
    margin: f64,
) -> Option<Accepted> {
    if !grammar_pair(m, dir) || refinement_context_blocked(info) || !prior.is_finite() {
        return None;
    }
    let cur = current_evidence_support(info, dir);
    let support = effective_support(info, prior, dir);
    if !(cur.is_finite() && support.is_finite()) {
        return None;
    }
    let allowed = match dir {
        Direction::ToRu => {
            info.current_words && cur >= COLLISION_TARGET_CTX
                || !info.current_words && info.confidence >= 0.2 && info.bias >= 0.35
        }
        Direction::ToEn => {
            cur >= -0.55
                && (info.current_words
                    || info.confidence < 0.25
                    || f64::from(info.bias) * dir.sign() * 0.82 >= -0.2)
        }
    };
    if !allowed {
        if dir == Direction::ToRu
            && cur >= 0.0
            && support >= 0.0
            && (info.current_words
                || info.confidence <= 0.0001
                || f64::from(info.bias) * dir.sign() >= 0.0)
            && m.case == layout::CaseMode::Lower
            && m.suffix.is_empty()
            && personal.is_disabled()
        {
            if let Some(out) = observation {
                *out = BurstEvidence::Await(0);
            }
        }
        return None;
    }
    let delta = personal_candidate_delta(personal, m);
    if delta < 0.0 && margin + delta < PERSONAL_KEEP_MIN_MARGIN {
        trace.suppress(delta);
        return None;
    }
    Some(accepted(
        m.cased_alt.clone() + &m.suffix,
        (
            4,
            1,
            0,
            -(m.suffix.chars().count() as i64),
            margin_bucket(margin),
        ),
        "layout_grammar",
        dir,
        1,
        info,
        support,
        cur,
        margin,
        false,
        0.0,
    ))
}

// Numeric evidence can issue a pending receipt, never an edit by itself. For a denied
// operand only a separate, current-sentence exact-pair permission can return a literal.
#[allow(clippy::too_many_arguments)]
fn collision_roles(
    m: &Mapping,
    dir: Direction,
    info: &ContextInfo,
    prior: f32,
    personal: PersonalMode<'_>,
    observation: Option<&mut BurstEvidence>,
) -> Option<Accepted> {
    if m.case != layout::CaseMode::Lower
        || m.punct_keys
        || !m.suffix.is_empty()
        || m.len < 2
        || !personal.is_disabled()
        || refinement_context_blocked(info)
        || !prior.is_finite()
        || !m.raw.chars().all(char::is_alphabetic)
        || !m.alt.chars().all(char::is_alphabetic)
        || translit_blocked(m, dir)
        || roles::forbidden_word(&m.raw)
        || roles::forbidden_word(&m.alt)
        || roles::command(&m.raw)
        || roles::command(&m.alt)
        || guard::looks_like_technical_abbreviation(&m.raw)
        || guard::looks_like_technical_abbreviation(&m.alt)
    {
        return None;
    }
    let source = roles::evidence(dir.source(), &m.raw)?;
    let target = roles::evidence(dir.target(), &m.alt)?;
    if !source.empirical || !target.empirical || target.denied & !6 != 0 || source.denied & !6 != 0
    {
        return None;
    }
    let s = source.logp();
    let t = target.logp();
    let margin = t - s;
    let cur = current_evidence_support(info, dir);
    let support = effective_support(info, prior, dir);
    if !(cur.is_finite() && support.is_finite()) {
        return None;
    }
    if m.len == 2
        && (!valid_word_initial(dir.target(), &m.alt)
            || t < SHORT_TARGET_MIN_SCORE
            || s >= COMMON_KNOWN_SOURCE_FLOOR
                && t < COMMON_SOURCE_TARGET_FLOOR
                && t < s
                && !info.casual_address_cue)
    {
        return None;
    }
    if info.current_words
        && info.current_confidence >= COLLISION_STRONG_MIN_CONFIDENCE
        && cur >= COLLISION_STRONG_TARGET_CTX
    {
        roles::paired(dir.source(), &m.raw, dir.target(), &m.alt)?;
        return Some(accepted(
            m.cased_alt.clone(),
            (4, 1, (t * 100.0) as i64, 0, margin_bucket(margin)),
            "layout_context_collision",
            dir,
            m.len,
            info,
            support,
            cur,
            margin,
            false,
            0.0,
        ));
    }
    // No denied destination may be retro-released merely from a right-hand score;
    // only ordinary empirical T participates here. The terminal must independently qualify.
    if target.denied != 0
        || support < 0.0
        || cur < 0.0
        || margin <= 0.0
        || (!info.current_words
            && info.confidence > 0.0001
            && f64::from(info.bias) * dir.sign() < 0.0)
        || dir == Direction::ToEn
            && (m.len <= 3 && s >= COLLISION_COMMON_SOURCE_SCORE || m.len <= 2 && t < -4.5)
        || support >= COLLISION_TARGET_CTX
            && (info.current_words
                || info.confidence > 0.0001
                || m.len != 2
                || margin.abs() <= COLLISION_PRIOR_ONLY_MAX_FREQ_GAP
                    && t <= COMMON_SOURCE_TARGET_FLOOR)
    {
        return None;
    }
    if let Some(out) = observation {
        if let Some(g) = target.q.checked_sub(source.q).filter(|&g| g > 0) {
            *out = BurstEvidence::Await(g);
        }
    }
    None
}

fn refinement_context_blocked(info: &ContextInfo) -> bool {
    info.technical_domain_cue
        || info.sentence_technical_cue
        || info.command_argument
        || info.code_or_shell_context
        || info.open_quote_boundary
}

#[allow(clippy::too_many_arguments)]
fn evaluate(
    pool: &mut typo::HitPool,
    m: &Mapping,
    dir: Direction,
    info: &ContextInfo,
    session_prior: f32,
    tech_cue: bool,
    personal: PersonalMode<'_>,
    trace: &mut PersonalTrace,
    observation: Option<&mut BurstEvidence>,
) -> Option<Accepted> {
    let (raw, raw_steps): (Analysis, usize) = source_analysis(&m.raw, dir.source(), m.punct_keys);
    let alt = analyze_target(dir.target(), &m.alt);
    let n = m.len;
    let support = effective_support(info, session_prior, dir);
    let current_support = current_evidence_support(info, dir);
    let margin = alt.score - raw.score;
    #[cfg(feature = "wp4-trace")]
    crate::wp4_trace::literal(m, &raw, &alt, support, current_support);
    if n == 1 {
        return grammar_decide(m,dir,info,session_prior,personal,trace,observation,margin);
    }
    if roles::hard_word(&m.alt)
        || (!alt.exact && forbidden_normalization(&m.alt))
        || (!raw.exact && forbidden_normalization(&m.raw))
    {
        return None;
    }
    let shared_target = kazakh::is_protected_word(&m.alt);
    if shared_target
        && (dir != Direction::ToRu
            || m.punct_keys
            || !matches!(m.case, layout::CaseMode::Lower | layout::CaseMode::Title)
            || !matches!(m.suffix.as_str(), "" | "," | "." | "!" | "?")
            || !m.raw.bytes().all(|c| c.is_ascii_alphabetic())
            || !m.alt.chars().all(|c| layout::RUS_LO.contains(c))
            || raw.known
            || !alt.exact
            || !roles::evidence(dir.target(), &m.alt).is_some_and(|e| e.empirical && e.denied == 0)
            || refinement_context_blocked(info)
            || !current_support.is_finite()
            || current_support < 0.0
            || (info.current_words
                && (info.current_confidence < COLLISION_STRONG_MIN_CONFIDENCE
                    || current_support < TYPO_MIN_CURRENT_SUPPORT))
            || (!info.current_words && margin < LEN2_NO_CTX_MARGIN)
            || translit_blocked(m, dir))
    {
        return None;
    }
    // Shared-script vocabulary protects typed sources. A permitted ordinary
    // physical destination must stand without preference, typo or retro evidence.
    let support = if shared_target {
        // Session history may veto, but cannot supply missing proof for this permission.
        let independent = effective_support(info, 0.0, dir);
        if !session_prior.is_finite()
            || !support.is_finite()
            || !independent.is_finite()
            || support < 0.0
            || independent < 0.0
        {
            return None;
        }
        support.min(independent)
    } else {
        support
    };
    let personal = if shared_target {
        PersonalMode::Disabled
    } else {
        personal
    };
    let observation = if shared_target { None } else { observation };
    let source_denied = denied_base(dir.source(), &m.raw)
        || m.punct_keys && m.raw.strip_suffix(['.',',']).is_some_and(|s| denied_base(dir.source(),s));
    if source_denied || denied_base(dir.target(), &m.alt) {
        if shared_target {
            return None;
        }
        return collision_roles(m,dir,info,session_prior,personal,observation);
    }
    if !alt.known && n <= 4 && (roles::evidence(dir.source(),&m.raw).is_some_and(|s|s.top)
        || roles::command(&m.raw)) {return None;}
    if has_long_run(&m.alt) && (!alt.known && !single_excess(dir.target(), &m.alt)
        || raw.known || single_excess(dir.source(), &m.raw)) {return None;}
    let observable = || {
        observation.is_some()
            && personal.is_disabled()
            && session_prior.is_finite()
            && current_support.is_finite()
            && support.is_finite()
            && margin.is_finite()
            && support >= 0.0
            && current_support >= 0.0
            && (info.current_words
                || info.confidence <= 0.0001
                || f64::from(info.bias) * dir.sign() >= 0.0)
            && !refinement_context_blocked(info)
            && m.case == layout::CaseMode::Lower
            && !m.punct_keys
            && m.suffix.is_empty()
            && m.raw.chars().all(char::is_alphabetic)
            && m.alt.chars().all(char::is_alphabetic)
            && alt.exact
            && roles::evidence(dir.target(), &m.alt).is_some_and(|s|s.empirical && s.denied==0)
            && !alt.unscorable
            && !raw.unscorable
            && !raw.normalized
            && !translit_blocked(m, dir)
    };
    let mut waiting = false;
    let strong_target = current_support >= 0.55;
    let strong_current_target = info.current_words
        && info.current_confidence >= 0.30
        && current_support >= 0.55;
    if tech_cue && n <= 3 && !m.punct_keys && alt.known && alt.exact && alt.score < -4.0 {
        return None;
    }
    // Two-letter cards are high-risk ambiguity. Require an exact, reasonably
    // common target with a valid word initial; reject unknown/nonword targets
    // and short sentence-dot wrappers.
    if n == 2 {
        if !alt.known || !alt.exact || !valid_word_initial(dir.target(), &m.alt) {
            return None;
        }
        // Lower-frequency exact targets are allowed under strong current
        // target-language evidence when the source is implausible and the
        // target has a clear margin over the literal reading.
        let low_exact_ok = strong_current_target
            && !raw.known
            && alt.score >= UNKNOWN_ALT_FLOOR
            && margin >= 0.5;
        if alt.score < SHORT_TARGET_MIN_SCORE && !low_exact_ok {
            return None;
        }
        if m.punct_keys
            && m.raw.starts_with('.')
            && alt.score < COMMON_SOURCE_TARGET_FLOOR
        {
            return None;
        }
    }
    // Low-frequency short slang from an unknown Latin source is allowed only
    // in a casual/social address context free of technical/code cues (e.g.
    // greeting + slang target), not in ordinary imperative/technical prose.
    // Compact technical abbreviations (e.g. an abbreviation drawn from a
    // config/code keyword) that collide with a short slang target are allowed
    // only as lowercase casual-address slang with no technical cue in the
    // current sentence; otherwise keep the technical reading.
    let alt_avg_for_gate = alt
        .model
        .map(|model| model / (n as f64 + 1.0))
        .unwrap_or(0.0);
    if dir == Direction::ToRu
        && !m.punct_keys
        && (2..=3).contains(&n)
        && !raw.known
        && alt.known
        && alt.exact
        && alt.score < SHORT_SLANG_TARGET_FLOOR
        && alt_avg_for_gate < SHORT_SLANG_TRIGRAM_FLOOR
        && guard::looks_like_technical_abbreviation(&m.raw)
        && !(m.case == layout::CaseMode::Lower
            && info.casual_address_cue
            && !info.sentence_technical_cue)
    {
        return None;
    }

    if score::protected_identifier(&m.raw)
        || score::protected_russian_abbreviation(&m.raw)
        || kazakh::is_protected_word(&m.raw)
    {
        // Lowercase command `jq` is always protected; sentence-initial
        // title-case "Jq," remains a Russian prose correction ("Ой,").
        let allow_title_jq = m.raw == "jq" && m.case == layout::CaseMode::Title;
        if !allow_title_jq {
            return None;
        }
    }

    // Pure punctuation has no word to correct; punctuation-key mappings must
    // land on an exact lexicon word, except for strictly validated unknown
    // Russian inflections with punctuation-key letters.
    if !m.raw.chars().any(|c| c.is_alphabetic()) {
        return None;
    }
    // A punctuation-key token cannot map to a hard-sign ending. Short
    // two-letter punctuation-key exact targets use a calibrated floor that
    // strong current target-language context lowers slightly, while very rare
    // or backtick-wrapped forms (e.g. c`) stay protected.
    if m.punct_keys && m.alt.ends_with('ъ') {
        return None;
    }
    // Bounded DL1 typo search is computed before punctuation-key literal
    // validation and single-letter/all-caps rules so typo targets with
    // punctuation-key letters and uppercase typos can preserve case while
    // all-caps acronym protections still apply otherwise.
    let typo_candidate = if shared_target || refinement_context_blocked(info) {
        None
    } else {
        maybe_typo(pool, m, dir, &raw, &alt, info, support, current_support)
    };

    if m.punct_keys && m.len <= 2 && alt.known {
        let min_score = if strong_current_target && alt.exact {
            PUNCT_SHORT_STRONG_FLOOR
        } else {
            -5.0
        };
        if alt.score < min_score {
            return None;
        }
    }
    // A leading semicolon key on a short target must still be a common exact
    // word (blocks e.g. ";yj" -> "жно" while keeping "t`", "to`" and common
    // short slang with comma/apostrophe/bracket keys).
    if m.punct_keys && m.len == 3 && m.raw.starts_with(';') && alt.score < -5.0 {
        return None;
    }
    if typo_candidate.is_none() && m.punct_keys && !alt.exact {
        if has_structural_punct(&m.raw) {
            return None;
        }
        if alt.normalized {
            // Keep stretched known targets (e.g. "cgfcb,jjj" -> "спасибооо")
            // while rejecting wrapper/consecutive-key corruption.
            if punct_key_wrapper_corrupted(&m.raw, dir) {
                return None;
            }
        } else if !punct_key_unknown_allowed(m, dir, &raw, raw_steps, &alt) {
            return None;
        }
    }

    // Short ToEn raw-Cyrillic unknowns require positive current-sentence
    // English evidence unless the target is a very frequent exact word. This
    // protects shared-Cyrillic Kazakh/Ukrainian short words.
    if dir == Direction::ToEn && n <= 2 && !raw.known {
        let frequent_en = alt.known && alt.exact && alt.score >= -3.5;
        if current_support < 0.30 && !frequent_en {
            return None;
        }
    }

    // General all-caps acronym protection: all-caps collisions with a known
    // source word are protected; unknown all-caps sources may only map to a
    // known exact reasonably common target word (never normalized/unknown or
    // rare slang acronym flips). Long all-caps words have a more permissive
    // floor so caps-lock Russian prose still recovers.
    if m.case == layout::CaseMode::Upper && n >= 2 {
        if raw.known && alt.known {
            return None;
        }
        let min_target_score = if dir == Direction::ToEn && n <= 2 {
            ALLCAPS_SHORT_TOEN_TARGET_SCORE
        } else if dir == Direction::ToRu && n <= 3 {
            ALLCAPS_SHORT_TOEN_TARGET_SCORE
        } else if n <= 4 {
            ALLCAPS_COMMON_TARGET_SCORE
        } else {
            ALLCAPS_LONG_COMMON_TARGET_SCORE
        };
        let has_typo_target = typo_candidate.is_some();
        if !has_typo_target
            && (!alt.known || !alt.exact || alt.score < min_target_score)
        {
            return None;
        }
    }

    // Mixed scripts or escapes are rejected during mapping. Here we handle the
    // decision matrix between known and unknown forms.
    if alt.known {
        if alt.normalized {
            // Never accept a normalized non-word target for a valid source
            // word (e.g. geek -> пуул); allow stretched wrong-layout targets
            // only when the raw source itself is not a plausible source word.
            if raw.known {
                return None;
            }
            let raw_avg = raw
                .model
                .map(|model| model / raw_steps.max(1) as f64)
                .unwrap_or(0.0);
            if raw_avg > UNKNOWN_SRC_AVG_CEIL {
                return None;
            }
        }
        let mut personal_delta = 0.0;
        let mut personal_queried = false;
        let mut personal_rescued = false;
        if raw.known {
            // Ambiguous collision: both forms are valid words. Strong current
            // target-language context overrides asymmetric source protection;
            // otherwise require directional language support (current sentence
            // or reduced previous-sentence/session evidence supporting the
            // target language, never English/Russian contradiction).
            {
                // A valid known common source word is not flipped to a rarer
                // target without an explicit casual/social address cue.
                if n == 2
                    && raw.score >= COMMON_KNOWN_SOURCE_FLOOR
                    && alt.score < COMMON_SOURCE_TARGET_FLOOR
                    && alt.score < raw.score
                    && !info.casual_address_cue
                {
                    return None;
                }
                let strong_current_ctx = info.current_words
                    && info.current_confidence >= COLLISION_STRONG_MIN_CONFIDENCE
                    && current_support >= COLLISION_STRONG_TARGET_CTX;
                let has_sentence_evidence =
                    info.current_words || info.confidence > 0.0001;
                let prior_only_near_tie = n == 2
                    && (alt.score - raw.score).abs() <= COLLISION_PRIOR_ONLY_MAX_FREQ_GAP
                    && alt.score <= COMMON_SOURCE_TARGET_FLOOR;
                let enough_ctx = strong_current_ctx
                    || (support >= COLLISION_TARGET_CTX
                        && (has_sentence_evidence || n != 2 || prior_only_near_tie));
                let raw_common = raw.score >= COLLISION_COMMON_SOURCE_SCORE;
                let source_protected =
                    raw.score >= alt.score || (dir == Direction::ToEn && raw_common && n <= 3);
                if !strong_current_ctx && source_protected {
                    return None;
                }
                if dir == Direction::ToEn && n <= 2 && alt.score < -4.5 && !strong_current_ctx {
                    return None;
                }
                // Personal bias applies only after the hard collision guards
                // above, and only to the frequency margin of an accepted
                // precursor (never to source protection or context absence).
                // Positive Prefer may rescue a marginal collision; negative
                // Keep never weakens legacy acceptance here (the bounded
                // margin floor below decides whether a legacy conversion is
                // marginal enough to veto).
                let legacy_freq_ok = alt.score >= raw.score - COLLISION_FREQ_DEFICIT
                    || strong_current_ctx;
                let mut eff_freq_ok = legacy_freq_ok;
                if !personal.is_disabled() {
                    personal_delta = personal_candidate_delta(personal, m);
                    personal_queried = true;
                    if personal_delta > 0.0 {
                        eff_freq_ok = (alt.score + personal_delta)
                            >= raw.score - COLLISION_FREQ_DEFICIT
                            || strong_current_ctx;
                    }
                }
                if !(enough_ctx && eff_freq_ok) {
                    if enough_ctx
                        || !eff_freq_ok
                        || !observable()
                        || !raw.exact
                        || source_protected
                        || (dir == Direction::ToEn && n <= 2 && alt.score < -4.5)
                        || alt.score < raw.score - COLLISION_FREQ_DEFICIT
                        || margin <= 0.0
                    {
                        return None;
                    }
                    waiting = true;
                }
                if personal_delta > 0.0 && eff_freq_ok && !legacy_freq_ok {
                    personal_rescued = true;
                }
            }
        } else {
            if translit_blocked(m, dir) {
                return None;
            }
            let raw_avg = raw
                .model
                .map(|model| model / raw_steps.max(1) as f64);
            // Unknown source -> known target: directional language evidence
            // must not contradict the target (current English/Russian prose or
            // previous-sentence fallback). Very implausible Latin gibberish
            // mapping to a frequent exact Russian word remains recoverable in
            // ordinary current English prose (legacy mixed-language behavior),
            // but never from previous-sentence or meta/technical context.
            let common_toru_rescue = dir == Direction::ToRu
                && !m.punct_keys
                && alt.exact
                && n >= 4
                && alt.score >= -4.2
                && info.current_words
                && !info.sentence_technical_cue
                && raw_avg.is_some_and(|avg| avg <= -3.0);
            if info.current_words && current_support < -0.2 && !common_toru_rescue {
                return None;
            }
            if !info.current_words
                && info.confidence >= 0.25
                && (f64::from(info.bias) * dir.sign()) * 0.82 < -0.2
            {
                return None;
            }
            if dir == Direction::ToEn
                && !m.punct_keys
                && matches!(m.case, layout::CaseMode::Lower | layout::CaseMode::Title)
                && n >= 4
                && alt.exact
                && alt.score <= -4.1
                && info.current_words
                && raw_avg.is_some_and(|avg| avg > UNKNOWN_SRC_AVG_CEIL)
                && typo::has_close_append_completion(dir.target(), &m.alt, alt.score)
            {
                return None;
            }
            // In empty/non-target ToEn context a capitalized Russian-like
            // source is more likely a valid inflected name than a wrong-layout
            // English word unless the target is very frequent. Ultra-rare
            // lowercase targets are likewise protected, and isolated
            // lowercase Cyrillic tokens avoid low-frequency flips.
            if dir == Direction::ToEn
                && !m.punct_keys
                && current_support <= 0.0
                && raw_avg.is_some_and(|avg| avg > UNKNOWN_SRC_AVG_CEIL)
            {
                let very_frequent = alt.score >= -4.5;
                let capitalized =
                    matches!(m.case, layout::CaseMode::Title | layout::CaseMode::Upper);
                let ultra_rare = alt.score < -6.5;
                if !very_frequent && (capitalized || ultra_rare) {
                    return None;
                }
            }
            let punct_exact = m.punct_keys && alt.exact;
            if !punct_exact {
                if n == 1 {
                    return None;
                }
                // Target known words below the floor are usually rare corpus
                // entries or slang; keep them if strong context/margin supports it.
                if alt.score < UNKNOWN_ALT_FLOOR && support < 0.45 {
                    return None;
                }
                if !personal.is_disabled() {
                    personal_delta = personal_candidate_delta(personal, m);
                    personal_queried = true;
                }
                // Only positive Prefer may relax a legacy-rejected marginal
                // threshold. Negative Keep never rejects at these gates; a
                // legacy conversion is suppressed below only when its adjusted
                // margin falls under PERSONAL_KEEP_MIN_MARGIN.
                let eff_margin = if personal_delta > 0.0 {
                    margin + personal_delta
                } else {
                    margin
                };
                if n == 2 {
                    let passes = |candidate_margin: f64| {
                        let ctx_ok = support >= LEN2_TARGET_CTX && candidate_margin >= 0.5;
                        let no_ctx =
                            info.confidence < 0.4 && candidate_margin >= LEN2_NO_CTX_MARGIN;
                        let implausible = candidate_margin >= 3.5 && support >= -0.35;
                        let ctx_override = strong_target && candidate_margin >= -2.5;
                        ctx_ok || no_ctx || implausible || ctx_override
                    };
                    if !passes(eff_margin) {
                        return None;
                    }
                    if personal_delta > 0.0 && !passes(margin) {
                        personal_rescued = true;
                    }
                } else if n == 3 {
                    let passes = |candidate_margin: f64| {
                        (candidate_margin >= LEN3_MARGIN && support >= -0.15)
                            || (candidate_margin >= LEN3_STRONG_MARGIN && support >= -0.6)
                            || (candidate_margin >= 8.0 && support >= -0.9)
                            || (support >= LEN3_CTX_SUPPORT && candidate_margin >= LEN3_CTX_MARGIN)
                            || (strong_target && candidate_margin >= -2.5)
                    };
                    if !passes(eff_margin) {
                        return None;
                    }
                    if personal_delta > 0.0 && !passes(margin) {
                        personal_rescued = true;
                    }
                } else {
                    let need = match n {
                        4 => KNOWN_MARGIN_4,
                        5 => KNOWN_MARGIN_5,
                        _ => KNOWN_MARGIN_6,
                    };
                    let passes = |candidate_margin: f64| {
                        (candidate_margin >= need || (strong_target && candidate_margin >= -2.5))
                            && !(support < -0.55 && candidate_margin < need + 2.0)
                    };
                    if !passes(eff_margin) {
                        return None;
                    }
                    if personal_delta > 0.0 && !passes(margin) {
                        personal_rescued = true;
                    }
                }
            } else if !personal.is_disabled() {
                personal_delta = personal_candidate_delta(personal, m);
                personal_queried = true;
            }
        }
        if !personal_queried && !personal.is_disabled() {
            personal_delta = personal_candidate_delta(personal, m);
        }
        // Negative (Keep) bias can veto only a marginal accepted conversion
        // whose adjusted margin falls below the bounded floor. High-margin
        // conversions are unchanged legacy decisions (bias ignored entirely).
        if personal_delta < 0.0 {
            if margin + personal_delta < PERSONAL_KEEP_MIN_MARGIN {
                trace.suppress(personal_delta);
                return None;
            }
            personal_delta = 0.0;
        }
        let tier = if alt.exact { 4 } else { 3 };
        let mut quality = if alt.known {
            (alt.score * 100.0) as i64
        } else {
            (alt.model.unwrap_or(-5.0) / (n as f64 + 1.0) * 100.0) as i64
        };
        // A trailing `.`/`,` may be a Russian letter key (ю/б) or sentence
        // punctuation. When both readings are lexicon words, a small prior
        // compensates for inflected forms being rarer than their base word.
        if m.punct_keys {
            if m.raw.ends_with(',') {
                quality += 110;
            } else if m.raw.ends_with('.') {
                quality += 55;
            }
        }
        let suffix_chars = m.suffix.chars().count();
        let suffix_class =
            u8::from(!(suffix_chars >= 2 && m.suffix.chars().any(|c| matches!(c, '.' | ','))));
        let rank_margin = if personal_delta == 0.0 {
            margin
        } else {
            margin + personal_delta
        };
        let rank = (
            tier,
            suffix_class,
            quality,
            -(suffix_chars as i64),
            margin_bucket(rank_margin),
        );
        let mut literal = accepted(
            m.cased_alt.clone() + &m.suffix,
            rank,
            if m.punct_keys {
                "layout_punctuation_key_target"
            } else if alt.exact {
                "layout_exact_target"
            } else {
                "layout_stretched_target"
            },
            dir,
            n,
            info,
            support,
            current_support,
            margin,
            false,
            personal_delta,
        );
        if personal_rescued {
            literal.reason = "personal_prefer_rescued";
        }
        if waiting {
            // Reached the normal literal return after every other check. Never
            // return an acceptance, mutate the original decision or rank a vote.
            if typo_candidate.is_none() {
                if let (Some(out), Some(source), Some(target)) = (
                    observation,
                    roles::evidence(dir.source(), &m.raw).filter(|s|s.empirical).map(|s|s.q),
                    tables::lexicon(dir.target()).quantized(&m.alt),
                ) {
                    if let Some(g) = target.checked_sub(source).filter(|&g| g > 0) {
                        *out = BurstEvidence::Await(g);
                    }
                }
            }
            return None;
        }
        if observable()
            && typo_candidate.is_none()
            && margin >= 3.0
            && !(raw.known
                && dir == Direction::ToEn
                && n <= 3
                && raw.score >= COLLISION_COMMON_SOURCE_SCORE)
        {
            if let Some(out) = observation {
                *out = BurstEvidence::Anchor;
            }
        }
        if let Some(typo) = typo_candidate {
            if typo.rank > literal.rank {
                return personalize_typo(typo, personal, trace);
            }
        }
        return Some(literal);
    }

    // Alternative form is not in the lexicon. Unknown targets are never
    // emitted for short tokens; two-letter mappings already required an exact
    // lexicon target above.
    if raw.known || n < 3 {
        return None;
    }
    // A multi-dot/comma trailing suffix with an unknown core is not a safe
    // split (avoid e.g. "репозитори.." from a rejected punctuation-key form).
    if m.suffix.chars().filter(|c| matches!(c, '.' | ',')).count() > 1 {
        return None;
    }
    if support < -0.1 || current_support < -0.1 {
        return None;
    }
    if n == 3 && current_support < 0.30 {
        return None;
    }
    if translit_blocked(m, dir) {
        return None;
    }
    if !alt.known && typo::is_truncated_prefix(dir.target(), &m.alt) {
        return None;
    }
    // Bounded DL1 typo recovery runs before literal unknown-target floors so
    // a clear known-target correction wins, but only under strong current
    // target-language evidence verified inside `maybe_typo`.
    if let Some(typo) = typo_candidate {
        return personalize_typo(typo, personal, trace);
    }
    // Short Cyrillic unknowns that still look moderately plausible under the
    // Russian trigram model look like abbreviations (e.g. Огрн/Инн/огрн) and
    // must not become unknown English forms. Highly implausible Cyrillic key
    // sequences remain eligible as wrong-layout foreign names (e.g. Фтнф -> Anya).
    let raw_avg = raw.model.map(|model| model / raw_steps.max(1) as f64);
    if dir == Direction::ToEn
        && n <= 4
        && m.raw.chars().all(|c| c.is_alphabetic() && !c.is_ascii())
        && raw_avg.is_some_and(|v| v > -2.8)
    {
        return None;
    }
    let (Some(raw_model), Some(alt_model)) = (raw.model, alt.model) else {
        return None;
    };
    let alt_steps = (n + 1) as f64;
    let raw_steps = raw_steps.max(1) as f64;
    let alt_avg = alt_model / alt_steps;
    let raw_avg = raw_model / raw_steps;
    let diff_avg = alt_avg - raw_avg;
    if raw_avg > UNKNOWN_SRC_AVG_CEIL {
        return None;
    }
    // Unknown-target trigram/floor acceptance is intentionally closed to
    // personalization: a positive delta must never rescue a nonword that
    // failed legacy structural/layout/trigram/unknown-target floors, and a
    // negative delta must not suppress an accepted layout-alone conversion.
    // Callback is not consulted on this branch.
    let certain_layout_alone = !m.punct_keys
        && raw_avg <= LAYOUT_ALONE_SRC_AVG
        && alt_avg >= LAYOUT_ALONE_ALT_AVG
        && diff_avg >= LAYOUT_ALONE_DIFF
        && support >= -0.2;
    let mut floor = match m.case {
        layout::CaseMode::Title if strong_target => UNKNOWN_TITLE_AVG_FLOOR,
        layout::CaseMode::CapsPrefix if strong_target => UNKNOWN_TITLE_AVG_FLOOR,
        layout::CaseMode::Upper if strong_target => UNKNOWN_UPPER_AVG_FLOOR,
        _ if n == 3 => -1.75,
        _ => UNKNOWN_AVG_FLOOR,
    };
    if strong_target && n >= 4 && m.case == layout::CaseMode::Lower {
        floor = floor.min(UNKNOWN_LOWER_STRONG_AVG_FLOOR);
        if alt_avg < UNKNOWN_LOWER_STRONG_AVG_FLOOR && diff_avg >= UNKNOWN_DEEP_MIN_DIFF {
            floor = floor.min(UNKNOWN_LOWER_DEEP_AVG_FLOOR);
        }
        // Deeply implausible source gibberish with a much better target and
        // strong current target-language context may be a rare/unknown word.
        if alt_avg < UNKNOWN_LOWER_DEEP_AVG_FLOOR && diff_avg >= 1.0 && raw_avg <= -3.0 {
            floor = floor.min(-3.4);
        }
    }
    if certain_layout_alone {
        floor = floor.min(LAYOUT_ALONE_ALT_AVG);
    }
    if alt_avg < floor {
        return None;
    }
    let need_avg = match n {
        3 => UNKNOWN_NEED_AVG_3,
        4 => UNKNOWN_NEED_AVG_4,
        5 => UNKNOWN_NEED_AVG_5,
        _ => UNKNOWN_NEED_AVG_6,
    };
    let diff_ok = diff_avg >= need_avg
        || (strong_target && m.punct_keys && alt_avg >= -1.85 && diff_avg >= -0.9)
        || (strong_target && alt_avg >= -1.7 && diff_avg >= -0.35)
        || (strong_target
            && m.case == layout::CaseMode::Title
            && alt_avg >= UNKNOWN_TITLE_DIFF_AVG_FLOOR
            && diff_avg >= UNKNOWN_TITLE_DIFF_MIN);
    if !diff_ok {
        return None;
    }
    if support < -0.35 && diff_avg < need_avg + UNKNOWN_NEG_SUPPORT_PAD {
        return None;
    }
    // When both readings are unknown trigram matches, strongly prefer the
    // sentence-punctuation split over hallucinating an extra ю/б inflection.
    let mut quality = alt_avg * 100.0;
    if m.suffix.is_empty() && m.punct_keys && (m.raw.ends_with('.') || m.raw.ends_with(',')) {
        quality -= 50.0;
    }
    let suffix_chars = m.suffix.chars().count();
    let suffix_class =
        u8::from(!(suffix_chars >= 2 && m.suffix.chars().any(|c| matches!(c, '.' | ','))));
    let rank = (
        2,
        suffix_class,
        quality as i64,
        -(suffix_chars as i64),
        (diff_avg * 100.0) as i64,
    );
    Some(accepted(
        m.cased_alt.clone() + &m.suffix,
        rank,
        if certain_layout_alone {
            "layout_alone_certain"
        } else {
            "layout_unknown_target"
        },
        dir,
        n,
        info,
        support,
        current_support,
        margin,
        false,
        0.0,
    ))
}

const PUNCT_SUFFIX: &[char] = &['.', ',', '!', '?', '…', '—'];

/// Enumerate the possible splits of trailing punctuation into an untouched
/// suffix plus a physically mapped core word. A final `.` or `,` can be
/// either sentence punctuation or the Russian letter keys ю/б; any trailing
/// run of `.`, `,`, `!`, `?` is preserved verbatim as a suffix candidate.
fn token_candidates(token: &str, dir: Direction) -> Vec<Mapping> {
    let mut out = Vec::new();
    let whole = layout::map_core(token, dir);
    if let Some(m) = whole {
        out.push(m);
    }
    for (idx, ch) in token.char_indices().rev() {
        if !PUNCT_SUFFIX.contains(&ch) {
            break;
        }
        if idx == 0 {
            break;
        }
        let suffix = &token[idx..];
        if let Some(mut m) = layout::map_core(&token[..idx], dir) {
            // Do not peel letter-key punctuation (`.`/`,`) off a 2-character
            // punctuation-key core: that turns key runs like `v,,,` into
            // partial garbage such as `мб,,` instead of the full target or
            // abstain. Single real sentence punctuation after a short key core
            // (e.g. `t`.` -> `её.`) still splits.
            if m.punct_keys
                && m.len <= 2
                && suffix.chars().all(|c| matches!(c, '.' | ','))
                && (suffix.chars().count() >= 2
                    || m.raw.ends_with('.')
                    || m.raw.ends_with(','))
            {
                continue;
            }
            m.suffix = suffix.to_string();
            out.push(m);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn best_mapped(
    token: &str,
    dir: Direction,
    info: &ContextInfo,
    session_prior: f32,
    tech_cue: bool,
    personal: PersonalMode<'_>,
    trace: &mut PersonalTrace,
    mut observation: Option<&mut BurstEvidence>,
) -> Option<Accepted> {
    let mut best: Option<(Accepted, Mapping, typo::HitPool)> = None;
    for m in token_candidates(token, dir) {
        let mut pool = typo::HitPool::default();
        if let Some(a) = evaluate(
            &mut pool,
            &m,
            dir,
            info,
            session_prior,
            tech_cue,
            personal,
            trace,
            observation.as_deref_mut(),
        ) {
            if best.as_ref().is_none_or(|(b, _, _)| a.rank > b.rank) {
                best = Some((a, m, pool));
            }
        }
    }
    // Only refine the winning literal. This path can neither turn Keep
    // into Replace nor displace an exact word or a better suffix split.
    let (literal, m, mut pool) = best?;
    #[cfg(feature = "wp4-trace")]
    crate::wp4_trace::restore_mapping(&m);
    let strong = info.current_words
        && info.current_confidence >= TYPO_MIN_CURRENT_CONF
        && current_evidence_support(info, dir) >= TYPO_MIN_CURRENT_SUPPORT;
    // Only the winning literal is eligible; the original search remains
    // first, including its historical neutral-context successes.
    if literal.features.typo_corrected
        || matches!(literal.reason,"layout_grammar"|"layout_context_collision")
        || m.case != layout::CaseMode::Lower
        || m.len < 5
        || m.suffix.chars().count() > 1
        || refinement_context_blocked(info)
        || tables::lexicon(dir.target()).lookup(&m.alt).is_some()
        || has_long_run(&m.alt)
        || translit_blocked(&m, dir)
    {
        return Some(literal);
    }
    let src_ceiling = if strong { TYPO_MAX_SRC_AVG } else { -2.7 };
    let alt = score::analyze(dir.target(), &m.alt);
    let old = |pool: &mut typo::HitPool| {
        if m.punct_keys
            || dir == Direction::ToRu && m.suffix.starts_with(['.', ','])
            || !strong && (info.current_words || literal.features.support < 0.0)
        {
            return None;
        }
        let raw = score::analyze(dir.source(), &m.raw);
        if raw.known
            || raw
                .model
                .is_none_or(|v| v / (m.len + 1) as f64 > src_ceiling)
        {
            return None;
        }
        let candidate = typo::refine_literal_mode(pool, dir.target(), &m.alt, strong, false)?;
        let gain = candidate.lex_score - alt.score;
        (gain >= TYPO_MIN_GAIN_OVER_LITERAL
            && (!alt.normalized || candidate.op == typo::TypoOp::Deletion))
            .then_some((candidate, gain))
    };
    let extended = |pool: &mut typo::HitPool| {
        if alt.known
            || alt.normalized
            || (!m.suffix.is_empty() && !matches!(m.suffix.as_str(), "." | "," | "!" | "?"))
            || token.contains(['/', '\\', '@', '_', ':'])
            || !strong
                && (!info.current_words
                    || current_evidence_support(info, dir) <= 0.0
                    || literal.features.support < 0.0)
        {
            return None;
        }
        if dir == Direction::ToRu {
            if let Some(key) = match m.suffix.as_str() {
                "." => Some('ю'),
                "," => Some('б'),
                _ => None,
            } {
                let mut whole = m.alt.clone();
                whole.push(key);
                if tables::lexicon(dir.target()).lookup(&whole).is_some() || denied_base(dir.target(), &whole) {
                    return None;
                }
            }
        }
        if m.punct_keys
            && (dir != Direction::ToRu
                || !strong
                || m.suffix.is_empty()
                || !punct_key_typo_shape_ok(&m, dir))
        {
            return None;
        }
        let (raw, steps) = source_analysis(&m.raw, dir.source(), m.punct_keys);
        if raw.known || raw.model.is_none_or(|v| v / steps as f64 > src_ceiling) {
            return None;
        }
        let candidate = typo::refine_literal_mode(pool, dir.target(), &m.alt, strong, true)?;
        let gain = candidate.lex_score - alt.score;
        if m.punct_keys
            && candidate.op == typo::TypoOp::Insertion
            && !tables::trigram(dir.target())
                .min_step_logp(&m.alt)
                .is_some_and(|step| step <= TYPO_IMPOSSIBLE_LOCAL_STEP)
            && gain < PUNCT_TYPO_INSERTION_MIN_GAIN
        {
            return None;
        }
        (gain >= TYPO_MIN_GAIN_OVER_LITERAL && (!m.punct_keys || candidate.lex_score >= -4.8))
            .then_some((candidate, gain))
    };
    let Some((candidate, gain)) = old(&mut pool).or_else(|| extended(&mut pool)) else {
        return Some(literal);
    };
    let typo = accepted(
        candidate.word + &m.suffix,
        literal.rank,
        candidate.op.reason(),
        dir,
        m.len,
        info,
        effective_support(info, session_prior, dir),
        current_evidence_support(info, dir),
        gain,
        true,
        0.0,
    );
    personalize_typo(typo, personal, trace)
}

fn decide_parts(
    token: &str,
    dir: Direction,
    prepared: Option<&context::PreparedContext>,
    info: &ContextInfo,
    session_prior: f32,
    trigger: Trigger,
    personal: PersonalMode<'_>,
) -> Decision {
    decide_parts_observed(
        token,
        dir,
        prepared,
        info,
        session_prior,
        trigger,
        personal,
        None,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BurstEvidence {
    None,
    Await(u8),
    Anchor,
}

// Private fused observation; only reachable by the detached synthetic window.
// Capture is permitted for exactly one suffix-free alphabetic mapping.
pub(crate) fn burst_observe(
    token: &str,
    dir: Direction,
    left: &str,
    prior: f32,
) -> (Decision, BurstEvidence) {
    let p = context::prepare_context(left);
    let mut ev = BurstEvidence::None;
    let enable = prior.is_finite() && token.chars().all(|c| c.is_lowercase() && c.is_alphabetic());
    let d = decide_parts_observed(
        token,
        dir,
        Some(&p),
        &p.info,
        prior,
        Trigger::Boundary,
        PersonalMode::Disabled,
        enable.then_some(&mut ev),
    );
    let ev = match (d.action, d.reason, ev) {
        (Action::Keep, "no_confident_correction", BurstEvidence::Await(g)) => {
            BurstEvidence::Await(g)
        }
        (Action::Replace, "layout_exact_target", BurstEvidence::Anchor) => BurstEvidence::Anchor,
        _ => BurstEvidence::None,
    };
    (d, ev)
}

#[allow(clippy::too_many_arguments)]
fn decide_parts_observed(
    token: &str,
    dir: Direction,
    prepared: Option<&context::PreparedContext>,
    info: &ContextInfo,
    session_prior: f32,
    trigger: Trigger,
    personal: PersonalMode<'_>,
    observation: Option<&mut BurstEvidence>,
) -> Decision {
    let support = effective_support(info, session_prior, dir);
    let current_support = current_evidence_support(info, dir);
    let base_features = DecisionFeatures {
        support: support as f32,
        current_support: current_support as f32,
        previous_sentence_fallback: info.sentence_reset && !info.current_words,
        margin: 0.0,
        typo_corrected: false,
        length: token.chars().count(),
        source: dir.source(),
        target: dir.target(),
        personal_bias_applied: 0.0,
    };
    let keep = |reason: &'static str, guarded: bool, features: DecisionFeatures| Decision {
        action: Action::Keep,
        output: token.to_string(),
        confidence: decision::keep_confidence(guarded, support),
        trigger,
        reason,
        features,
    };

    // Up to 32 letters plus an optional trailing punctuation character (the
    // outer eligibility limit is 33 characters including that punctuation).
    if token.is_empty() || token.chars().count() > 33 {
        return keep("length_limit", false, base_features);
    }
    if kazakh::contains_specific(token) || prepared.is_some_and(|p| p.other_cyrillic) {
        return keep("kazakh_guard", true, base_features);
    }
    let token_lower = token.to_lowercase();
    let token_core =
        token_lower.trim_end_matches(|c| matches!(c, '.' | ',' | '!' | '?' | '…' | '—'));
    let title_jq = token_core == "jq"
        && token.chars().next().is_some_and(|c| c.is_uppercase())
        && token.chars().skip(1).all(|c| !c.is_uppercase());
    if !title_jq
        && (score::protected_identifier(token_core)
            || roles::hard_technical_alias(token_core)
            || score::protected_russian_abbreviation(token_core)
            || kazakh::is_protected_word(token_core))
    {
        return keep("protected_identifier", true, base_features);
    }
    if guard::looks_like_identifier(token) {
        return keep("identifier_structure", true, base_features);
    }
    if prepared.is_none() && info.command_argument {
        return keep("guard_command_argument", true, base_features);
    }
    if prepared.is_none() && info.code_or_shell_context {
        return keep("guard_context_structure", true, base_features);
    }
    if let Some(p) = prepared {
        if let Some(reason) = p.guards.reasons[guard::direction_slot(dir)] {
            return keep(reason, true, base_features);
        }
    }
    if info.open_quote_boundary {
        let bare_len = token
            .trim_end_matches(|c: char| matches!(c, '.' | ',' | '!' | '?' | '…' | '—'))
            .chars()
            .count();
        if bare_len <= 2 && token.chars().next().is_some_and(|c| !c.is_alphabetic()) {
            return keep("guard_quoted_literal", true, base_features);
        }
    }
    let soft=refinement_context_blocked(info);
    let personal=if soft {PersonalMode::Disabled} else {personal};
    let observation=if soft {None} else {observation};
    let tech_cue = info.technical_domain_cue;
    let mut trace = PersonalTrace::default();
    match best_mapped(
        token,
        dir,
        info,
        session_prior,
        tech_cue,
        personal,
        &mut trace,
        observation,
    ) {
        Some(a) => Decision {
            action: Action::Replace,
            output: a.output,
            confidence: a.confidence,
            trigger,
            reason: a.reason,
            features: a.features,
        },
        None => {
            if let Some(delta) = trace.suppressed {
                let mut features = base_features;
                features.personal_bias_applied = delta as f32;
                Decision {
                    action: Action::Keep,
                    output: token.to_string(),
                    confidence: decision::keep_confidence_biased(false, support, delta),
                    trigger,
                    reason: "personal_keep_preference",
                    features,
                }
            } else {
                keep("no_confident_correction", false, base_features)
            }
        }
    }
}

pub(crate) fn decide_context_impl(
    token: &str,
    dir: Direction,
    context_before: &str,
    session_prior: f32,
) -> Decision {
    let prepared = context::prepare_context(context_before);
    decide_parts(
        token,
        dir,
        Some(&prepared),
        &prepared.info,
        session_prior,
        Trigger::Boundary,
        PersonalMode::Disabled,
    )
}

pub(crate) fn decide_context_personal_impl(
    token: &str,
    dir: Direction,
    context_before: &str,
    session_prior: f32,
    bias: &dyn Fn(&str) -> Option<f64>,
) -> Decision {
    let prepared = context::prepare_context(context_before);
    decide_parts(
        token,
        dir,
        Some(&prepared),
        &prepared.info,
        session_prior,
        Trigger::Boundary,
        PersonalMode::Bias(bias),
    )
}

pub(crate) fn decide_prepared_impl(
    token: &str,
    dir: Direction,
    prepared: &context::PreparedContext,
    prior: f32,
) -> Decision {
    decide_parts(
        token,
        dir,
        Some(prepared),
        &prepared.info,
        prior,
        Trigger::Boundary,
        PersonalMode::Disabled,
    )
}
pub(crate) fn decide_with_info_impl(
    token: &str,
    dir: Direction,
    info: &ContextInfo,
    session_prior: f32,
) -> Decision {
    decide_parts(
        token,
        dir,
        None,
        info,
        session_prior,
        Trigger::Boundary,
        PersonalMode::Disabled,
    )
}

/// Decide whether `token` (the typed word, optionally carrying trailing
/// punctuation) should be replaced when `dir` is the active layout flip.
pub fn correction_context(
    token: &str,
    dir: Direction,
    context_before: &str,
    session_prior: f32,
) -> Option<String> {
    decide_context_impl(token, dir, context_before, session_prior)
        .replacement()
        .map(str::to_string)
}

/// Convenience adapter around [`crate::decide_context_personal`] returning only
/// the replacement output. The callback is consulted only for candidates that
/// passed every hard guard; `None` from the callback leaves decisions
/// byte-identical to [`correction_context`].
pub fn correction_context_personal<F>(
    token: &str,
    dir: Direction,
    context_before: &str,
    session_prior: f32,
    bias: F,
) -> Option<String>
where
    F: Fn(&str) -> Option<f64>,
{
    decide_context_personal_impl(token, dir, context_before, session_prior, &bias)
        .replacement()
        .map(str::to_string)
}

/// Context-free entry point kept for callers that have no document context.
pub fn correction(token: &str, dir: Direction) -> Option<String> {
    correction_context(token, dir, "", 0.0)
}

/// Decision with explicit precomputed context information (used by tests).
/// Routes through the authoritative pipeline with all token-level guards and
/// shared evaluation; raw-context guards need [`crate::decide_context`].
pub fn decide_with_context(
    token: &str,
    dir: Direction,
    info: &ContextInfo,
    session_prior: f32,
) -> Option<String> {
    decide_with_info_impl(token, dir, info, session_prior)
        .replacement()
        .map(str::to_string)
}

// Track contiguous insertion positions only. Never store the typed token.
#[derive(Default)]
pub struct Run {
    start: usize,
    end: usize,
    layout: usize,
    count: usize,
}
impl Run {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn typed(&mut self, before: usize, after: usize, layout: usize, ch: char) -> Option<usize> {
        if self.end != before || self.layout != layout {
            self.reset()
        }
        if ch == ' ' {
            let start = (self.count >= 1 && self.count <= 33 && layout != 0).then_some(self.start);
            self.reset();
            return start;
        }
        if after <= before
            || !(ch.is_alphabetic()
                || matches!(ch, '!' | '?')
                || (ch.is_ascii()
                    && (layout::LATIN_LO.contains(ch) || layout::LATIN_UP.contains(ch))))
        {
            self.reset();
            return None;
        }
        if self.count == 0 {
            self.start = before;
            self.layout = layout
        }
        self.end = after;
        self.count = self.count.saturating_add(1);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use context::analyze_context;

    fn wrap(word: &str, table: &dyn Fn(char) -> Option<char>) -> String {
        word.chars().map(|c| table(c).unwrap()).collect()
    }

    fn ru_to_typed(word: &str) -> String {
        wrap(word, &|c| layout::map_char(c, Direction::ToEn))
    }

    fn en_to_typed(word: &str) -> String {
        wrap(word, &|c| layout::map_char(c, Direction::ToRu))
    }

    #[test]
    fn core_examples_with_context() {
        let cases = [
            ("ghbdtn", Direction::ToRu, "", "привет"),
            ("Ghbdtn!", Direction::ToRu, "", "Привет!"),
            ("руддщ", Direction::ToEn, "", "hello"),
            ("Руддщ,", Direction::ToEn, "", "Hello,"),
            ("cgfcb,j", Direction::ToRu, "Я хочу сказать ", "спасибо"),
            ("[jhjij", Direction::ToRu, "Всё будет ", "хорошо"),
            ("k.,k.", Direction::ToRu, "", "люблю"),
        ];
        for (token, dir, ctx, want) in cases {
            let info = analyze_context(ctx);
            assert_eq!(
                decide_with_context(token, dir, &info, 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
    }

    #[test]
    fn short_words_need_context_when_ambiguous() {
        let ru_ctx = analyze_context("Я постараюсь не мешать тебе ");
        assert_eq!(
            decide_with_context("yt", Direction::ToRu, &ru_ctx, 0.0).as_deref(),
            Some("не")
        );
        assert_eq!(
            decide_with_context("lf", Direction::ToRu, &ru_ctx, 0.0).as_deref(),
            Some("да")
        );
        // z -> я needs positive Russian context; neutral/empty abstains, and
        // an English sentence blocks it.
        assert_eq!(
            decide_with_context("z", Direction::ToRu, &ru_ctx, 0.0).as_deref(),
            Some("я")
        );
        assert_eq!(
            decide_with_context("z", Direction::ToRu, &analyze_context(""), 0.0),
            None
        );
        let en_sentence = analyze_context("I like ");
        assert_eq!(
            decide_with_context("z", Direction::ToRu, &en_sentence, 0.0),
            None
        );
        let en_ctx = analyze_context("I just don't know what to ");
        assert_eq!(
            decide_with_context("vs", Direction::ToRu, &en_ctx, 0.0),
            None
        );
        assert_eq!(
            decide_with_context("vs", Direction::ToRu, &ru_ctx, 0.0).as_deref(),
            Some("мы")
        );
        assert_eq!(
            decide_with_context("hi", Direction::ToRu, &ru_ctx, 0.0),
            None
        );
    }

    #[test]
    fn valid_words_and_identifiers_are_preserved() {
        for word in [
            "hello",
            "hi",
            "ok",
            "yes",
            "no",
            "thanks",
            "привет",
            "да",
            "нет",
            "как",
            "что",
            "я",
            "мы",
            "ты",
            "github",
            "Nexora",
            "ghbDtn",
            "ghbdtn42",
            "https",
            "JSON",
            "README.md",
            "don't",
            "it's",
            "сәлем",
            "қазақ",
            "рахмет",
            "ghbdtn.com",
            "foo,bar",
            "user.name",
            "kak",
            "dela",
            "privet",
            "spasibo",
            "Ф.",
            "tls",
            "LNG",
        ] {
            for dir in [Direction::ToRu, Direction::ToEn] {
                assert_eq!(correction(word, dir), None, "{word} {dir:?}");
            }
        }
    }

    #[test]
    fn preserves_stretched_spelling_and_protects_intentional_stretches() {
        let ru_ctx = analyze_context("Яsay");
        let _ = ru_ctx;
        assert_eq!(
            correction("ghbdtttn", Direction::ToRu).as_deref(),
            Some("привееет")
        );
        assert_eq!(correction("привееет", Direction::ToEn), None);
        assert_eq!(correction("привееет", Direction::ToRu), None);
        assert_eq!(correction("cooool", Direction::ToRu), None);
    }

    #[test]
    fn detects_context_language() {
        assert!(analyze_context("I just don't know what to ").bias < -0.5);
        assert!(analyze_context("Я постараюсь ").bias > 0.5);
    }

    #[test]
    fn run_counts_short_words() {
        let mut run = Run::default();
        for (i, ch) in "lf".chars().enumerate() {
            assert_eq!(run.typed(i, i + 1, 1, ch), None);
        }
        assert_eq!(run.typed(2, 3, 1, ' '), Some(0));
        assert_eq!(run.typed(3, 4, 1, ' '), None);
    }

    #[test]
    fn helper_maps_match_tables() {
        assert_eq!(ru_to_typed("привет"), "ghbdtn");
        assert_eq!(en_to_typed("hello"), "руддщ");
    }

    #[test]
    fn illustrative_short_words() {
        let cases = [
            ("ghbdtn", Direction::ToRu, "", "привет"),
            ("руддщ", Direction::ToEn, "", "hello"),
            ("рш", Direction::ToEn, "I want to say ", "hi"),
            ("щл", Direction::ToEn, "I want to say ", "ok"),
            ("lf", Direction::ToRu, "Я хочу ", "да"),
            ("ytn", Direction::ToRu, "Я хочу ", "нет"),
            ("rfr", Direction::ToRu, "Я хочу ", "как"),
            ("xnj", Direction::ToRu, "Я хочу ", "что"),
            ("z", Direction::ToRu, "Я хочу ", "я"),
            ("ns", Direction::ToRu, "Я хочу ", "ты"),
            ("vs", Direction::ToRu, "Я хочу ", "мы"),
            ("dct", Direction::ToRu, "Я хочу ", "все"),
            ("ctqxfc", Direction::ToRu, "Я хочу ", "сейчас"),
            ("cgfcb,j", Direction::ToRu, "Я хочу ", "спасибо"),
            ("gj;fkeqcnf", Direction::ToRu, "Я хочу ", "пожалуйста"),
            ("[jhjij", Direction::ToRu, "Я хочу ", "хорошо"),
            ("k.,k.", Direction::ToRu, "", "люблю"),
        ];
        for (token, dir, ctx, want) in cases {
            assert_eq!(
                correction_context(token, dir, ctx, 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
    }

    #[test]
    fn all_caps_unknown_and_protected_identifiers() {
        for token in ["CSV", "EOF", "QXZ"] {
            assert_eq!(correction(token, Direction::ToRu), None, "{token}");
        }
        for token in ["ОГРН", "ТУ", "ОГЭ", "ПК", "ПО"] {
            assert_eq!(correction(token, Direction::ToEn), None, "{token}");
        }
        assert_eq!(correction("CD", Direction::ToRu), None);
        // Known all-caps targets still correct normally.
        assert_eq!(
            correction("GHBDTN", Direction::ToRu).as_deref(),
            Some("ПРИВЕТ")
        );
        assert_eq!(
            correction("РУДДЩ", Direction::ToEn).as_deref(),
            Some("HELLO")
        );
        assert_eq!(
            correction("DTXTH", Direction::ToRu).as_deref(),
            Some("ВЕЧЕР")
        );
        // Protected commands/identifiers stay untouched; title-case "Jq," is
        // still a prose word.
        for token in [
            "jq",
            "yq",
            "ci",
            "cd",
            "csv",
            "tsv",
            "eof",
            "eol",
            "crlf",
            "rg",
            "fd",
            "gh",
            "kubectl",
            "helm",
            "terraform",
            "ansible",
            "tmux",
            "htop",
            "curl",
            "wget",
            "grep",
            "sed",
            "awk",
            "sudo",
            "apt",
            "brew",
            "winget",
            "choco",
            "pip",
            "npm",
            "pnpm",
            "yarn",
            "bun",
            "deno",
            "node",
            "nodejs",
            "rustc",
            "cargo",
            "gcc",
            "clang",
            "cmake",
            "ninja",
            "make",
            "bash",
            "zsh",
            "pwsh",
            "powershell",
            "vim",
            "nvim",
            "emacs",
            "code",
            "git",
            "docker",
            "podman",
            "nginx",
            "apache",
            "systemctl",
            "journalctl",
            "uname",
            "whoami",
            "printenv",
            "chmod",
            "chown",
            "mkdir",
            "rmdir",
            "rsync",
            "scp",
            "vscode",
            "jetbrains",
            "intellij",
            "pycharm",
            "webstorm",
            "github",
            "gitlab",
            "bitbucket",
            "openai",
            "chatgpt",
            "codex",
            "discord",
            "telegram",
            "supabase",
            "firebase",
            "vercel",
            "netlify",
            "cloudflare",
            "postgres",
            "postgresql",
            "mysql",
            "sqlite",
            "mongodb",
            "redis",
            "json",
            "yaml",
            "toml",
            "xml",
            "html",
            "css",
            "scss",
            "sql",
            "http",
            "https",
            "api",
            "sdk",
            "cli",
            "gui",
            "ide",
            "url",
            "uri",
            "ssh",
            "tls",
            "ssl",
            "jwt",
            "utf8",
            "ascii",
            "unicode",
            "readme",
        ] {
            assert_eq!(correction(token, Direction::ToRu), None, "{token}");
        }
        assert_eq!(
            correction_context("Jq,", Direction::ToRu, "", 0.0).as_deref(),
            Some("Ой,")
        );
    }

    #[test]
    fn single_character_whitelist_and_kazakh_protection() {
        assert_eq!(correction("a", Direction::ToRu), None);
        assert_eq!(
            correction_context("a", Direction::ToRu, "Я хочу сказать ", 0.0),
            None
        );
        for (token, want) in [
            ("f", "а"),
            ("d", "в"),
            ("b", "и"),
            ("c", "с"),
            ("e", "у"),
            ("z", "я"),
            ("r", "к"),
            ("j", "о"),
        ] {
            assert_eq!(
                correction_context(token, Direction::ToRu, "Я хочу сказать ", 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
        // Shared-Cyrillic Kazakh words are protected by token and by context.
        assert_eq!(correction("ауыл", Direction::ToEn), None);
        assert_eq!(correction("туыс", Direction::ToEn), None);
        assert_eq!(
            correction_context("ауыл", Direction::ToEn, "В Казахстане говорят ", 0.0),
            None
        );
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "Бұл сөз ", 0.0),
            None
        );
        assert_eq!(correction("сәлем", Direction::ToEn), None);
    }

    #[test]
    fn code_and_shell_context_guard() {
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "$ ", 0.0),
            None
        );
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "const ", 0.0),
            None
        );
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "> ", 0.0),
            None
        );
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "echo ", 0.0),
            None
        );
        // // comments and ordinary prose still correct.
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "// ", 0.0).as_deref(),
            Some("привет")
        );
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "Я хочу сказать ", 0.0).as_deref(),
            Some("привет")
        );
    }

    #[test]
    fn context_fallback_other_cyrillic_and_unknown_recovery() {
        // Previous-sentence fallback works for non-collision words (ctqxfc is
        // not a known English word), while known-known collisions require
        // current-sentence evidence and abstain at sentence start.
        assert_eq!(
            correction_context("ctqxfc", Direction::ToRu, "Я знаю. ", 0.0).as_deref(),
            Some("сейчас")
        );
        // v10: previous-sentence Russian fallback now supports short
        // in-context collisions (e.g. "Привет! Ye" -> "Ну"), while English
        // previous/current evidence still blocks.
        assert_eq!(
            correction_context("yt", Direction::ToRu, "Я знаю. ", 0.0).as_deref(),
            Some("не")
        );
        assert_eq!(
            correction_context("yt", Direction::ToRu, "I know. ", 0.0),
            None
        );
        // Single-letter ToRu uses previous Russian-sentence fallback when it is
        // not English; an English previous sentence blocks it.
        assert_eq!(
            correction_context("Z", Direction::ToRu, "Я хочу пить. ", 0.0).as_deref(),
            Some("Я")
        );
        assert_eq!(
            correction_context("Z", Direction::ToRu, "I know. ", 0.0),
            None
        );
        assert_eq!(
            correction_context("Z", Direction::ToRu, "Я хочу ", 0.0).as_deref(),
            Some("Я")
        );
        assert_eq!(
            correction_context("yt", Direction::ToRu, "I know. ", 0.0),
            None
        );
        // Trailing punctuation in context must classify as English.
        assert_eq!(
            correction_context("цу", Direction::ToEn, "Note: ", 0.0).as_deref(),
            Some("we")
        );
        // Other non-Russian Cyrillic letters abstain for the current sentence.
        for ctx in ["Це є ", "Тут ўсё ", "Он љубав ", "Привіт, їжак "] {
            assert_eq!(
                correction_context("ghbdtn", Direction::ToRu, ctx, 0.0),
                None,
                "{ctx}"
            );
        }
        // Unknown-word recovery (strong target context, no valid FPs).
        let cases = [
            ("Frnfe", Direction::ToRu, "Мы обсудили ", "Актау"),
            ("rtlh", Direction::ToRu, "Мы обсудили ", "кедр"),
            ("фчщдщед", Direction::ToEn, "We discussed ", "axolotl"),
            ("вгслви", Direction::ToEn, "We discussed ", "duckdb"),
            (
                "шсрернщдщпн",
                Direction::ToEn,
                "We discussed ",
                "ichthyology",
            ),
            ("ьыпзфсл", Direction::ToEn, "We discussed ", "msgpack"),
            ("ьнзн", Direction::ToEn, "We discussed ", "mypy"),
            ("йуьг", Direction::ToEn, "We discussed ", "qemu"),
            ("мьцфку", Direction::ToEn, "We discussed ", "vmware"),
            ("яукщьй", Direction::ToEn, "We discussed ", "zeromq"),
            ("СВы?", Direction::ToEn, "Do you have any ", "CDs?"),
        ];
        for (token, dir, ctx, want) in cases {
            assert_eq!(
                correction_context(token, dir, ctx, 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
        // Valid unknown source words in source-language context stay intact.
        assert_eq!(
            correction_context("extensibility", Direction::ToRu, "The term ", 0.0),
            None
        );
        assert_eq!(
            correction_context("duckdb", Direction::ToRu, "We talked about ", 0.0),
            None
        );
        assert_eq!(
            correction_context("Актау", Direction::ToEn, "В словаре есть слово ", 0.0),
            None
        );
    }

    #[test]
    fn h1_url_single_letter_correction_probes() {
        let ctx = "Открой https://example.com/page ";
        for token in ["с", "и", "мы", "не", "я"] {
            assert_eq!(
                correction_context(token, Direction::ToEn, ctx, 0.0),
                None,
                "{token}"
            );
        }
        assert_eq!(
            correction_context("keys", Direction::ToRu, "Satoyama's ", 0.0),
            None
        );
        assert_eq!(
            correction_context("geek", Direction::ToRu, "Kato's ", 0.0),
            None
        );
        assert_eq!(
            correction_context("keys", Direction::ToRu, "Kato's ", 0.0),
            None
        );
    }

    #[test]
    fn h4_valid_source_words_not_rewritten() {
        assert_eq!(
            correction_context("keys", Direction::ToRu, "Kato's ", 0.0),
            None
        );
        assert_eq!(
            correction_context("geek", Direction::ToRu, "I want to say ", 0.0),
            None
        );
        assert_eq!(
            correction_context("аферу.", Direction::ToEn, "Они, ", 0.0),
            None
        );
        assert_eq!(
            correction_context("Иуды,", Direction::ToEn, "Они, ", 0.0),
            None
        );
    }

    #[test]
    fn h6_ukrainian_and_shared_cyrillic_phrases() {
        for (token, ctx) in [
            ("він", "I think "),
            ("вона", "I think "),
            ("вони", "I think "),
            ("але", "I think "),
            ("дуже", "I think "),
            ("дякую", "I think "),
            ("привіт", "I think "),
            ("Україна", "I think "),
            ("Київ", "I think "),
            ("мова", "I think "),
            ("що", ""),
            ("де", "Ол "),
        ] {
            assert_eq!(
                correction_context(token, Direction::ToEn, ctx, 0.0),
                None,
                "{token} {ctx:?}"
            );
        }
    }

    #[test]
    fn h2_more_prompt_lines_abstain() {
        for ctx in [
            "$ git log --oneline ",
            "> rm -rf ",
            "% make ",
            "# systemctl restart ",
        ] {
            assert_eq!(
                correction_context("ghbdtn", Direction::ToRu, ctx, 0.0),
                None,
                "{ctx}"
            );
        }
    }

    #[test]
    fn c1_session_and_sentence_start_collisions() {
        for (token, ctx) in [
            ("Я", "I know. "),
            ("Мы", "I know. "),
            ("Ты", "Hi!\n"),
            ("Вы", "ok\n"),
            ("Не", "Hello. "),
        ] {
            assert_eq!(
                correction_context(token, Direction::ToEn, ctx, 0.0),
                None,
                "{token} {ctx:?}"
            );
        }
        for token in ["Мы", "Ты", "Вы", "Не"] {
            assert_eq!(
                correction_context(token, Direction::ToEn, "", -0.8336),
                None,
                "{token} prior"
            );
        }
        // Required positives with current-sentence Russian context.
        for (token, want) in [("z", "я"), ("vs", "мы"), ("lf", "да"), ("ytn", "нет")] {
            assert_eq!(
                correction_context(token, Direction::ToRu, "Я хочу сказать ", 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
    }

    #[test]
    fn single_character_direction_rules() {
        // Single-character ToEn abstains for valid Russian one-letter words; only
        // the non-word letters ф/ш (and uppercase forms) map to a/A/i/I.
        for (token, want) in [("ф", "a"), ("Ф", "A"), ("ш", "i"), ("Ш", "I")] {
            assert_eq!(
                correction(token, Direction::ToEn).as_deref(),
                Some(want),
                "{token}"
            );
        }
        for token in ["Я", "В", "К", "С", "У", "И", "А", "О", "Ф.", "ы"] {
            assert_eq!(correction(token, Direction::ToEn), None, "{token}");
        }
        // Positive Russian context (current sentence) allows the eight
        // single-letter ToRu words; neutral/empty, single-letter context, or
        // English context abstain.
        for (token, want) in [
            ("d", "в"),
            ("r", "к"),
            ("c", "с"),
            ("e", "у"),
            ("f", "а"),
            ("b", "и"),
            ("j", "о"),
            ("z", "я"),
        ] {
            assert_eq!(
                correction_context(token, Direction::ToRu, "", 0.0),
                None,
                "empty {token}"
            );
            assert_eq!(
                correction_context(token, Direction::ToRu, "", -1.0),
                None,
                "empty prior {token}"
            );
            assert_eq!(
                correction_context(token, Direction::ToRu, "c ", 0.0),
                None,
                "neutral {token}"
            );
            assert_eq!(
                correction_context(token, Direction::ToRu, "Я хочу сказать ", 0.0).as_deref(),
                Some(want),
                "{token}"
            );
            assert_eq!(
                correction_context(token, Direction::ToRu, "I like ", 0.0),
                None,
                "English {token}"
            );
        }
        for token in ["a", "i", "l", "A.", "q", ".", ",", ";", "~", "c]"] {
            assert_eq!(
                correction_context(token, Direction::ToRu, "Я хочу сказать ", 0.0),
                None,
                "{token}"
            );
        }
        assert_eq!(correction_context("c!", Direction::ToRu, "", 0.0), None);
        assert_eq!(correction("a", Direction::ToRu), None);
        assert_eq!(correction("z", Direction::ToRu), None);
    }

    #[test]
    fn c2_punctuation_key_rejection_and_positives() {
        for token in [
            "[ghbdtn]",
            "ghbdtn;",
            "'ghbdtn",
            "`ghbdtn",
            "\"ghbdtn",
            "ghbdtn]",
            "ghbdtn`",
            "...",
            ".",
            "....",
            ",",
            ";",
            "~",
            "ghbdtn.eu",
            "ghbdtn.sql",
        ] {
            assert_eq!(
                correction_context(token, Direction::ToRu, "Я хочу сказать ", 0.0),
                None,
                "{token}"
            );
        }
        for (token, want) in [
            ("ghbdtn...", "привет..."),
            ("Ghbdtn!?", "Привет!?"),
            ("cgfcb,j", "спасибо"),
            ("k.,k.", "люблю"),
            ("[jhjij", "хорошо"),
            ("{jhjij.", "Хорошо."),
            ("vtyz.", "меня."),
            ("gjybvf..", "понимаю."),
        ] {
            assert_eq!(
                correction_context(token, Direction::ToRu, "Я хочу сказать ", 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
        // Internal-dot tokens are accepted only when the full target is an
        // exact known word.
        assert_eq!(correction("gk.c", Direction::ToRu).as_deref(), Some("плюс"));
    }

    #[test]
    fn h2_shell_commands_and_domain_guards() {
        for ctx in ["$ cat ", "$ curl ", "$ ls ", "$ grep ", "$ git commit -m "] {
            assert_eq!(
                correction_context("ghbdtn", Direction::ToRu, ctx, 0.0),
                None,
                "{ctx}"
            );
        }
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "Цена $5 и ", 0.0).as_deref(),
            Some("привет")
        );
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "// ", 0.0).as_deref(),
            Some("привет")
        );
        for token in [
            "ghbdtn.eu",
            "ghbdtn.us",
            "ghbdtn.au",
            "ghbdtn.sql",
            "ghbdtn.db",
            "ghbdtn.cc",
            "ghbdtn.gg",
            "ghbdtn.ru",
            "ghbdtn.com",
        ] {
            assert_eq!(correction(token, Direction::ToRu), None, "{token}");
        }
    }

    #[test]
    fn h3_all_caps_acronym_probes() {
        for token in [
            "ТУ.",
            "ПК.",
            "ПО.",
            "ИНН.",
            "ОС.",
            "РФ.",
            "СССР.",
            "ДТП",
            "Огрн",
            "Инн",
        ] {
            for ctx in ["The docs mention ", "В документе указан ", ""] {
                assert_eq!(
                    correction_context(token, Direction::ToEn, ctx, 0.0),
                    None,
                    "{token} {ctx:?}"
                );
            }
        }
        for ctx in ["", "В документе указан "] {
            assert_eq!(
                correction_context("ос", Direction::ToEn, ctx, 0.0),
                None,
                "{ctx:?}"
            );
        }
        for token in [
            "ГК", "УК", "ФЗ", "ПФ", "VS", "TV", "US", "RU", "KZ", "NPP", "FPS", "DB", "GB", "HR",
            "KB", "NS", "ECC",
        ] {
            for ctx in ["", "Мы используем "] {
                assert_eq!(
                    correction_context(token, Direction::ToRu, ctx, 0.0),
                    None,
                    "{token} {ctx:?}"
                );
            }
        }
    }

    #[test]
    fn h3_all_caps_positives_and_jq() {
        assert_eq!(
            correction("GHBDTN", Direction::ToRu).as_deref(),
            Some("ПРИВЕТ")
        );
        assert_eq!(
            correction("РУДДЩ", Direction::ToEn).as_deref(),
            Some("HELLO")
        );
        assert_eq!(
            correction("DTXTH", Direction::ToRu).as_deref(),
            Some("ВЕЧЕР")
        );
        assert_eq!(correction("jq", Direction::ToRu), None);
        assert_eq!(
            correction_context("Jq,", Direction::ToRu, "", 0.0).as_deref(),
            Some("Ой,")
        );
    }

    #[test]
    fn h4_unknown_fallback_source_validity() {
        assert_eq!(
            correction_context(
                "аферу.",
                Direction::ToEn,
                "Насколько мне известно, он не был втянут в эту ",
                0.0
            ),
            None
        );
        assert_eq!(
            correction_context("Иуды,", Direction::ToEn, "Они, ", 0.0),
            None
        );
        assert_eq!(
            correction_context("geek", Direction::ToRu, "Я хочу сказать ", 0.0),
            None
        );
        assert_eq!(
            correction_context("ghbdtttn", Direction::ToRu, "", 0.0).as_deref(),
            Some("привееет")
        );
    }

    #[test]
    fn c2_recovered_unknown_punctuation_key_forms() {
        let cases = [
            ("[jlzxbv", "людей, которых называют ", "ходячим"),
            ("gjcnb;tyb..", "это первый шаг на пути к ", "постижению."),
            (",f[dfkmcndf.", "Я до смерти устал от его ", "бахвальства."),
            (":fyfjpty", "Мы обсудили ", "Жанаозен"),
            ("{hjvnfe", "Мы обсудили ", "Хромтау"),
        ];
        for (token, ctx, want) in cases {
            assert_eq!(
                correction_context(token, Direction::ToRu, ctx, 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
        // Impossible punctuation corruptions remain rejected.
        for token in [
            "[ghbdtn]",
            "ghbdtn;",
            "'ghbdtn",
            "`ghbdtn",
            "\"ghbdtn",
            "ghbdtn]",
            "ghbdtn`",
            "ghbdtn.eu",
            "ghbdtn.sql",
        ] {
            assert_eq!(
                correction_context(token, Direction::ToRu, "Я хочу сказать ", 0.0),
                None,
                "{token}"
            );
        }
    }

    #[test]
    fn n1_residual_punctuation_corruption_probes() {
        for (token, ctx) in [
            ("[ghbdt", ""),
            ("ghb'dtn", "Я хочу сказать "),
            ("\"[jhjij", ""),
            ("gjcnb;tyb", ""),
            ("[fkkty[", "Я хочу сказать "),
            ("c]", "Я хочу сказать "),
            ("d]", "Я хочу сказать "),
            ("c`", "Я хочу сказать "),
            ("c!", ""),
        ] {
            assert_eq!(
                correction_context(token, Direction::ToRu, ctx, 0.0),
                None,
                "{token} {ctx:?}"
            );
        }
        let positives = [
            ("[jlzxbv", "людей, которых называют ", "ходячим"),
            ("gjcnb;tyb..", "это первый шаг на пути к ", "постижению."),
            (",f[dfkmcndf.", "Я до смерти устал от его ", "бахвальства."),
            (":fyfjpty", "Мы обсудили ", "Жанаозен"),
            ("{hjvnfe", "Мы обсудили ", "Хромтау"),
        ];
        for (token, ctx, want) in positives {
            assert_eq!(
                correction_context(token, Direction::ToRu, ctx, 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
    }

    #[test]
    fn n2_single_toru_needs_russian_context() {
        assert_eq!(correction_context("z", Direction::ToRu, "", 0.0), None);
        assert_eq!(correction_context("z", Direction::ToRu, "", -1.0), None);
        assert_eq!(correction_context("c", Direction::ToRu, "C ", 0.0), None);
        assert_eq!(correction_context("c", Direction::ToRu, "c ", 0.0), None);
        assert_eq!(correction_context("c!", Direction::ToRu, "", 0.0), None);
        assert_eq!(
            correction_context("z", Direction::ToRu, "Я хочу сказать ", 0.0).as_deref(),
            Some("я")
        );
    }

    #[test]
    fn n3_over_broad_guards_recovered_positives() {
        assert_eq!(
            correction_context("рук", Direction::ToEn, "I took her by the ", 0.0).as_deref(),
            Some("her")
        );
        assert_eq!(
            correction_context("Ру", Direction::ToEn, "I saw ", 0.0).as_deref(),
            Some("He")
        );
        assert_eq!(
            correction_context("Ищи", Direction::ToEn, "Look, ", 0.0).as_deref(),
            Some("Bob")
        );
        assert_eq!(
            correction_context("ем", Direction::ToEn, "I watch ", 0.0).as_deref(),
            Some("tv")
        );
        assert_eq!(
            correction_context("here", Direction::ToRu, "Он положил это ", 0.0).as_deref(),
            Some("руку")
        );
        assert_eq!(
            correction_context("tv", Direction::ToRu, "Я смотрю ", 0.0).as_deref(),
            Some("ем")
        );
        assert_eq!(
            correction("GJL}TPL", Direction::ToRu).as_deref(),
            Some("ПОДЪЕЗД")
        );
        assert_eq!(
            correction("HFPHF<JNXBR", Direction::ToRu).as_deref(),
            Some("РАЗРАБОТЧИК")
        );
        assert_eq!(
            correction("NF<KBWF", Direction::ToRu).as_deref(),
            Some("ТАБЛИЦА")
        );
        assert_eq!(correction("to`", Direction::ToRu).as_deref(), Some("ещё"));
        assert_eq!(correction("TO~", Direction::ToRu).as_deref(), Some("ЕЩЁ"));
        // C1 sentence-start collisions stay blocked.
        assert_eq!(
            correction_context("Мы", Direction::ToEn, "I know. ", 0.0),
            None
        );
        assert_eq!(
            correction_context("Ты", Direction::ToEn, "Hi!\n", 0.0),
            None
        );
        assert_eq!(
            correction_context("Не", Direction::ToEn, "Hello. ", 0.0),
            None
        );
    }

    #[test]
    fn n4_n5_residual_protections() {
        for (token, ctx) in [
            ("ПП", "The docs mention "),
            ("ПП", "I think "),
            ("рф", "The docs mention "),
            ("Рф", "The docs mention "),
            ("рф", ""),
            ("Рф", ""),
            ("огрн", ""),
            ("огрн", "The docs mention "),
            ("Иуде", "Они, "),
            ("Иуде", "Я думаю, что "),
        ] {
            assert_eq!(
                correction_context(token, Direction::ToEn, ctx, 0.0),
                None,
                "{token} {ctx:?}"
            );
        }
        for token in ["xfce", "fps", "db", "gb", "hr", "kb", "jc"] {
            assert_eq!(
                correction_context(token, Direction::ToRu, "Я хочу сказать ", 0.0),
                None,
                "{token}"
            );
        }
    }

    #[test]
    fn n6_windows_and_unix_prompts_guard() {
        for ctx in [
            "PS> ",
            "PS> dir ",
            "C:\\> ",
            "C:\\> dir ",
            "user@host:~$ ",
            "user@host:~$ ls ",
            "[user@host dir]$ ",
            "PS C:\\Users\\foo> ",
        ] {
            assert_eq!(
                correction_context("ghbdtn", Direction::ToRu, ctx, 0.0),
                None,
                "{ctx}"
            );
        }
    }

    #[test]
    fn h3_recovered_title_name_unknowns() {
        assert_eq!(
            correction_context("Фтнф", Direction::ToEn, "We discussed ", 0.0).as_deref(),
            Some("Anya")
        );
        assert_eq!(
            correction_context("Лщаш", Direction::ToEn, "She mentioned ", 0.0).as_deref(),
            Some("Kofi")
        );
        // Short Title-case Russian abbreviations still abstain.
        for (token, ctx) in [
            ("Огрн", "The docs mention "),
            ("Огрн", "В документе указан "),
            ("Огрн", ""),
            ("Инн", "The docs mention "),
            ("Инн", ""),
        ] {
            assert_eq!(
                correction_context(token, Direction::ToEn, ctx, 0.0),
                None,
                "{token} {ctx:?}"
            );
        }
    }

    #[test]
    fn h6_shared_cyrillic_short_words() {
        for (token, ctx) in [
            ("ер", ""),
            ("ер", "Ол "),
            ("ви", "I think "),
            ("ти", "I think "),
            ("що", "I think "),
            ("де", "I think "),
            ("це", "I think "),
            ("як", "I think "),
            ("але", "I think "),
            ("дуже", "I think "),
        ] {
            assert_eq!(
                correction_context(token, Direction::ToEn, ctx, 0.0),
                None,
                "{token} {ctx:?}"
            );
        }
    }

    #[test]
    fn l1_length_eligibility_and_unicode_punctuation() {
        let letters32 = "a".repeat(32);
        let letters33 = "a".repeat(33);
        assert!(layout::map_core(&letters32, Direction::ToRu).is_some());
        assert!(layout::map_core(&letters33, Direction::ToRu).is_none());
        assert_eq!(
            correction_context("ghbdtn…", Direction::ToRu, "", 0.0).as_deref(),
            Some("привет…")
        );
        assert_eq!(
            correction_context("ghbdtn—", Direction::ToRu, "", 0.0).as_deref(),
            Some("привет—")
        );
        assert_eq!(correction("—", Direction::ToRu), None);
    }

    #[test]
    fn trailing_punctuation_runs_preserve_core_and_suffix() {
        let cases = [
            ("ghbdtn...", Direction::ToRu, "привет..."),
            ("Ghbdtn...", Direction::ToRu, "Привет..."),
            ("ghbdtn!!!", Direction::ToRu, "привет!!!"),
            ("ghbdtn???", Direction::ToRu, "привет???"),
            ("ghbdtn,.", Direction::ToRu, "привет,."),
            ("ghbdtn,,", Direction::ToRu, "привет,,"),
            ("ghbdtn!!", Direction::ToRu, "привет!!"),
            ("ghbdtn!?", Direction::ToRu, "привет!?"),
            ("Ghbdtn!?", Direction::ToRu, "Привет!?"),
            ("ghbdtn..", Direction::ToRu, "привет.."),
            ("ghbdtn.", Direction::ToRu, "привет."),
            ("ghbdtn!", Direction::ToRu, "привет!"),
            ("ghbdtn?", Direction::ToRu, "привет?"),
            ("ghbdtn,", Direction::ToRu, "привет,"),
            ("ghbdtn...?", Direction::ToRu, "привет...?"),
            ("k.,k...", Direction::ToRu, "люблю.."),
            ("k.,k..", Direction::ToRu, "люблю."),
            ("k.,k.", Direction::ToRu, "люблю"),
            ("руддщ...", Direction::ToEn, "hello..."),
            ("Руддщ...", Direction::ToEn, "Hello..."),
            ("руддщ!!!", Direction::ToEn, "hello!!!"),
            ("руддщ?", Direction::ToEn, "hello?"),
        ];
        for (token, dir, want) in cases {
            assert_eq!(correction(token, dir).as_deref(), Some(want), "{token}");
        }
        // The original regression: multiple trailing dots must never be
        // mapped into invented ю letters.
        assert_ne!(
            correction("ghbdtn...", Direction::ToRu).as_deref(),
            Some("приветюю.")
        );

        let ctx_cases = [
            ("gjybvf..", "Я не ", "понимаю."),
            ("levf.,", "Я ", "думаю,"),
            ("vtyz.", "У тебя не хватает терпения на ", "меня."),
            ("ctvm..", "Он должен был содержать большую ", "семью."),
            ("hf,jnf.", "Я горжусь тем, что ", "работаю"),
        ];
        for (token, ctx, want) in ctx_cases {
            assert_eq!(
                correction_context(token, Direction::ToRu, ctx, 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
        assert_eq!(correction("hello...", Direction::ToRu), None);
        assert_eq!(correction("ghbdtn...", Direction::ToEn), None);
    }

    #[test]
    fn punctuation_keys_and_trailing_punctuation() {
        let cases = [
            (
                "vtyz.",
                Direction::ToRu,
                "У тебя не хватает терпения на ",
                "меня.",
            ),
            ("gjybvf..", Direction::ToRu, "Я не ", "понимаю."),
            ("levf.,", Direction::ToRu, "Я ", "думаю,"),
            (
                "ctvm..",
                Direction::ToRu,
                "Он должен был содержать большую ",
                "семью.",
            ),
            ("k.,k..", Direction::ToRu, "Я тебя больше не ", "люблю."),
            ("ghbdtn,", Direction::ToRu, "Я хочу сказать ", "привет,"),
            ("nt[", Direction::ToRu, "Он один из ", "тех"),
            ("t`", Direction::ToRu, "Я знаю ", "её"),
        ];
        for (token, dir, ctx, want) in cases {
            assert_eq!(
                correction_context(token, dir, ctx, 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
        // Valid English words with sentence punctuation are never treated as
        // a Russian trailing-ю key when the context is English.
        assert_eq!(
            correction_context(
                "bye.",
                Direction::ToRu,
                "It is high time we said good-",
                0.0
            ),
            None
        );
        assert_eq!(correction("ghbdtn.com", Direction::ToRu), None);
        assert_eq!(correction("user.name", Direction::ToRu), None);
        assert_eq!(correction("foo,bar", Direction::ToRu), None);
    }

    #[test]
    fn wrong_layout_context_is_understood() {
        assert!(analyze_context("Z gjcnfhf.cm ").bias > 0.4);
        assert_eq!(
            correction_context("yt", Direction::ToRu, "Z gjcnfhf.cm ", 0.0).as_deref(),
            Some("не")
        );
        assert!(analyze_context("Вуызшеу ").bias < -0.4);
    }

    #[test]
    fn transliteration_and_short_collision_guards() {
        for word in [
            "privet", "kak", "dela", "spasibo", "horosho", "poka", "lyublyu", "net", "da",
        ] {
            assert_eq!(
                correction_context(word, Direction::ToRu, "Я хочу сказать ", 0.0),
                None,
                "{word}"
            );
        }
        // "yf" transliterates to a rare interjection under old options, but is
        // an ordinary wrong-layout bigram for "на".
        assert_eq!(
            correction_context("yf", Direction::ToRu, "Я хочу сказать ", 0.0).as_deref(),
            Some("на")
        );
        // Mixed Cyrillic + intentional transliteration must remain protected.
        assert_eq!(
            correction_context("rybu", Direction::ToRu, "Я хочу ", 0.0),
            None
        );
        assert_eq!(
            correction_context("uj", Direction::ToRu, "Я хочу ", 0.0),
            None
        );
        // Single-character ToEn maps only non-word Russian letters; Cyrillic
        // single-letter words (Я, etc.) and "Ф." with punctuation still abstain.
        assert_eq!(correction_context("Ф.", Direction::ToEn, "", 0.0), None);
        assert_eq!(
            correction_context("Ш", Direction::ToEn, "", 0.0).as_deref(),
            Some("I")
        );
        let empty = analyze_context("");
        assert_eq!(
            decide_with_context("Я", Direction::ToEn, &empty, -1.0),
            None
        );
    }

    #[test]
    fn run_limits_counts_to_33() {
        let mut run = Run::default();
        for i in 0..33 {
            assert_eq!(run.typed(i, i + 1, 1, 'a'), None);
        }
        assert_eq!(run.typed(33, 34, 1, ' '), Some(0));
        let mut run = Run::default();
        for i in 0..34 {
            assert_eq!(run.typed(i, i + 1, 1, 'a'), None);
        }
        assert_eq!(run.typed(34, 35, 1, ' '), None);
        let mut run = Run::default();
        for i in 0..3 {
            assert_eq!(run.typed(i, i + 1, 0, 'a'), None);
        }
        assert_eq!(run.typed(3, 4, 0, ' '), None);
    }
    #[test]
    fn r3_1_punctuation_key_unknown_corruptions_rejected() {
        for token in [
            "\"[jhjij.",
            "'[jhjij.",
            "[[jhjij",
            "[[jhji",
            "'gjcnb;tybt",
            "\"gjcnb;tybt",
            "\"nf,kbw",
            "\"gj;fkeqcn",
            "[vty",
            "[hf,j",
            ";yj",
            "gjy;bvf.",
            "gjv;bvf.",
            "hf,,jnf",
            ";fyf;jpty",
            "((ghbdtn))",
            "\"'ghbdtn",
            "..",
        ] {
            for ctx in ["", "Я хочу сказать "] {
                assert_eq!(
                    correction_context(token, Direction::ToRu, ctx, 0.0),
                    None,
                    "{token} {ctx:?}"
                );
            }
        }
    }

    #[test]
    fn r3_1_punctuation_key_positives_preserved() {
        let cases = [
            ("[jlzxbv", "людей, которых называют ", "ходячим"),
            ("gjcnb;tyb..", "это первый шаг на пути к ", "постижению."),
            (",f[dfkmcndf.", "Я до смерти устал от его ", "бахвальства."),
            (":fyfjpty", "Мы обсудили ", "Жанаозен"),
            ("{hjvnfe", "Мы обсудили ", "Хромтау"),
            ("cgfcb,j", "Я хочу сказать ", "спасибо"),
            ("k.,k.", "", "люблю"),
            ("[jhjij", "Я хочу сказать ", "хорошо"),
            ("{jhjij.", "Я хочу сказать ", "Хорошо."),
            ("vtyz.", "У тебя не хватает терпения на ", "меня."),
            ("gjybvf..", "Я не ", "понимаю."),
            ("ghbdtn...", "", "привет..."),
            ("gk.c", "", "плюс"),
            ("to`", "Я хочу сказать ", "ещё"),
            ("t`", "Я знаю ", "её"),
        ];
        for (token, ctx, want) in cases {
            assert_eq!(
                correction_context(token, Direction::ToRu, ctx, 0.0).as_deref(),
                Some(want),
                "{token}"
            );
        }
    }

    #[test]
    fn r3_2_russian_abbreviations_stay_protected() {
        for variants in [
            ["ндфл", "Ндфл", "НДФЛ"],
            ["рсфср", "Рсфср", "РСФСР"],
            ["сср", "Сср", "ССР"],
            ["фз", "Фз", "ФЗ"],
            ["гк", "Гк", "ГК"],
            ["ук", "Ук", "УК"],
            ["мгу", "Мгу", "МГУ"],
            ["мфц", "Мфц", "МФЦ"],
        ] {
            for token in variants {
                for ctx in ["", "The docs mention "] {
                    assert_eq!(
                        correction_context(token, Direction::ToEn, ctx, 0.0),
                        None,
                        "{token} {ctx:?}"
                    );
                }
            }
        }
        for token in [
            "ндс",
            "НДС",
            "вуз",
            "Вуз",
            "егэ",
            "огэ",
            "гиа",
            "инн",
            "снилс",
            "ооо",
            "мчс",
            "мвд",
            "фсб",
            "ржд",
            "вшэ",
            "мфти",
            "мифи",
            "спбгу",
            "кфу",
            "гибдд",
            "снилс",
        ] {
            for ctx in ["", "The docs mention "] {
                assert_eq!(
                    correction_context(token, Direction::ToEn, ctx, 0.0),
                    None,
                    "{token} {ctx:?}"
                );
            }
        }
    }

    #[test]
    fn r3_3_prompt_variants_and_currency_prose() {
        for ctx in [
            "(venv) user@host:~$ ",
            "(venv) user@host:~$ ls ",
            "~/projects$ ",
            "~/ $ ",
            ">>> ",
            ">>> print(",
            "λ ",
        ] {
            assert_eq!(
                correction_context("ghbdtn", Direction::ToRu, ctx, 0.0),
                None,
                "{ctx}"
            );
        }
        // Ordinary English prose without meta/technical cues still recovers
        // an implausible wrong-layout Latin string to a frequent Russian word;
        // meta/technical English context (wrong-layout string / typed / shell)
        // is guarded separately.
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "The price is $5 and ", 0.0).as_deref(),
            Some("привет")
        );
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "Цена $5 и ", 0.0).as_deref(),
            Some("привет")
        );
        assert_eq!(
            correction_context("ghbdtn", Direction::ToRu, "// ", 0.0).as_deref(),
            Some("привет")
        );
    }

    #[test]
    fn r3_5_empty_context_name_inflections_stay_protected() {
        assert_eq!(correction_context("Иуде", Direction::ToEn, "", 0.0), None);
        assert_eq!(correction_context("Иуду", Direction::ToEn, "", 0.0), None);
        assert_eq!(correction_context("иуду", Direction::ToEn, "", 0.0), None);
        // English context still recovers the wrong-layout English word.
        assert_eq!(
            correction_context(
                "иуде",
                Direction::ToEn,
                "Please make certain your seat ",
                0.0
            )
            .as_deref(),
            Some("belt")
        );
        // H4/C1 protections remain in force.
        assert_eq!(
            correction_context("аферу.", Direction::ToEn, "Они, ", 0.0),
            None
        );
        assert_eq!(
            correction_context("Иуды,", Direction::ToEn, "Они, ", 0.0),
            None
        );
        assert_eq!(
            correction_context("geek", Direction::ToRu, "I want to say ", 0.0),
            None
        );
        assert_eq!(
            correction_context("Мы", Direction::ToEn, "I know. ", 0.0),
            None
        );
        assert_eq!(
            correction_context("Ты", Direction::ToEn, "Hi!\n", 0.0),
            None
        );
        assert_eq!(
            correction_context("Не", Direction::ToEn, "Hello. ", 0.0),
            None
        );
    }
}

#[cfg(test)]
mod role_permission_tests {
    use super::*;
    #[test]
    fn finite_grammar_and_neutral_receipts_are_not_lexicon_entries() {
        for (lang, dir, letters) in [
            (Lang::En, Direction::ToRu, "abcdefghijklmnopqrstuvwxyz"),
            (Lang::Ru, Direction::ToEn, tables::RU_ALPHA),
        ] {
            for c in letters.chars() {
                let raw = c.to_string();
                let Some(m) = layout::map_core(&raw, dir) else {
                    continue;
                };
                let allowed = match dir {
                    Direction::ToRu => "drcefbjz".contains(c),
                    Direction::ToEn => "фш".contains(c),
                };
                assert_eq!(grammar_pair(&m, dir), allowed);
                assert!(tables::lexicon(lang).lookup(&raw).is_none());
                let (d, ev) = burst_observe(&raw, dir, "", 0.0);
                assert!(ev != BurstEvidence::Anchor);
                if let BurstEvidence::Await(g) = ev {
                    assert_eq!(g, 0);
                    assert!(allowed);
                    assert_eq!(d.action, Action::Keep);
                }
                if !allowed {
                    assert_eq!(d.action, Action::Keep);
                }
            }
        }
    }
    #[test]
    fn soft_context_no_callback_before_or_after_literal_ranking() {
        let mut info = context::prepare_context("We should write this down ").info;
        info.technical_domain_cue = true;
        for token in ["ырщкт", "ырщкт!", "ф", "ыееещф", "сщккусе"] {
            for prior in [-1., 0., 1.] {
                let never =
                    |_: &str| -> Option<f64> { panic!("soft context queried personal target") };
                let a = decide_parts(
                    token,
                    Direction::ToEn,
                    None,
                    &info,
                    prior,
                    Trigger::Boundary,
                    PersonalMode::Bias(&never),
                );
                let b = decide_parts(
                    token,
                    Direction::ToEn,
                    None,
                    &info,
                    prior,
                    Trigger::Boundary,
                    PersonalMode::Disabled,
                );
                assert_eq!(
                    (a.action, a.output, a.reason),
                    (b.action, b.output, b.reason)
                );
                assert!(!a.features.typo_corrected);
            }
        }
    }
    #[test]
    fn hard_command_never_issues_receipt_or_calls_personal() {
        let mut info = context::prepare_context("These words belong here ").info;
        info.command_argument = true;
        let mut receipt = BurstEvidence::None;
        let never = |_: &str| -> Option<f64> { panic!("hard context queried personal preference") };
        let d = decide_parts_observed(
            "z",
            Direction::ToRu,
            None,
            &info,
            0.0,
            Trigger::Boundary,
            PersonalMode::Bias(&never),
            Some(&mut receipt),
        );
        assert_eq!(d.action, Action::Keep);
        assert_eq!(d.output, "z");
        assert!(receipt == BurstEvidence::None);
    }
}

#[cfg(test)]
mod r3_authority_tests {
    use super::*;

    #[test]
    fn shared_spelling_is_only_an_ordinary_direct_literal() {
        // "машина" is independently selected shared Cyrillic vocabulary; raw is its physical Latin layout.
        for (word, raw, context, expected) in [
            ("машина", "vfibyf", "Я вижу слово ", "машина"),
            ("ой", "Jq,", "", "Ой,"),
        ] {
            assert!(kazakh::is_protected_word(word));
            assert!(roles::evidence(Lang::Ru, word).is_some_and(|e| e.empirical && e.denied == 0));
            let p = context::prepare_context(context);
            let never = |_: &str| -> Option<f64> {
                panic!("consulted preference for shared protected target")
            };
            for pm in [PersonalMode::Disabled, PersonalMode::Bias(&never)] {
                let mut ev = BurstEvidence::None;
                let d = decide_parts_observed(
                    raw,
                    Direction::ToRu,
                    Some(&p),
                    &p.info,
                    0.,
                    Trigger::Boundary,
                    pm,
                    Some(&mut ev),
                );
                assert_eq!((d.action, d.output.as_str()), (Action::Replace, expected));
                assert!(!d.features.typo_corrected);
                assert!(ev == BurstEvidence::None);
            }
        }
        for (raw, ctx, dir) in [
            ("машина", "This is a sentence ", Direction::ToEn),
            ("қала", "", Direction::ToEn),
            ("jq", "", Direction::ToRu),
            ("vfibyf", "Қазір ", Direction::ToRu),
            ("vfibyf", "password: ", Direction::ToRu),
            ("obj.vfibyf", "", Direction::ToRu),
            ("vfibyf", "git checkout -- ", Direction::ToRu),
        ] {
            let p = context::prepare_context(ctx);
            let never = |_: &str| -> Option<f64> { panic!("hard context callback") };
            let mut ev = BurstEvidence::None;
            let d = decide_parts_observed(
                raw,
                dir,
                Some(&p),
                &p.info,
                0.,
                Trigger::Boundary,
                PersonalMode::Bias(&never),
                Some(&mut ev),
            );
            assert_eq!((d.action, d.output.as_str()), (Action::Keep, raw), "{raw}");
            assert!(ev == BurstEvidence::None);
        }
        let p = context::prepare_context("Я вижу слово ");
        let mut soft = p.info;
        soft.sentence_technical_cue = true;
        let d = decide_parts(
            "vfibyf",
            Direction::ToRu,
            None,
            &soft,
            0.,
            Trigger::Boundary,
            PersonalMode::Disabled,
        );
        assert_eq!(d.action, Action::Keep);
    }

    #[test]
    fn derived_spelling_cannot_borrow_a_forbidden_canonical_destination() {
        // Authored physical mappings for protected canonical bases in each direction.
        for (word, dir, ctx) in [
            ("мааашина", Direction::ToRu, "Снова напишем слово "),
            ("машииина", Direction::ToRu, "Снова напишем слово "),
            ("sssudo", Direction::ToEn, "We should write this down "),
            ("chmoood", Direction::ToEn, "We should write this down "),
        ] {
            let src = word
                .chars()
                .map(|c| {
                    layout::map_char(
                        c,
                        if dir == Direction::ToRu {
                            Direction::ToEn
                        } else {
                            Direction::ToRu
                        },
                    )
                    .unwrap()
                })
                .collect::<String>();
            let (d, ev) = burst_observe(&src, dir, ctx, 0.);
            assert_ne!(d.output, word, "{word} acquired regularization authority");
            assert!(ev == BurstEvidence::None);
        }
    }
}


#[cfg(test)]
mod r3_technical_tests {
    use super::*;
    #[test]
    fn hard_technical_words_have_input_authority_independent_of_membership() {
        for word in [
            "argv",
            "stdout",
            "openssl",
            "chown",
            "rsync",
            "kubectl",
            "systemctl",
        ] {
            assert!(roles::hard_word(word));
            for raw in [word.to_owned(), format!("{word},")] {
                let p = context::prepare_context("Он сказал сегодня слово ");
                let never = |_: &str| -> Option<f64> { panic!("hard token reached preference") };
                let mut ev = BurstEvidence::None;
                let d = decide_parts_observed(
                    &raw,
                    Direction::ToRu,
                    Some(&p),
                    &p.info,
                    0.0,
                    Trigger::Boundary,
                    PersonalMode::Bias(&never),
                    Some(&mut ev),
                );
                assert_eq!(
                    (d.action, d.output.as_str(), d.reason),
                    (Action::Keep, raw.as_str(), "protected_identifier"),
                    "{raw}"
                );
                assert!(ev == BurstEvidence::None);
            }
            let src = layout::map_string(word, Direction::ToRu).unwrap();
            for ctx in [
                "Today I can write the complete sentence ",
                "git checkout -- ",
            ] {
                let (d, ev) = burst_observe(&src, Direction::ToEn, ctx, 0.);
                assert_ne!(d.output, word);
                assert!(ev == BurstEvidence::None);
            }
        }
    }
}

#[cfg(test)]
mod r4_prior_tests {
    use super::*;

    #[test]
    fn ordinary_nonshared_uses_its_actual_prior() {
        // Physical English output is not a shared RU/KZ destination. Its
        // documented support feature must still respond to the actual prior.
        let raw = layout::map_string("paint", Direction::ToRu).unwrap();
        let left = "They chose the ";
        let p = context::prepare_context(left);
        let mut support = Vec::new();
        for prior in [-1., 0., 1.] {
            let (d, _) = burst_observe(&raw, Direction::ToEn, left, prior);
            assert_eq!(d.output, "paint");
            assert_eq!(
                d.features.support,
                effective_support(&p.info, prior, Direction::ToEn) as f32
            );
            support.push(d.features.support);
        }
        assert!(support[0] > support[1] && support[1] > support[2]);
    }

    #[test]
    fn shared_prior_veto_is_monotone_on_authored_spellings() {
        for (raw, expected) in [("vfibyf", "машина"), ("fkvf", "алма")] {
            for left in ["музей forest. ", "школа bridge. "] {
                let info = context::prepare_context(left);
                assert!(effective_support(&info.info, 0., Direction::ToRu) < 0.);
                assert!(effective_support(&info.info, 1., Direction::ToRu) >= 0.);
                for prior in [
                    -1.0,
                    0.,
                    0.25,
                    0.5,
                    0.75,
                    1.,
                    f32::NAN,
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                ] {
                    let (d, r) = burst_observe(raw, Direction::ToRu, left, prior);
                    assert_eq!((d.action, d.output.as_str()), (Action::Keep, raw));
                    assert!(r == BurstEvidence::None);
                }
            }
            for prior in [-1., 0., 1.] {
                let (d, r) = burst_observe(raw, Direction::ToRu, "сегодня мы пишем слова ", prior);
                assert_eq!(d.output, expected);
                assert!(r == BurstEvidence::None);
                let (d, _) = burst_observe(raw, Direction::ToRu, "These are normal words ", prior);
                assert_eq!(d.output, raw);
            }
            for (prior, output) in [(-1., raw), (0., expected), (1., expected)] {
                let (d, _) = burst_observe(raw, Direction::ToRu, "", prior);
                assert_eq!(d.output, output);
            }
        }
    }
}
