# LNG v10 Public Acceptance Regression Suite

Owner: independent EVAL-OWNER for LNG v10. Baseline: `768e670cda236d718dcb90c4c6985c7c8dd33bf5` (v9.0.1).

This suite is a permanent, public acceptance regression gate for the v10
correction behavior. It is independent of the correction implementers and
drives only the public `lng_core` API (`lng_core::correction_context` and
`lng_core::Session`). There is no token allowlist, engine hook, or private
module access in the test harness.

## Files

| File | Purpose |
| --- | --- |
| `tests/v10_acceptance.tsv` | 293 authored acceptance rows with explicit metadata |
| `crates/lng-core/tests/v10_acceptance.rs` | Rust integration test reading the TSV |
| `tools/v10_eval/build_acceptance.py` | Reproducible authoring script for the TSV |
| `tools/v10_eval/timing_harness.rs` | Generic timing/count harness (no dataset rows) |
| `tools/v10_eval/report_baseline.py` | Generic lng-eval/timing report summarizer |

## Schema

UTF-8 TSV with `#` header:

`id  category  dir  token  context_before  context_after  expected  flags  session_group`

- `dir`: `ToRu` (active EN layout, target RU) or `ToEn` (active RU, target EN).
- `expected`: literal expected token, `@unchanged` (correction must return
  `None` or leave the token unchanged), or `A|B` alternatives. Alternatives are
  used only for the under-evidenced `ghvdtn` rows: literal mapping `прмвет` or
  abstention is allowed, but typo completion to `привет` without strong Russian
  evidence fails.
- `flags`: comma-separated metadata including `required`, `positive`,
  `negative`, `guard`, `ambiguous`, `quoted`, `code`, `config`, `url`, `path`,
  `email`, `secret`, `identifier`, `formula`, `typo`, `boundary`,
  `caret_truncated`, `rapid_continuation`, `sequential`, `case_preserve`,
  `ascii_apostrophe`, `mixed_language`, `slang`, `profanity`, `abbreviation`,
  `name`, `elongation`.
- `session_group`: `fresh` rows call `correction_context(token, dir, before, 0.0)`
  independently. Non-`fresh` rows share a `Session` per group: the test uses
  `session.prior()` for `correction_context`, then calls
  `session.observe(before, observed)` in TSV order, covering rapid continuation
  and sequential session-prior behavior.

## Composition

293 rows across 23 semantic categories: 102 positive/target rows, 188 negative
rows, and 3 ambiguity-guard rows; 40 rows carry the `required` flag.

| Category | Rows |
| --- | ---: |
| `example_rsh_hi` | 10 |
| `example_cfg_sap` | 14 |
| `example_ye_nu` | 11 |
| `example_apostrophe_n_et` | 9 |
| `example_bracket_p_hz` | 9 |
| `example_jr_ok` | 11 |
| `example_ghbdtn_privet` | 17 |
| `example_ruddsh_hello` | 12 |
| `example_ghvdtn_typo` | 9 |
| `layout_typo_correction` | 13 |
| `same_layout_typo_negative` | 9 |
| `name_slang_elongation_negative` | 11 |
| `punctuation_quotes_separators` | 13 |
| `suffix_identifier_guard` | 12 |
| `mixed_language` | 16 |
| `slang_abbrev` | 35 |
| `slang_english` | 32 |
| `guards_code_config` | 15 |
| `guards_url_path_email` | 11 |
| `guards_secret_formula` | 9 |
| `boundary_behavior` | 3 |
| `rapid_continuation` | 10 |
| `caret_truncated` | 2 |

Coverage includes both directions, lower/title/caps case preservation, trailing
punctuation `.,!?`, quotes (ASCII, guillemets, single quotes), brackets,
separators (em dash, ellipsis), suffixes/identifiers, caret-truncated prefixes,
sequential sessions, mixed-language token context (valid English tokens in
Russian prose, valid Russian tokens in English prose, wrong-layout targets in
mixed context), required slang/profanity/abbreviations (`хз, чд, спс, пж, бл,
мб, ок, ща, эт, сап, hi, lol, wtf, idk, ngl, fr, bruh, gg, afk`) with valid and
ambiguous negative twins, wrong-layout+typo operations (omission, adjacent
substitution, transposition, extra letter), and same-layout typo/name/slang/
elongation negatives. `'n` uses ASCII U+0027 (asserted by the builder).

Isolated ordinary chat input and ambiguous isolated tokens are tested separately
(see the adjudication note below): unambiguous isolated `руддщ -> hello` and
`ghbdtn -> привет` are positive/required rows; isolated ambiguous `рш`, `ye`,
`jr`, `'n`, `[p` remain negative rows, and isolated `ghvdtn` remains an
alternative guard (`прмвет` literal or abstain, never hallucinated typo fix).


## Isolated-token adjudication (follow-up)

