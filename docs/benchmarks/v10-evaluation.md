# LNG v10 Evaluation Report (10.0.0-rc.1)

Date: 2026-12-19. Scope: LNG v10 correction engine, active bounded personalization wiring and public acceptance suite. Status: **final evaluation report for release candidate `10.0.0-rc.1`, measured on frozen final-v10 code commit `42aed76`.** Nothing in this report is fabricated or extrapolated.

> **Headline result — final holdout failed the recall/precision targets.** The frozen, untouched final holdout `final_v10` (31,410 rows; 6,075 targets / 25,335 valid; seed `20261220`), evaluated **once and only once** on the frozen code after code freeze, scored fresh recall **59.39%** (3,608/6,075) and precision **76.81%**, with 1,380 missed/abstained targets and 1,087 wrong targets. It is a novelty holdout dominated by out-of-lexicon rare/archaic words (a documented limitation). Overall false positives were low (2/25,335 = 0.0079%), but the recall/precision targets failed and are reported prominently below. The earlier `sealed_v10` split is non-blind development/validation data and did better (recall 84.71%, precision 93.73%) while still missing most recall targets.
>
> **Windows status:** Windows-target typecheck (`cargo check --locked --target x86_64-pc-windows-msvc --tests`) passes locally (compile-only). There is **no live Windows v10 verification**; Windows-native build/tests/package/CI is pending until GitHub Actions runs on the PR, and exact run links, Windows test counts, artifact SHA-256 hashes, tag target and release URL are recorded in the PR checks and GitHub prerelease notes.

> **Labeling.**
> - **Public acceptance (293 rows):** permanent public regression gate using only the public `lng_core` API; **293/293 pass** on the final integrated Linux build (`42aed76`).
> - **Legacy dev suites (`eval_dev`, `special_dev`, `informal_dev`):** historical v9 dev splits used for development-level freshness checks. Fresh-session results are reported.
> - **Validation split `sealed_v10` (37,829 rows):** originally frozen outside the repository with seed `20261219`; after multiple candidate evaluations and sharing of aggregate/category/taxonomy feedback it is **non-blind development/validation**, not a blind holdout. Final validation numbers are from candidate `42aed76` (fresh/sequential/timing confirmed on the final code; wiring has no-bias legacy parity and reproduces the aggregate validation figures).
> - **Final holdout `final_v10` (31,410 rows, seed `20261220`):** frozen outside the repository with strict-disjoint novel/rare/archaic sources and **untouched until the first and only evaluation after code freeze** on commit `42aed76`. No tuning on `final_v10` was performed.
> - **No sealed rows are reproduced in this document.** All tables are aggregates; no `sealed_v10` or `final_v10` row text/hashes beyond dataset-level hashes appear here.

## 1. Executive summary

- **Final holdout `final_v10` (31,410 rows; 6,075 targets / 25,335 valid; final code `42aed76`; first and only evaluation after freeze):**
  - **Fresh recall 59.39% (3,608/6,075); precision 76.81%.** Missed/abstained **1,380**; wrong **1,087**; FP **2** (rate **0.0079%**, Wilson 95% 0.0022–0.0288%). **Recall and precision targets failed.**
  - Sequential: recall **59.39%**, precision **76.83%**, FP **1** (0.0040%).
  - Per direction: ToRu recall **51.22%**, precision **75.26%**, missed 889 / wrong 467 / FP 1; ToEn recall **66.28%**, precision **77.86%**, missed 491 / wrong 620 / FP 1.
  - Categories: ordinary targets combined **76.70%** (3,187/4,155; ToEn 84.92% / 96.49% precision, missed 275 / wrong 71; ToRu 66.56% / 96.64% precision, missed 579 / wrong 43); slang **63.50%** (254/400, precision 96.21%, missed 136 / wrong 10 / FP 0; held-out only); mixed-language target recall **40.94%** (131 correct / 186 missed / 3 wrong; precision 97.76%; valid FP 0) with token accuracy **80.31%**; typo exact spelling **3.00%** (36/1,200; precision 3.61%; missed 204; wrong 960 = 940 literal mapping + 20 other word; same-layout valid FP 0/500).
  - High-risk valid FP all **0** observed: code/identifiers 0/304, names/loanwords 0/154, repetitions/slang 0/257, mixed-valid 0/80 (0/795 total). `ordinary_valid_en` 1 FP/12,000 = 0.0083% (Wilson 0.0015–0.0472%); `ordinary_valid_ru` 1/11,000 = 0.0091% (Wilson 0.0016–0.0515%).
  - Timing (Linux aarch64 release): p50 **0.053 ms**, p95 **0.373 ms**, p99 **0.584 ms**, max **3.285 ms** (mean 0.110 ms). ToRu p50/p95/p99/max 0.032/0.406/0.639/2.854 ms; ToEn 0.112/0.351/0.436/3.285 ms.
  - **Scorecard:** ordinary target recall ≥99% **FAIL (76.70%)**; 1–2-letter contextual recall ≥95% **FAIL (45.83%, 11/24)**; 3–5-letter recall ≥98% **FAIL (61.98%, 701/1,131)**; slang ≥97% **FAIL (63.50%)**; mixed target recall ≥97% **FAIL (40.94%)** and token accuracy 80.31% **also FAIL**; typo exact spelling **FAIL (3.00%)**; overall FP ≤0.1% **PASS observed (0.0079%, Wilson upper 0.0288%)**, but high-risk observed 0/795 has Wilson upper **0.48%** and does not statistically prove ≤0.1%; latency ≤5 ms **PASS on Linux core (p95 0.373 ms)**; Windows visible latency/UIA/retries **unmeasured**.
  - The holdout is a novelty split dominated by out-of-lexicon rare/archaic words; the engine mostly abstains or emits literal mappings. Only 2 FPs occurred overall and no high-risk FP was observed, but this does not rescue the failed recall/precision targets. All rows, categories and directions are reported; the holdout was evaluated once with no cherry-picking.
- **Validation `sealed_v10` (37,829 rows; 10,346 targets / 27,483 valid; non-blind development/validation; final code `42aed76`):**
  - v9.0.1 baseline: recall **80.84%**, precision **89.29%**, **27 FP** (0.098%, Wilson 95% 0.068–0.143%).
  - v10 final `42aed76`: recall **84.71%**, precision **93.73%**, **10 FP** (0.036%, Wilson 95% 0.020–0.067%); 1,006 missed/abstentions, 576 wrong. Sequential: 84.73% / 93.75% / 8 FP (0.029%). Timing: p50 **0.042 ms**, p95 **0.276 ms**, p99 **0.415 ms**, max **4.213 ms**.
  - Categories: ordinary target recall **92.26%** (v9 92.56%); slang **72.95%** (core 51/68, held-out 270/372; v9 79.09%); mixed token accuracy **97.01%** with target recall **68.95%** (131/190; 58 missed, 1 wrong; valid FP 0); typo exact **37.92%** (455/1,200; 208 missed, 537 wrong); code/identifier FP **8/128 = 6.25%** (Wilson 3.20–11.85%); other high-risk categories 0 FP; `ordinary_valid_ru` 2/12,000 = 0.017%; `ordinary_valid_en` 0.
- **Legacy dev suites (fresh, Linux aarch64 release):**
  - `eval_dev` (88,000 rows): recall **97.68%**, precision **99.93%**, FP **0** (1,080 missed, 33 wrong).
  - `special_dev` (12,601 rows): **98.11% / 99.86% / 0 FP** (76 missed, 6 wrong).
  - `informal_dev` (4,425 rows): **96.60% / 99.81% / 0 FP** (71 missed, 4 wrong).
- **Public acceptance:** 293/293 rows pass (102 targets, 188 negatives, 3 ambiguity guards, 40 `required`), including all user-mandated examples and their negative twins. See §5.
- **Personalization wiring:** active in `42aed76`; bounded real store bias applies only after all hard guards, with no-bias legacy parity, canonical injective keys, Keep+Prefer evidence, unknown targets immune and high-margin conversions unchanged. Cold-vs-simulated demo: 1 reversion inactive, 2 independent events activate Keep, 1/3 synthetic marginal cases suppressed, control unaffected, store roundtrip preserved 3 entries. See §6.
- **Cadence and no cherry-picking:** validation iterated across candidates `b81e6e5` → `a705196` → `8dc741e` → `42aed76`; the frozen final holdout was evaluated only after code freeze and only once. Every validation/final category, direction, length bucket and fresh/sequential mode is reported; no rows, categories or outliers were excluded.

## 2. Frozen methodology, splits and provenance

### 2.1 Public acceptance regression suite (committed)

- Files: `tests/v10_acceptance.tsv`, `crates/lng-core/tests/v10_acceptance.rs`, builder `tools/v10_eval/build_acceptance.py`; documentation `docs/benchmarks/v10-acceptance.md`.
- Ownership: independently authored by EVAL-OWNER from the user mandate; drives only `lng_core::correction_context` and `lng_core::Session`; no token allowlist, engine hook or private module access.
- Composition: 293 rows across 23 categories — 102 positive/target rows, 188 negative rows, 3 ambiguity-guard rows; 40 rows `required`. Fresh rows call `correction_context(..., prior 0.0)`; grouped rows share a `Session` prior and call `observe` in TSV order.
- Isolated-token adjudication: unambiguous isolated wrong-layout words (`руддщ → hello`, `ghbdtn → привет`) are required positives; isolated ambiguous tokens (`рш`, `ye`, `jr`, `'n`, `[p`) remain negatives; isolated `ghvdtn` allows only literal `прмвет` or abstention (no hallucinated typo fix). See `docs/benchmarks/v10-acceptance.md`.
- Baseline v9.0.1 passed 237/293 (56 known misses); v10 passes 293/293 with unchanged expectations.

### 2.2 Legacy dev suites (external, frozen for v9)

Built for v9 (Tatoeba full exports `id % 10` split; authored special/informal fixtures); hashes are unchanged from v9 `docs/benchmarks/evaluation.md` and `docs/PROVENANCE.md`:

| Suite | Rows | Targets | Valid | SHA-256 |
| --- | ---: | ---: | ---: | --- |
| `eval_dev` (main dev, Tatoeba) | 88,000 | 48,000 | 40,000 | `456d85c16ed18c0c62a1b5ec19b224388319445f28c6945d8fa68d430dc34214` |
| `special_dev` (authored) | 12,601 | 4,331 | 8,270 | `c9a264901e6a9d173e4d96a3676160eb9d02e668b15a224f17f263a7f45001c1` |
| `informal_dev` (authored) | 4,425 | 2,207 | 2,218 | `f0f7070f3a3190ead52c47f6b12360a84ab291fcc8c5b48119b7ced6e53e82a9` |

These suites are useful development checks but are not the v10 holdout: `eval_dev` is Tatoeba-derived (lexicon overlap with training), and `special_dev`/`informal_dev` are authored suites whose v9 pools include high-frequency words and slang-list material. They are reported alongside validation, not instead of it.

### 2.3 Validation split `sealed_v10` (external; now non-blind development)

- Dataset: `sealed_v10.tsv`, **37,829 rows** (10,346 targets / 27,483 valid), SHA-256 `c94fe19fc8b30a93c0708d9d65c1aa154745198dcff19b8030e25f40a18db1fc`; manifest SHA-256 `710b514f50d5e91bd47a730d0c3461fe5b7f6557cd8c6dfc66962fffbc2f8e72`; seed `20261219`; 9-column `lng-eval` TSV.
- Composition (manifest counts):

  | Category | Rows | Targets | Valid / negative |
  | --- | ---: | ---: | ---: |
  | `highrisk_code_identifiers` | 128 | 0 | 128 |
  | `highrisk_mixed_valid` | 105 | 0 | 105 |
  | `highrisk_names_loanwords` | 357 | 0 | 357 |
  | `highrisk_repetitions_slang` | 170 | 0 | 170 |
  | `mixed_language` | 1,973 | 190 | 1,783 valid tokens |
  | `ordinary_target_to_en` | 4,149 | 4,149 | 0 |
  | `ordinary_target_to_ru` | 4,367 | 4,367 | 0 |
  | `ordinary_valid_en` | 12,000 | 0 | 12,000 |
  | `ordinary_valid_ru` | 12,000 | 0 | 12,000 |
  | `slang` | 880 | 440 | 440 valid slang tokens |
  | `typo` | 1,700 | 1,200 | 500 same-layout negative tokens |
  | **Total** | **37,829** | **10,346** | **27,483** |