The user mandate lists `руддщ -> hello` and `ghbdtn -> привет` as ordinary chat
input and requires isolated ordinary chat input to be tested separately from
ambiguous contexts. v9.0.1 baseline converts both isolated tokens on the
unambiguous physical mapping (`руддщ -> hello`, `ghbdtn -> привет`, verified
with the v9 `lng-eval` binary and the acceptance harness). Therefore row
`example_ruddsh_hello-009` was adjudicated from a negative to a required
positive (`expected=hello`, flags `required,positive,isolated`, no
`baseline_v9_known_miss`), and an isolated required positive
`example_ghbdtn_privet-017` (`ghbdtn -> привет`) was added. Missing isolated
ambiguous negative rows for `jr` and `[p` were also added (v9 abstains on both).

Principled boundary:

- **Unambiguous isolated wrong-layout words** (`руддщ -> hello`,
  `ghbdtn -> привет`): physical map yields a common target-language word and
  the source string is not a valid source-language word/name/abbreviation;
  context-free correction is expected.
- **Isolated ambiguous tokens stay negatives**: `рш` (short Cyrillic letters /
  `ms` vs `hi`), `ye`/`Ye` (English archaic article/name), `jr` (English name
  suffix `Jr`/`jr`), `'n` (apostrophe / `Rock 'n' roll`), `[p` (punctuation-key
  bracket/code fragment), and `ghvdtn` (literal map `прмвет` is a nonword typo;
  correction to `привет` requires strong Russian context). v9 abstains on all
  of these, so they pass baseline as unchanged negatives.

This adjudication is not a magic isolated-target floor for one token: the
dev regression `фдерщ -> altho` can and should be fixed by the same general
criterion (confident lexicon/physical-map target, not a protected source word),
while ambiguous short/name/punctuation-key isolated tokens remain guarded.

## Running

```sh
CARGO_TARGET_DIR=/tmp/opencode/target-eval-owner cargo test --locked \
  --manifest-path crates/lng-core/Cargo.toml --release --test v10_acceptance
```

## Baseline v9.0.1 result (expected failing list)

Baseline run (fresh-session semantics; sequential groups via `Session`):

- **293 total, 237 passed, 56 failed — all 56 are metadata-flagged
  `baseline_v9_known_miss`; 0 unflagged regressions.**
- Positive/target rows: 68 passed, 34 failed. Negative rows: 166 passed, 22
  failed. The `baseline_v9_known_miss` flag is reporting metadata only; the test
  never exempts it and fails until every row passes.
- The baseline test therefore exits non-zero by design on v9.0.1 (0 test
  functions passed, 1 failed). After v10 fixes all rows, the same test passes
  with 293/293 and no edits to expectations.

Failure breakdown by category (failed/total):

| Category | Failed / Total |
| --- | ---: |
| `example_cfg_sap` | 5 / 14 |
| `example_apostrophe_n_et` | 4 / 9 |
| `example_bracket_p_hz` | 4 / 9 |
| `example_ghvdtn_typo` | 4 / 9 |
| `layout_typo_correction` | 10 / 13 |
| `example_ghbdtn_privet` | 5 / 17 |
| `example_ruddsh_hello` | 1 / 12 |
| `example_rsh_hi` | 1 / 10 |
| `example_ye_nu` | 1 / 11 |
| `guards_code_config` | 7 / 15 |
| `guards_url_path_email` | 3 / 11 |
| `guards_secret_formula` | 2 / 9 |
| `punctuation_quotes_separators` | 1 / 13 |
| `slang_abbrev` | 3 / 35 |
| `slang_english` | 1 / 32 |
| `rapid_continuation` | 1 / 10 |
| `boundary_behavior` | 1 / 3 |
| `caret_truncated` | 2 / 2 |

Key baseline v9.0.1 gaps represented in the list: `cfg` in casual Russian
greeting context is blocked by a static protected-identifier entry; `'n` and
`[p` are not corrected in casual Russian context; `ghvdtn`/wrong-layout+typo
rows map literally (`прмвет`, `привеь`, `привте`, `приветт`, `приет`) instead
of correcting to exact spelling under strong Russian context; shell-prose,
URL/prose, JSON/SQL code, and ToEn code/secret guards still rewrite; English-
meta `ghbdtn` still rewrites (isolated `руддщ -> hello` and isolated
`ghbdtn -> привет` are correctly converted by v9 and pass as positives; isolated
ambiguous `рш`/`ye`/`jr`/`'n`/`[p` abstain and pass as negatives); ToEn
code/secret guards and URL/path guards are missing; `xl -> чд`, `g; -> пж`, `,k -> бл`, and `ак -> fr`
are missed; sentence-boundary English-after guard, caret-truncated prefixes,
and isolated session-prior `jr` are missed; `ghbdtn` in terminal/shell prose
and after a URL still rewrites. Unchanged negatives already protected by v9
(166 of 188) pass unchanged in the same run.