- Provenance (per external manifest; aggregates): fresh Tatoeba CC BY 2.0 FR exports downloaded 2026-12-19 with all v9 raw sentence IDs excluded (only 507 unseen English / 1,370 unseen Russian IDs were available — insufficient for ≥10,000 negatives per direction); Project Gutenberg public-domain English texts (headers stripped); 600 Russian Wikipedia articles (CC BY-SA 4.0, fetched 2026-12-19, used for internal evaluation only and not redistributed); held-out public slang research terms absent from the v9 `tools/slang_*.txt` hashes; authored mixed-language, typo-carrier and high-risk fixtures. Rows were deduplicated and shuffled with `random.Random(20261219)`. Full pipeline and source links: `docs/PROVENANCE.md`, `docs/benchmarks/NOTICE.md`.
- **Non-blindness:** `sealed_v10` was frozen before results were shared, but multiple candidate reports and aggregate/category/error-taxonomy feedback were used during development (`b81e6e5` → `a705196` → `8dc741e` → `42aed76`), and v10 slang lists were expanded during the cycle. It is therefore development/validation data now, **not a blind holdout**, and its numbers must be treated as optimistic relative to unseen data.
- Known limitation: vocabulary overlap with the Tatoeba-trained lexicons is unavoidable even for the fresh Gutenberg/Wikipedia rows. Ordinary targets in `sealed_v10` all have non-empty preceding context; isolated vs contextual splits are not separately identifiable in this frozen set (isolated behavior is covered only by acceptance and legacy special-dev categories).

### 2.4 Final holdout `final_v10` (external; evaluated once after code freeze)

- Dataset: `final_v10.tsv`, **31,410 rows** (6,075 targets / 25,335 valid), seed `20261220`, SHA-256 `16a748c7d0e35632f914c58b9c4a95f0a18612ba24373a50998f0c13face8af1`; manifest SHA-256 `f73ccafeaf36f6c25e56fc22baab147a31253654a17acd3cab597d7c0860f640`. Stored outside the repository; frozen and untouched until its **first and only evaluation on frozen final-v10 code commit `42aed76` after code freeze**. No tuning, row exclusion or re-evaluation followed it.
- Built from strict-disjoint novel/rare/archaic sources with seed `20261220`. It is a **novelty holdout dominated by out-of-lexicon rare/archaic words** (documented limitation); strict-disjoint construction deliberately limits overlap with the embedded lexicons.
- Category counts from its frozen manifest:

  | Category | Rows | Targets | Valid / negative |
  | --- | ---: | ---: | ---: |
  | `highrisk_code_identifiers` | 304 | 0 | 304 |
  | `highrisk_mixed_valid` | 80 | 0 | 80 |
  | `highrisk_names_loanwords` | 154 | 0 | 154 |
  | `highrisk_repetitions_slang` | 257 | 0 | 257 |
  | `mixed_language` | 960 | 320 | 640 valid tokens |
  | `ordinary_target_to_en` | 2,295 | 2,295 | 0 |
  | `ordinary_target_to_ru` | 1,860 | 1,860 | 0 |
  | `ordinary_valid_en` | 12,000 | 0 | 12,000 |
  | `ordinary_valid_ru` | 11,000 | 0 | 11,000 |
  | `slang` | 800 | 400 | 400 valid slang tokens |
  | `typo` | 1,700 | 1,200 | 500 same-layout negative tokens |
  | **Total** | **31,410** | **6,075** | **25,335** |

- There are **no isolated ordinary targets** in `final_v10` and **zero empty-context ordinary rows**.

### 2.5 Metrics, candidates and procedure

- Direction: `ToRu` = active EN layout, target RU; `ToEn` = active RU, target EN.
- Recall = correct targets / targets. Precision = correct / (correct + wrong + FP) as reported by `lng-eval`. FP rate = FP / valid tokens; Wilson 95% score intervals are reported for FP rates. Typo exact-spelling recall requires exact target spelling; same-layout negatives count as valid FP. Mixed-language token accuracy = (valid unchanged + target correct) / total mixed rows.
- **Fresh-session is primary** (session prior reset per row); sequential (`Session` prior carried across rows) is an ordering-sensitive ablation. v8.1 has no session prior.
- Candidates on validation: baseline v9.0.1 (`768e670`); `b81e6e5` (initial v10 structured engine); `a705196` (review blockers: short-word guards, typo search, local context); `8dc741e` (round-2 fixes + v10 data tables); final `42aed76` (integration of `cfg` casual-cue fix `62e1761` plus personalization host and bounded engine wiring `754a61d`–`7793299`). With no active store bias the final wiring is byte-identical to the legacy pipeline, so the `42aed76` validation run reproduces the aggregate/category validation figures of `8dc741e` and updates timing. Final holdout was evaluated only on `42aed76`.
- Timing: fresh-session `decide_context` calls in the release timing harness, Linux aarch64 shared host; not Windows end-to-end, UIA, readback, layout confirmation or cue latency.
- Evidence: EVAL-OWNER external reports (`baseline_v9_report.*`, `candidate_b81e6e5_report.*`, `candidate_a705196_report.*`, `candidate_8dc741e_report.*`, `final_42aed76_report.*`), external manifests/checksums, integrated legacy-dev output records, and the committed acceptance TSV/test. Only aggregates are reproduced here.

## 3. Final holdout results (`final_v10`, final code `42aed76`)

### 3.1 Overall fresh and sequential

| Metric | Fresh (primary) | Sequential |
| --- | ---: | ---: |
| Targets / valid tokens | 6,075 / 25,335 | 6,075 / 25,335 |
| Recall | **59.39%** (3,608/6,075) | **59.39%** |
| Precision | **76.81%** | **76.83%** |
| Missed / abstained | 1,380 | — |
| Wrong | 1,087 | — |
| FP (rate, Wilson 95%) | **2** (0.0079%, 0.0022–0.0288%) | **1** (0.0040%) |
| Timing p50 / p95 / p99 / max (mean) | 0.053 / 0.373 / 0.584 / 3.285 ms (0.110 ms) | — |

**The final holdout failed the recall/precision targets.** It is a novelty holdout dominated by out-of-lexicon rare/archaic words; 1,380 targets were missed/abstained and 1,087 were rewritten wrongly, largely literal layout mappings and non-lexicon forms. Overall FP was only 2, but the high-risk subset caveat in §3.3/§7 applies.

### 3.2 Per direction (fresh)

| Direction | Recall | Precision | Missed | Wrong | FP | Timing p50 / p95 / p99 / max |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| ToRu | 51.22% | 75.26% | 889 | 467 | 1 | 0.032 / 0.406 / 0.639 / 2.854 ms |
| ToEn | 66.28% | 77.86% | 491 | 620 | 1 | 0.112 / 0.351 / 0.436 / 3.285 ms |

### 3.3 Per category (fresh)

| Category | Targets / valid | Recall | Precision | Missed | Wrong | FP | FP rate (Wilson 95%) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `ordinary_target_to_en` | 2,295 / 0 | 84.92% | 96.49% | 275 | 71 | 0 | — |
| `ordinary_target_to_ru` | 1,860 / 0 | 66.56% | 96.64% | 579 | 43 | 0 | — |
| **Ordinary targets combined** | 4,155 / 0 | **76.70%** (3,187/4,155) | — | 854 | 114 | 0 | — |
| `ordinary_valid_en` | 0 / 12,000 | — | — | 0 | 0 | **1** | **0.0083%** (0.0015–0.0472%) |
| `ordinary_valid_ru` | 0 / 11,000 | — | — | 0 | 0 | **1** | **0.0091%** (0.0016–0.0515%) |
| `slang` (held-out only) | 400 / 400 | **63.50%** (254/400) | 96.21% | 136 | 10 | 0 | 0.000% |
| `mixed_language` | 320 / 640 | **40.94%** (131/320) | 97.76% | 186 | 3 | 0 | 0.000% |
| `typo` | 1,200 / 500 | **3.00%** (36/1,200) | 3.61% | 204 | 960 | 0 | 0.000% |
| `highrisk_code_identifiers` | 0 / 304 | — | — | 0 | 0 | **0** | 0.000% |
| `highrisk_names_loanwords` | 0 / 154 | — | — | 0 | 0 | **0** | 0.000% |
| `highrisk_repetitions_slang` | 0 / 257 | — | — | 0 | 0 | **0** | 0.000% |
| `highrisk_mixed_valid` | 0 / 80 | — | — | 0 | 0 | **0** | 0.000% |

- Slang direction split (correct / missed / wrong): ToEn 150/84/6, ToRu 104/52/4 (254 correct, 136 missed, 10 wrong total). Slang category is held-out only.
- Mixed-language: 131 correct / 186 missed / 3 wrong; targets ToRu 58/101/1, ToEn 73/85/2 (correct / missed / wrong). Precision 97.76%. Token accuracy = (640 valid unchanged + 131 correct) / 960 = **80.31%**, which **fails** the ≥97% token bar.
- Typo: precision 36/(36+960) = 3.61%; 960 wrong outputs are 940 literal layout mappings + 20 other words; same-layout valid negatives 0 FP/500.
- High-risk valid FP all 0 observed (code/identifiers 0/304, names/loanwords 0/154, repetitions/slang 0/257, mixed-valid 0/80 = **0/795**). **Caveat:** 0/795 observed does **not** statistically prove a ≤0.1% rate: the Wilson 95% upper bound is **0.48%**. Overall observed FP rate 0.0079% (Wilson upper 0.0288%) does meet ≤0.1%, and the validation code/identifier suite failed (8/128 = 6.25%).

### 3.4 Typo operations (`final_v10`)

| Operation | Correct | Missed / abstained | Wrong | Total |
| --- | ---: | ---: | ---: | ---: |
| Insert (extra letter) | 13 | 24 | 275 | 312 |
| Delete (omission) | 11 | 60 | 228 | 299 |
| Transpose | 6 | 55 | 216 | 277 |
| Substitute (adjacent) | 6 | 65 | 241 | 312 |
| **Total** | **36** | **204** | **960** | **1,200** |

Exact-spelling recall 36/1,200 = **3.00%**; precision 3.61%; 940 wrong outputs are literal layout mappings and 20 are other words. Same-layout valid negatives: 0 FP/500.

### 3.5 Ordinary length buckets (`final_v10`, combined and by direction)

All final-v10 ordinary rows are contextual; there are **no isolated ordinary targets** and **zero empty-context ordinary rows**. Buckets are correct/targets (recall).

| Length | Combined | ToEn | ToRu |
| --- | ---: | ---: | ---: |
| 1 | 10/11 (90.91%) | 2/3 | 8/8 |
| 2 | 1/13 (7.69%) | 1/4 | 0/9 |
| 3 | 57/129 (44.19%) | 21/62 | 36/67 |
| 4 | 216/444 (48.65%) | 138/326 | 78/118 |
| 5 | 428/558 (76.70%) | 337/400 | 91/158 |
| 6+ | 2,475/3,000 (82.50%) | 1,450/1,500 | 1,025/1,500 |
| **Total** | **3,187/4,155 (76.70%)** | 1,949/2,295 (84.92%) | 1,238/1,860 (66.56%) |

Combined 1–2-letter contextual recall = 11/24 = **45.83%** (target ≥95%, **FAIL**). Combined 3–5-letter recall = 701/1,131 = **61.98%** (target ≥98%, **FAIL**).

## 4. Validation results (`sealed_v10`, final code `42aed76`)

### 4.1 Overall fresh-session comparison

| Metric | v9.0.1 | b81e6e5 | a705196 | 8dc741e | **42aed76 (final)** |
| --- | ---: | ---: | ---: | ---: | ---: |
| Recall | 80.84% | 84.25% | 84.61% | 84.71% | **84.71%** |
| Precision | 89.29% | 93.16% | 93.74% | 93.73% | **93.73%** |
| Missed / abstentions | 1,006 | 1,005 | 1,017 | 1,006 | **1,006** |
| Wrong | 976 | 625 | 575 | 576 | **576** |
| FP | 27 | 15 | 10 | 10 | **10** |
| FP rate (Wilson 95%) | 0.098% (0.068–0.143%) | 0.055% (0.033–0.090%) | 0.036% (0.020–0.067%) | 0.036% (0.020–0.067%) | **0.036% (0.020–0.067%)** |
| Sequential recall / precision / FP | 80.85% / 89.29% / 27 | 84.26% / 93.18% / 13 | 84.63% / 93.76% / 8 | 84.73% / 93.75% / 8 | **84.73% / 93.75% / 8** (0.029%, Wilson 0.015–0.057%) |

Final `42aed76` timing (Linux aarch64 release): p50 **0.042 ms**, p95 **0.276 ms**, p99 **0.415 ms**, max **4.213 ms**. FP totals include valid tokens from all categories; by category final FP = 8 `highrisk_code_identifiers` + 2 `ordinary_valid_ru`.

### 4.2 Per direction (fresh, `42aed76`)

| Direction | Targets / valid | v9.0.1 recall | v10 recall | v10 missed / wrong | v9 FP | v10 FP (rate, Wilson 95%) |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| ToRu | 5,246 / 13,911 | 76.55% | 80.59% | 723 / 295 | 8 | **1** (0.007%, 0.001–0.041%) |
| ToEn | 5,100 / 13,572 | 85.25% | 88.94% | 283 / 281 | 19 | **9** (0.066%, 0.035–0.126%) |

### 4.3 Per category (fresh, `42aed76`)

| Category | Targets / valid | v9 recall | v10 recall | v10 missed | v10 wrong | v10 FP | v10 FP rate (Wilson 95%) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `highrisk_code_identifiers` | 0 / 128 | — | — | 0 | 0 | **8** | **6.250% (3.201–11.849%)** |
| `highrisk_mixed_valid` | 0 / 105 | — | — | 0 | 0 | 0 | 0.000% (0.000–3.530%) |
| `highrisk_names_loanwords` | 0 / 357 | — | — | 0 | 0 | 0 | 0.000% (0.000–1.065%) |
| `highrisk_repetitions_slang` | 0 / 170 | — | — | 0 | 0 | 0 | 0.000% (0.000–2.210%) |
| `mixed_language` | 190 / 1,783 | 70.53% | **68.95%** | 58 | 1 | 0 | 0.000% (0.000–0.215%) |
| `ordinary_target_to_en` | 4,149 / 0 | 97.85% | **97.78%** | 90 | 2 | 0 | — |
| `ordinary_target_to_ru` | 4,367 / 0 | 87.52% | **87.02%** | 531 | 36 | 0 | — |
| `ordinary_valid_en` | 0 / 12,000 | — | — | 0 | 0 | 0 | 0.000% (0.000–0.032%) |
| `ordinary_valid_ru` | 0 / 12,000 | — | — | 0 | 0 | **2** | 0.017% (0.005–0.061%) |
| `slang` | 440 / 440 | 79.09% | **72.95%** | 119 | 0 | 0 | 0.000% (0.000–0.866%) |
| `typo` | 1,200 / 500 | 0.00% | **37.92%** | 208 | 537 | 0 | 0.000% (0.000–0.762%) |

(Mixed-language row counts: 1,783 valid tokens untouched + 131 correct targets = 1,914 / 1,973 = 97.01% token accuracy; targets missed 58, wrong 1.)

### 4.4 Suite metrics and typo operations (fresh, `42aed76`)

| Suite metric | Target | v9.0.1 | a705196 | `42aed76` | Status |
| --- | ---: | ---: | ---: | ---: | --- |
| Ordinary target recall | ≥99% | 92.56% | 92.29% | **92.26%** (7,857/8,516) | **UNMET** |
| Slang target recall | ≥97% | 79.09% | 70.23% | **72.95%** (321/440); core 51/68 (75.0%), held-out 270/372 (72.58%) | **UNMET** |
| Mixed token accuracy | ≥97% | 97.16% | 97.01% | **97.01%** (1,914/1,973); valid FP 0 | **MET narrowly**; target recall 68.95% **UNMET** |
| Typo exact-spelling recall | exact | 0.00% | 37.92% | **37.92%** (455/1,200); valid negative FP 0/500 | **UNMET** |

Typo operations (`42aed76`; a705196 has identical counts):

| Operation | Correct | Missed / abstained | Wrong | Total |
| --- | ---: | ---: | ---: | ---: |
| Insert (extra letter) | 192 | 15 | 107 | 314 |
| Delete (omission) | 73 | 68 | 133 | 274 |
| Transpose | 81 | 66 | 141 | 288 |
| Substitute (adjacent) | 109 | 59 | 156 | 324 |
| **Total** | **455** | **208** | **537** | **1,200** |

Wrong typo outputs are 497 literal layout mappings plus 40 other words; 576 overall wrong = 537 typo + 36 ordinary ToRu + 2 ordinary ToEn + 1 mixed.

### 4.5 Length and direction (fresh, `42aed76`)

Ordinary targets in `sealed_v10` all have non-empty preceding context; these are **contextual** length buckets, not isolated-word metrics. There are no isolated ordinary targets in `sealed_v10`.

| Bucket | Targets / valid | v9 recall | v10 recall | v10 missed / wrong | v10 FP rate (Wilson 95%) |
| --- | ---: | ---: | ---: | ---: | --- |
| ToEn len 1 | 23 / 154 | 8.70% | **8.70%** | 21 / 0 | 0.000% (0.000–2.434%) |
| ToEn len 2 | 81 / 270 | 65.43% | **71.60%** | 23 / 0 | 0.000% (0.000–1.403%) |
| ToEn len 3 | 425 / 479 | 89.88% | **87.76%** | 52 / 0 | 0.835% (0.325–2.127%) |
| ToEn len 4 | 843 / 922 | 78.29% | **84.10%** | 93 / 41 | 0.108% (0.019–0.612%) |
| ToEn len 5 | 789 / 1,395 | 81.62% | **86.82%** | 41 / 63 | 0.215% (0.073–0.630%) |
| ToRu len 1 | 27 / 51 | 29.63% | **29.63%** | 18 / 1 | 0.000% (0.000–7.005%) |
| ToRu len 2 | 176 / 205 | 45.45% | **56.82%** | 75 / 1 | 0.000% (0.000–1.839%) |
| ToRu len 3 | 516 / 760 | 65.12% | **65.31%** | 174 / 5 | 0.000% (0.000–0.503%) |
| ToRu len 4 | 744 / 1,209 | 76.08% | **78.63%** | 104 / 55 | 0.000% (0.000–0.317%) |
| ToRu len 5 | 774 / 1,585 | 77.78% | **84.50%** | 73 / 47 | 0.000% (0.000–0.242%) |

Full buckets for reference: ToEn 6–10 2,675/7,763 at 91.44% (missed 52, wrong 177, FP 1 = 0.013%); ToEn 11+ 264/2,589 at 99.62% (1/0, FP 0); ToRu 6–10 2,555/8,647 at 84.15% (227/178, FP 1 = 0.012%); ToRu 11+ 454/1,454 at 86.78% (52/8, FP 0).

**Isolated words (not part of `sealed_v10`):** acceptance isolated rows verify only unambiguous isolated `руддщ → hello` and `ghbdtn → привет` as positives and ambiguous isolated `рш`, `ye`, `jr`, `'n`, `[p` as guarded negatives (all pass). Legacy `special_dev` reports `short_context` 99.62% recall (261/262, 1 wrong, 0 missed) and `short_isolated` 99.12% (676/682; 6 missed, 0 wrong) on its curated high-frequency pools; those pools are not comparable to validation's ordinary 1–2-letter buckets.

### 4.6 Dev suites (legacy dev splits, fresh, integrated v10 engine)

| Suite | v9 dev fresh (R/P/FP) | v10 dev fresh (R/P/FP) | v10 targets / valid | v10 missed / wrong / FP |
| --- | --- | --- | ---: | ---: |
| `eval_dev` (main dev, 88,000) | 96.71% / 99.93% / 0 | **97.68% / 99.93% / 0.000%** | 48,000 / 40,000 | 1,080 / 33 / 0 |
| `special_dev` (12,601) | 97.48% / 99.86% / 0 | **98.11% / 99.86% / 0.000%** | 4,331 / 8,270 | 76 / 6 / 0 |
| `informal_dev` (4,425) | 95.56% / 99.81% / 0 | **96.60% / 99.81% / 0.000%** | 2,207 / 2,218 | 71 / 4 / 0 |

Dev outputs are development indicators, not holdout results. `special_dev` mixed-language recall is 71.74% (25 missed, 1 wrong), `valid_kazakh` 0 FP, technical/transliteration/unknown valid guards 0 FP.

## 5. Public acceptance and per-example results

The 293-row suite passes **293/293** (1 test function) on the final integrated Linux build (`42aed76`). Per-example summary (counts are rows in that category; all pass):

| Example / category | Rows | Positive behavior (PASS) | Protected negatives (unchanged; PASS) |
| --- | ---: | --- | --- |
| `рш → hi` (`example_rsh_hi`, ToEn) | 10 | English context, short context, `Рш → Hi`, trailing `!`, quotes | Russian context (2), isolated, code identifier, quoted Russian |
| `cfg → сап` (`example_cfg_sap`, ToRu) | 14 | Casual Russian cues (greeting/interjection/imperative), `cfg!`, separator | English/code context, config prose, path `config.cfg`, `CFG`, `const cfg`, `cfgLoader`, `--cfg`, `CFG_PATH` |
| `ye/Ye → ну/Ну` (`example_ye_nu`, ToRu) | 11 | Russian context + case preservation, sentence boundary, trailing `?` | English context/phrase, name `Ye`, code, isolated, uppercase `YE` |
| `'n → эт` (`example_apostrophe_n_et`, ToRu) | 9 | ASCII apostrophe U+0027, Russian context, trailing `!` | `Rock 'n' roll`, quoted Russian, code (2), isolated |
| `[p → хз` (`example_bracket_p_hz`, ToRu) | 9 | Russian casual/slang context, trailing `?` | Shell, English/code, code, URL, isolated ambiguous |
| `jr → ок` (`example_jr_ok`, ToRu) | 11 | Russian context, `jr!` | `Jr` name, name suffix, English context, code, identifier, `john_jr`, isolated ambiguous |
| `ghbdtn → привет` (`example_ghbdtn_privet`, ToRu) | 17 | Russian context, case/caps/`!`/quotes, sentence boundary, **isolated unambiguous** | Code, shell command, inline shell prose (2), after URL, domain, `ghbdtn_var`, English meta context (2) |
| `руддщ → hello` (`example_ruddsh_hello`, ToEn) | 12 | English context, case/caps/`!`, **isolated unambiguous** | Russian context (2), shell, code, quoted Russian, after URL |
| `ghvdtn` (`example_ghvdtn_typo`, ToRu) | 9 | `ghvdtn → привет` (strong Russian context; also `Ghvdtn → Привет`, `!`), 4 rows | Weak/empty/neutral context allows only `прмвет` literal or abstention (no hallucinated typo fix) |

Both directions and case/punctuation preservation are covered. Isolated adjudication remains: `руддщ` and `ghbdtn` are confident isolated positives; `рш`, `ye`, `jr`, `'n`, `[p` stay unchanged when isolated/ambiguous.

## 6. Active personalization wiring (pure-tested, Windows runtime compile-only)

The final code (`42aed76`) wires bounded local personalization into engine and auto-edit:

- **Bias application and guards.** `auto_edit::corrected_word` calls `lng_core::correction_context_personal` with `personal_host::bias_for` only when learning is effective (Auto-correct on and `DisablePersonalization` not 1). Only a real active store bias after two independent explicit events is returned. Bias deltas are clamped to the core caps and consulted **only after every hard guard**; they affect only post-guard marginal known-target collision/short-exact/typo thresholds. Unknown-target trigram and vowel-triple branches are closed to bias in both directions (unknown targets are immune), and high-margin conversions are not suppressed. Disabled, wrong-key, subthreshold or no-bias lookups leave decisions byte-identical to legacy (differential parity covers the acceptance corpus).
- **Feedback evidence.** A Reversion records Keep for the typed token. A Correction records Keep for the typed token and, when a distinct valid reverse-layout source key exists, Prefer for the corrected candidate (two monotonic stamps and one save); Prefer is skipped when reverse mapping fails, script mismatches, bounds exceed 32 characters or the key collides with Keep (never cancelling Keep). For typo repairs Prefer is keyed to the corrected candidate's reverse-layout source key rather than the typed typo, so typo Prefer is skipped for the typed typo (Keep is still recorded).
- **Canonical injective keys.** Stored keys are tagged, lowercase, letters-only canonical keys. ToRu typed keys trim only outer non-layout sentence punctuation/quote wrappers (`! ? … — –`, curly quotes) and then map every physical layout key, so `ghbdtn!`/`ghbdtn?`/`ghbdtn…`/`ghbdtn—` share `ghbdtn`, while layout punctuation keys (`.` `,` `;` `'` `` ` `` `[` `]` `:` `<` `>`) remain distinct: `ghbdtn.` ≠ `ghbdtn`, `ghbdtn;` ≠ `ghbdtn`, ``to` `` ≠ `to`, and `k.,k.`/`cgfcb,j` remain learnable. Dotted ASCII hostname shapes are rejected host-side. Candidate keys strip outer real sentence punctuation/quotes/brackets, preserve target letters, require direction-matching script, and enforce the 32-character limit. Pre-canonical-key entries were never shipped in a release; development stores from earlier pre-release builds have no migration and should be reset (or `personal.dat` removed).
- **Cold-start vs simulated personalization demo:** one Reversion left bias inactive (threshold requires two independent events); two independent Reversions activated Keep bias; with active bias, **1 of 3** synthetic marginal known-target conversions was suppressed; the control path without bias was unaffected; the store roundtrip preserved all **3** entries.
- **Tests and limitations:** 36 pure `personal_host` tests, 13 engine wiring tests (`personal_wiring_v10.rs`, including differential legacy parity), 28 personalization core tests and 24 `edit_guard` tests pass on Linux. Windows DPAPI, `BCryptGenRandom`, UIA runtime-id extraction, tray/registry and real app feedback capture are **compile-only, not live verified** (`cfg(windows)` host excluded from pure tests). Snapshot memory is not zeroized beyond drop; menu-initiated paste without key events is indistinguishable from typing; key rotation is unavailable (reset keeps key); 32-bit stamp exhaustion disables learning until reset; shared Windows profile users share the DPAPI scope; DPAPI protects at rest, not against same-user malware. See `docs/testing/WINDOWS-V10-MANUAL.md` section F.

## 7. Target scorecard (validation and final holdout)

| User target | Validation `sealed_v10` (`42aed76`, non-blind) | Final holdout `final_v10` (`42aed76`, first/only eval) | Status |
| --- | --- | --- | --- |
| Ordinary target recall ≥99% | 92.26% (7,857/8,516); ToRu 87.02%, ToEn 97.78% | 76.70% (3,187/4,155); ToEn 84.92%, ToRu 66.56% | **UNMET on both** |
| 1–2 letter **contextual** recall ≥95% (both directions) | ToRu len1 29.63%, len2 56.82%; ToEn len1 8.70%, len2 71.60% | combined 45.83% (11/24); len1 90.91% (10/11: ToEn 2/3, ToRu 8/8), len2 7.69% (1/13: ToEn 1/4, ToRu 0/9) | **UNMET on both** |
| 3–5 letter recall ≥98% | ToRu 65.31/78.63/84.50%; ToEn 87.76/84.10/86.82% | combined 61.98% (701/1,131); len3 44.19% (57/129), len4 48.65% (216/444), len5 76.70% (428/558) | **UNMET on both** |
| Slang target recall ≥97% | 72.95% (321/440): core 51/68, held-out 270/372; valid FP 0; v9 79.09% | 63.50% (254/400): held-out only; ToEn 150/84/6, ToRu 104/52/4; precision 96.21%; valid FP 0 | **UNMET on both** |
| Mixed-language ≥97% | Token accuracy 97.01% (1,914/1,973) narrowly met; target recall 68.95% (131/190; 58 missed, 1 wrong); valid FP 0 | Token accuracy 80.31% **FAIL**; target recall 40.94% (131/320; 186 missed, 3 wrong); precision 97.76%; valid FP 0 | **UNMET on both** (validation token bar narrowly met; final both fail) |
| FP ≤0.1% overall | 10/27,483 = 0.036% (Wilson 0.020–0.067%); sequential 8 FP (0.029%) | 2/25,335 = 0.0079% (Wilson 0.0022–0.0288%); sequential 1 FP (0.0040%) | **Observed rate PASS on both**; high-risk caveat below |
| High-risk code/identifier FP | 8/128 = 6.25% (Wilson 3.20–11.85%); other high-risk 0 FP; `ordinary_valid_ru` 2/12,000 = 0.017%, `ordinary_valid_en` 0 | 0/304 observed; all high-risk 0/795 observed, **Wilson upper 0.48%** (does not prove ≤0.1%); `ordinary_valid_en` 1/12,000 = 0.0083%, `ordinary_valid_ru` 1/11,000 = 0.0091% | **UNMET on validation code suite; final high-risk 0/795 not statistically proven ≤0.1%** |
| Typo exact spelling | 37.92% (455/1,200); 208 missed, 537 wrong; same-layout negatives 0 FP/500; ops insert 192/15/107, delete 73/68/133, transpose 81/66/141, substitute 109/59/156 | 3.00% (36/1,200); precision 3.61%; 204 missed, 960 wrong (940 literal mapping + 20 other word); 0 FP/500; ops insert 13/24/275, delete 11/60/228, transpose 6/55/216, substitute 6/65/241 | **UNMET on both** |
| Engine decision p95 ≤5 ms | p50 0.042 ms, p95 0.276 ms, p99 0.415 ms, max 4.213 ms | p50 0.053 ms, p95 0.373 ms, p99 0.584 ms, max 3.285 ms (mean 0.110 ms) | **PASS on Linux aarch64 core; Windows visible latency/UIA/retries unmeasured** |
| Visible latency / UIA / retries | Not measured on Windows | Not measured on Windows | **UNMEASURED / UNTESTED** |
| Idle CPU / RAM / working set | No v10 Windows measurement | No v10 Windows measurement | **UNMEASURED**; only synthetic/analytical Linux glass data: static 150% panel 9.7 ms/frame, retention stats ~0.42 ms/call, map ≤1 MiB, `col_times` ≤16 KiB, transient DIB ≤1 MiB, window DIB 98–174 KiB, scratch ≤512 KiB, peak capture-time transient ≈2.02 MiB before window DIB/scratch. **Not application RAM/CPU**; SPEC ~5–10 MB idle working-set target unmeasured for v10 |
| UI cue / refraction live verification | Pure tests + synthetic PNGs only | Pure tests + synthetic PNGs only | **UNVERIFIED LIVE**; no DWM/GDI/DirectWrite/timer/power-session/DPI/interactive checks on Windows |

The final holdout failed the recall/precision targets (fresh recall 59.39%, precision 76.81%). Windows-target `cargo check --locked --target x86_64-pc-windows-msvc --tests` passes locally (compile-only); Windows-native build/tests/package/CI is pending until GitHub Actions runs, with exact CI results, Windows test counts, artifact SHA-256 values, tag target and release URL recorded in the PR checks and GitHub prerelease notes.

## 8. Why targets are unmet (failure analysis, no cherry-picking)

- **Novelty final holdout (dominant limitation).** `final_v10` is built from strict-disjoint novel/rare/archaic sources and is dominated by out-of-lexicon rare/archaic words. The engine's conservative guards and literal fallback abstain or emit literal layout mappings on these forms: fresh recall 59.39% (3,608/6,075), precision 76.81%, missed/abstained 1,380, wrong 1,087. ToRu recall is 51.22% vs ToEn 66.28%. Only 2 FPs occurred overall and no high-risk valid FP was observed, but recall/precision targets failed and the high-risk 0/795 observation has a Wilson upper bound of 0.48%. This is reported as the primary final result, not hidden or replaced by validation numbers.
- **Conservative abstention on short and ambiguous words (validation).** The engine is tuned so a wrong rewrite costs more than a missed correction. On validation, 1–2-letter targets have few lexicon/context cues and frequent collisions with valid source-language words/names; recall is 8.70–71.60%. Legacy `special_dev` short pools are curated high-frequency words and score higher (99.62% contextual, 99.12% isolated), showing the gap is not a single threshold bug but a coverage/conservatism tradeoff on representative text.
- **Lexicon coverage and unknown words.** Validation deliberately includes Gutenberg prose, Russian Wikipedia text and fresh Tatoeba rows with out-of-lexicon vocabulary beyond the top-45k/75k lists. An aggregate diagnostic taxonomy on candidate `b81e6e5` found **489 of 632 ordinary error rows involved out-of-lexicon targets** (464 missed/abstained, 25 wrong); later candidates improved totals (validation ordinary missed 621/wrong 38 for final) while remaining conservative. Source-flagged aggregates on 8dc741e show recall of 77.19% on Russian Wikipedia rows (1,743/2,258; 26 wrong) and 96–99% on Project Gutenberg prose, consistent with prose familiarity and lexicon coverage. The strict-disjoint final holdout removes that familiarity and exposes the limitation sharply (76.70% ordinary recall).
- **Slang out-of-lexicon and non-blind development (validation).** Validation slang has 440 targets: 68 core abbreviations/forms (51 correct, 17 missed) and 372 held-out terms (270 correct, 102 missed; 0 wrong, 0 valid FP). Held-out terms are often outside the embedded lexicon or short forms with high collision risk; 2020s slang-glossary-derived targets scored 62.73% (138/220). v10 added 176 curated entries during the cycle, and validation feedback informed development, so the 72.95% is not a blind generalization estimate. Final holdout slang (held-out only) scored 63.50% (254/400; missed 136, wrong 10, FP 0).
- **Typo ambiguity.** Bounded one-edit search is allowed only with strong context because many typo candidates map literally to valid words or have several plausible completions. Validation: 455 correct, 208 abstained, 537 wrong (mostly literal mappings: 497 literal + 40 other), 45.87% precision on typo targets, 0 FP on 500 same-layout valid negatives. Final holdout: 36 correct, 204 abstained, 960 wrong (940 literal + 20 other), precision 3.61%, exact spelling 3.00%, delete/transpose/substitute weaker than insert; 0 FP/500. Typo remains far below target on both.
- **Mixed-language metric structure (validation).** Validation token accuracy 97.01% passes the 97% threshold only because 1,783 valid tokens dominate 1,973 rows and all are left unchanged; target-level recall is 68.95% (131/190; 58 missed, 1 wrong). Final holdout has the same structural issue with worse results: token accuracy 80.31% and target recall 40.94% (131/320; 186 missed, 3 wrong) both fail.
- **High-risk code/identifier FP (validation) and final holdout caveat.** Overall validation FP rate is 0.036% (10/27,483), meeting ≤0.1%, but 8 of those 10 are code/identifier valid tokens (6.25% of that 128-row category): 7 ToEn, 1 ToRu; aggregate subflags are code-context variants (6) and code-prose (2); all were out-of-lexicon. `highrisk_mixed_valid`, names/loanwords and repetitions/slang are 0 FP; `ordinary_valid_ru` has 2 FP (0.017%). On final holdout all high-risk categories observed 0 FP (0/795) and overall 2 FP (0.0079%), but 0/795 cannot prove ≤0.1% (Wilson upper 0.48%), so the validation code-suite failure remains a real risk.
- **Performance vs resources.** Core decision latency meets p95 ≤5 ms on Linux both on validation (0.276 ms) and final holdout (0.373 ms); final p99 is 0.584 ms and max 3.285 ms. This excludes all Windows integration costs. Glass and memory figures come from synthetic offline renders and analytical bounds, not Task Manager working sets or UI-thread frame times. No v10 Windows performance or idle-resource claim is made.
- **No cherry-picking.** All 37,829 validation rows and all 31,410 final holdout rows, both directions, all categories, all length buckets and both fresh/sequential modes are reported; no rows, categories or outliers were excluded. Legacy dev suites and public acceptance are reported alongside validation. Final holdout was evaluated once after code freeze with no tuning. Every known unmet target and regression from v9 on validation (slang recall −6.14 pp, mixed target recall −1.58 pp, ordinary ToEn −0.07 pp) is disclosed rather than hidden.

## 9. Reproducibility, evidence and known limitations

- **Reproduce public acceptance and core tests (Linux):**
  ```sh
  cargo test --locked --manifest-path crates/lng-core/Cargo.toml --release
  ```
  Expected on final code: **68** library tests, **28** personalization core tests, **13** engine wiring tests, **12** engine-invariant tests, and **1** public acceptance test over **293/293** rows.
  `edit_guard` pure checks (**24**) and `personal_host` pure helpers (**36**) also pass on Linux via their standalone `rustc --test` invocations. Synthetic preview checks: `(cd tools/render_preview && python3 -m unittest -v test_render_preview.py)` (**7/7**) and `python3 tools/render_preview/render_preview.py --keep-work <dir>` followed by `cargo test --release --lib -- --skip render_previews` (**36** stub glass/backdrop tests).
- **Windows-target typecheck:** `cargo check --locked --target x86_64-pc-windows-msvc --tests` passes locally (compile-only; no link or runtime). Windows-native build/tests/package/verify runs through `.github/workflows/windows.yml` on GitHub Actions; results are pending until that CI runs on the PR.
- **Post-freeze regression fix (no measured-metric change):** Windows root tests exposed an isolated two-letter collision where `vs` (valid English word/abbreviation colliding with `мы`) could flip from empty context or a numeric session prior alone. The fix requires sentence evidence: empty context or prior-only keeps `vs` unchanged, Russian sentence context still converts (`vs → мы`), and the rapid `jr → ок` continuation path is preserved. Added invariant test `isolated_two_letter_collisions_require_sentence_evidence`; engine invariants are now **12**. Validation and final-holdout metrics in this report remain those measured on `42aed76` and were not recomputed or altered.
- **External validation/final data:** `sealed_v10` and `final_v10` live only in the evaluator's sealed-owner storage with the hashes listed in §2.3–§2.4; they are not committed to the repository. `docs/PROVENANCE.md` records provenance, and `THIRD-PARTY-NOTICES.txt` records attribution; committed v10 docs contain aggregates only and no sealed rows. `final_v10` was evaluated once on frozen code commit `42aed76`.
- **Recorded external metadata (not fabricated here):** exact Windows-native CI run URL and job conclusions, final Windows bin/plugin test counts, artifact SHA-256 values (`LNG-v10.0.0-rc.1-Windows-x64.zip`, its `.sha256`, `SOURCE-COMMIT.txt`), tag target, PR link and release URL are recorded in the GitHub PR checks and prerelease notes.
- **Not verified live:** interactive Windows verification from `docs/testing/WINDOWS-V10-MANUAL.md` / `scripts/windows_v10_probe.ps1` (UIA/hooks/SendInput/readback/layout confirmation/cue/undo/glass/power-session/personalization tray/DPAPI/UIA runtime); the probe has not been run on Windows. Native Windows CPU/RAM/working-set, visible end-to-end latency and rendered cue/glass checks are unmeasured. Pre-canonical-key development stores are unshipped and unmigrated (reset); typo Prefer is skipped for the typed typo as described in §6.
- **Known provenance limitations:** Tatoeba-trained lexicon overlap; non-blind validation; held-out slang glossary pages are CC BY-SA 4.0 research inputs used behaviorally/for internal evaluation and not redistributed; Russian Wikipedia validation rows are internal-evaluation-only CC BY-SA 4.0 material and not redistributed; Project Gutenberg headers stripped; fresh Tatoeba unseen-ID volume was insufficient for 10k negatives per direction; final holdout strict-disjoint novel/rare/archaic sources are dominated by out-of-lexicon forms.
- **Outbound license:** unresolved (D5) — owner decision, not a license; no license is granted by this report or by `THIRD-PARTY-NOTICES.txt`.
