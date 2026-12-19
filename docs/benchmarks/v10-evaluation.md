# LNG v10 Evaluation Report (Draft for 10.0.0-rc.1)

Date: 2026-12-19. Scope: LNG v10 correction engine and public acceptance suite. Status: **draft evaluation for release candidate `10.0.0-rc.1`; final holdout metrics, Windows CI results and interactive Windows measurements are pending and will be added in a follow-up.** Nothing in this report is fabricated or extrapolated: fields marked "to be added in follow-up" have no values yet.

> **Labeling.**
> - **Public acceptance (293 rows):** permanent public regression gate using only the public `lng_core` API; **293/293 pass** on the integrated Linux build.
> - **Legacy dev suites (`eval_dev`, `special_dev`, `informal_dev`):** historical v9 dev splits used for development-level freshness checks. Fresh-session results are reported.
> - **Validation split `sealed_v10` (37,829 rows):** originally frozen outside the repository with seed `20261219`; after multiple candidate evaluations and sharing of aggregate/category/taxonomy feedback it is now **non-blind development/validation**, not a blind holdout. All validation numbers in this report are from candidate `8dc741e` (the latest complete validation run at draft time); the final `cfg` casual-cue fix (`62e1761`) and merge-only/personal-host commits landed afterwards, so the frozen RC engine still needs its final run.
> - **Reserved final holdout `final_v10` (31,410 rows, seed `20261220`):** frozen outside the repository and **untouched at draft time**. Final metrics: **to be added in follow-up**. No final generalization claim is made here.
> - **No sealed rows are reproduced in this document.** All tables are aggregates; no `sealed_v10` or `final_v10` row text/hashes beyond dataset-level hashes appear here.

## 1. Executive summary

- **Public acceptance:** 293/293 rows pass (102 targets, 188 negatives, 3 ambiguity guards, 40 `required`), including all user-mandated examples and their negative twins. See §4.
- **Legacy dev suites (fresh, Linux aarch64 release):**
  - `eval_dev` (88,000 rows): recall **97.68%**, precision **99.93%**, FP **0** (1,080 missed, 33 wrong).
  - `special_dev` (12,601 rows): **98.11% / 99.86% / 0 FP** (76 missed, 6 wrong).
  - `informal_dev` (4,425 rows): **96.60% / 99.81% / 0 FP** (71 missed, 4 wrong).
- **Validation `sealed_v10` (37,829 rows; 10,346 targets, 27,483 valid), fresh primary:**
  - v9.0.1 baseline: recall **80.84%**, precision **89.29%**, **27 FP** (0.098%, Wilson 95% 0.068–0.143%).
  - v10 candidate `8dc741e`: recall **84.71%**, precision **93.73%**, **10 FP** (0.036%, Wilson 95% 0.020–0.067%); 1,006 missed/abstentions, 576 wrong. Sequential: 84.73% / 93.75% / 8 FP (0.029%).
  - Direction split: ToRu recall 80.59% (FP 1/13,911); ToEn 88.94% (FP 9/13,572).
  - Suite metrics: ordinary target recall **92.26%** (7,857/8,516); slang **72.95%** (321/440); mixed token accuracy **97.01%** (1,914/1,973) with target recall 68.95% (131/190); typo exact spelling **37.92%** (455/1,200); high-risk code/identifier FP **6.25%** (8/128).
  - Engine decision timing (Linux aarch64 release, validation): p50 **42.6 µs**, p95 **289.8 µs**, p99 **434.2 µs**, max **3.82 ms**.
- **Target status:** most recall targets are **UNMET** on validation (ordinary ≥99%, 1–2/3–5 letter recall, slang ≥97%, mixed target recall, typo exact spelling, high-risk code FP). Overall validation FP rate ≤0.1% is met (0.036%), and engine p95 ≤5 ms is met on Linux core; final holdout and Windows end-to-end/UI/resource targets are pending or unmeasured. Full scorecard in §5.
- Iterations improved over v9.0.1 on validation (+3.87 pp recall, −17 FP, typo 0→37.92%), but several targets remain far from met. No rows were excluded or cherry-picked.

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
- **Non-blindness:** `sealed_v10` was frozen before results were shared, but multiple candidate reports and aggregate/category/error-taxonomy feedback were used during development (b81e6e5 → a705196 → 8dc741e), and v10 slang lists were expanded during the cycle. It is therefore development/validation data now, **not a blind holdout**, and its numbers must be treated as optimistic relative to unseen data.
- Known limitation: vocabulary overlap with the Tatoeba-trained lexicons is unavoidable even for the fresh Gutenberg/Wikipedia rows. Ordinary targets in `sealed_v10` all have non-empty preceding context; isolated vs contextual splits are not separately identifiable in this frozen set (isolated behavior is covered only by acceptance and legacy special-dev categories).

### 2.4 Reserved final holdout `final_v10` (external; untouched)

- Dataset: `final_v10.tsv`, **31,410 rows**, seed `20261220`, SHA-256 `16a748c7d0e35632f914c58b9c4a95f0a18612ba24373a50998f0c13face8af1`; manifest SHA-256 `f73ccafeaf36f6c25e56fc22baab147a31253654a17acd3cab597d7c0860f640`. Stored outside the repository; verified unchanged and **not evaluated** at draft time.
- Category counts from its frozen manifest: highrisk_code_identifiers 304; highrisk_mixed_valid 80; highrisk_names_loanwords 154; highrisk_repetitions_slang 257; mixed_language 960; ordinary_target_to_en 2,295; ordinary_target_to_ru 1,860; ordinary_valid_en 12,000; ordinary_valid_ru 11,000; slang 800; typo 1,700.
- **Final metrics: to be added in follow-up** after the engine is frozen for RC and the holdout is evaluated once by EVAL-OWNER. No tuning on `final_v10` is permitted.

### 2.5 Metrics, candidates and procedure

- Direction: `ToRu` = active EN layout, target RU; `ToEn` = active RU, target EN.
- Recall = correct targets / targets. Precision = correct / (correct + wrong + FP) as reported by `lng-eval`. FP rate = FP / valid tokens; Wilson 95% score intervals are reported for FP rates. Typo exact-spelling recall requires exact target spelling; same-layout negatives count as valid FP. Mixed-language token accuracy = (valid unchanged + target correct) / total mixed rows.
- **Fresh-session is primary** (session prior reset per row); sequential (`Session` prior carried across rows) is an ordering-sensitive ablation. v8.1 has no session prior.
- Candidates evaluated on validation: baseline v9.0.1 (`768e670`); `b81e6e5` (initial v10 structured engine); `a705196` (review blockers: short-word guards, typo search, local context); `8dc741e` (round-2 fixes + v10 data tables; latest complete validation run at draft). `8dc741e` binary SHA-256 `5752b897f03e1ac17c49580a3f94d84872c88d842f281d2d7008ee223b0089ac`. Follow-up `62e1761` (cfg casual cues) and merge/personal-host commits landed after this validation run; the frozen RC engine will be evaluated on `final_v10`.
- Timing: fresh-session `decide_context` calls in the release timing harness, Linux aarch64 shared host, nanoseconds; not Windows end-to-end, UIA, readback, layout confirmation or cue latency.
- Evidence: EVAL-OWNER external reports (`baseline_v9_report.*`, `candidate_b81e6e5_report.*`, `candidate_a705196_report.*`, `candidate_8dc741e_report.*`, `validation_b81e6e5_taxonomy.*`), external manifests/checksums, integrated legacy-dev output records, and the committed acceptance TSV/test. Only aggregates are reproduced here.

## 3. Validation results (`sealed_v10`, candidate `8dc741e` unless noted)

### 3.1 Overall fresh-session comparison

| Metric | v9.0.1 | b81e6e5 | a705196 | **8dc741e** | 8dc vs v9 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Recall | 80.84% | 84.25% | 84.61% | **84.71%** | +3.87 pp |
| Precision | 89.29% | 93.16% | 93.74% | **93.73%** | +4.44 pp |
| Missed / abstentions | 1,006 | 1,005 | 1,017 | **1,006** | 0 |
| Wrong | 976 | 625 | 575 | **576** | −400 |
| FP | 27 | 15 | 10 | **10** | −17 |
| FP rate (Wilson 95%) | 0.098% (0.068–0.143%) | 0.055% (0.033–0.090%) | 0.036% (0.020–0.067%) | **0.036% (0.020–0.067%)** | −0.062 pp |
| Timing p50 / p95 / p99 / max | 16.5 / 70.1 / 97.5 µs / 3.10 ms | 30.5 / 188.1 / 287.0 µs / 5.05 ms | 40.1 / 264.0 / 424.0 µs / 8.79 ms | **42.6 / 289.8 / 434.2 µs / 3.82 ms** (mean 81.5 µs) | slower core; still <5 ms p95 |
| Sequential recall / precision / FP | 80.85% / 89.29% / 27 (0.098%) | 84.26% / 93.18% / 13 (0.047%) | 84.63% / 93.76% / 8 (0.029%) | **84.73% / 93.75% / 8** (0.029%, Wilson 0.015–0.057%) | +3.88 pp / −19 FP |

FP totals include valid tokens from all categories; by category 8dc741e FP = 8 `highrisk_code_identifiers` + 2 `ordinary_valid_ru`.

### 3.2 Per direction (fresh, 8dc741e)

| Direction | Targets / valid | v9.0.1 recall | 8dc741e recall | 8dc missed / wrong | v9 FP | 8dc FP (rate, Wilson 95%) | 8dc p50 / p95 / p99 / max |
| --- | ---: | ---: | ---: | ---: | ---: | --- | --- |
| ToRu | 5,246 / 13,911 | 76.55% | 80.59% | 723 / 295 | 8 | **1** (0.007%, 0.001–0.041%) | 33.6 / 251.3 / 451.3 µs / 3.82 ms |
| ToEn | 5,100 / 13,572 | 85.25% | 88.94% | 283 / 281 | 19 | **9** (0.066%, 0.035–0.126%) | 60.7 / 311.2 / 427.0 µs / 2.46 ms |

### 3.3 Per category (fresh, 8dc741e)

| Category | Targets / valid | v9 recall | 8dc recall | 8dc missed | 8dc wrong | 8dc FP | 8dc FP rate (Wilson 95%) |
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

### 3.4 Suite metrics and typo operations (fresh, 8dc741e)

| Suite metric | Target | v9.0.1 | a705196 | 8dc741e | Status |
| --- | ---: | ---: | ---: | ---: | --- |
| Ordinary target recall | ≥99% | 92.56% | 92.29% | **92.26%** (7,857/8,516) | **UNMET** |
| Slang target recall | ≥97% | 79.09% | 70.23% | **72.95%** (321/440); core 51/68 (75.0%), held-out 270/372 (72.58%) | **UNMET** |
| Mixed token accuracy | ≥97% | 97.16% | 97.01% | **97.01%** (1,914/1,973); valid FP 0 | **MET narrowly**; target recall 68.95% **UNMET** |
| Typo exact-spelling recall | exact | 0.00% | 37.92% | **37.92%** (455/1,200); valid negative FP 0/500 | **UNMET** |

Typo operations (8dc741e; a705196 has identical counts):

| Operation | Correct | Missed / abstained | Wrong | Total |
| --- | ---: | ---: | ---: | ---: |
| Insert (extra letter) | 192 | 15 | 107 | 314 |
| Delete (omission) | 73 | 68 | 133 | 274 |
| Transpose | 81 | 66 | 141 | 288 |
| Substitute (adjacent) | 109 | 59 | 156 | 324 |
| **Total** | **455** | **208** | **537** | **1,200** |

Wrong typo outputs are 497 literal layout mappings plus 40 other words; 576 overall wrong = 537 typo + 36 ordinary ToRu + 2 ordinary ToEn + 1 mixed.

### 3.5 Length and direction (fresh, 8dc741e)

Ordinary targets in `sealed_v10` all have non-empty preceding context; these are **contextual** length buckets, not isolated-word metrics.

| Bucket | Targets / valid | v9 recall | 8dc recall | 8dc missed / wrong | 8dc FP rate (Wilson 95%) |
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

### 3.6 Dev suites (legacy dev splits, fresh, integrated v10 engine core)

| Suite | v9 dev fresh (R/P/FP) | v10 dev fresh (R/P/FP) | v10 targets / valid | v10 missed / wrong / FP |
| --- | --- | --- | ---: | ---: |
| `eval_dev` (main dev, 88,000) | 96.71% / 99.93% / 0 | **97.68% / 99.93% / 0.000%** | 48,000 / 40,000 | 1,080 / 33 / 0 |
| `special_dev` (12,601) | 97.48% / 99.86% / 0 | **98.11% / 99.86% / 0.000%** | 4,331 / 8,270 | 76 / 6 / 0 |
| `informal_dev` (4,425) | 95.56% / 99.81% / 0 | **96.60% / 99.81% / 0.000%** | 2,207 / 2,218 | 71 / 4 / 0 |

Dev outputs were recorded for the engine core merged as `8dc741e` before the final `cfg` cue fix (`62e1761`); they are development indicators, not final holdout results. `special_dev` mixed-language recall is 71.74% (25 missed, 1 wrong), `valid_kazakh` 0 FP, technical/transliteration/unknown valid guards 0 FP.

## 4. Public acceptance and per-example results

The 293-row suite passes **293/293** (1 test function) on the integrated Linux build. Per-example summary (counts are rows in that category; all pass):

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

## 5. Target scorecard (validation unless stated)

| User target | Result | Status | Basis / caveat |
| --- | --- | --- | --- |
| Ordinary target recall ≥99% | 92.26% (7,857/8,516); ToRu 87.02%, ToEn 97.78% | **UNMET** | Validation `8dc741e`; dev 97.68% also below 99% |
| 1–2 letter **contextual** recall ≥95% (both directions) | ToRu len1 29.63%, len2 56.82%; ToEn len1 8.70%, len2 71.60% | **UNMET** | All validation ordinary rows have non-empty context; isolated measured separately (acceptance / legacy `special_dev` only) |
| 3–5 letter recall ≥98% | ToRu 65.31 / 78.63 / 84.50%; ToEn 87.76 / 84.10 / 86.82% | **UNMET** | Validation length buckets above |
| Slang target recall ≥97% | 72.95% (321/440): core 51/68, held-out 270/372; valid FP 0 | **UNMET** | Validation slang category; dev `informal_dev` 96.60% is a legacy authored suite, still below 97% |
| Mixed-language ≥97% | Token accuracy 97.01% (1,914/1,973) **met narrowly**; target recall 68.95% (131/190; 58 missed, 1 wrong); valid FP 0 | **Target-level UNMET; token-accuracy MET narrowly** | Token accuracy is dominated by 1,783 valid tokens; `special_dev` mixed recall 71.74% |
| FP ≤0.1% overall | 10/27,483 = 0.036% (Wilson 0.020–0.067%); sequential 8/27,483 = 0.029% | **MET on validation; final holdout pending** | Not proven on holdout; high-risk code suite fails below |
| High-risk code/identifier FP | 8/128 = 6.25% (Wilson 3.20–11.85%) | **UNMET** | Other high-risk categories 0 FP; `ordinary_valid_ru` 2/12,000 = 0.017%; `ordinary_valid_en` 0 |
| Typo exact spelling | 37.92% (455/1,200); 208 missed/abstain, 537 wrong; same-layout negatives 0 FP/500 | **UNMET** | Separate from ordinary recall; literal mappings dominate wrong outputs |
| Engine decision p95 ≤5 ms | p95 289.8 µs (0.29 ms); p99 434.2 µs; p50 42.6 µs; max 3.82 ms | **MET on Linux aarch64 core; Windows/visible latency unmeasured** | `decide_context` harness only; excludes UIA/hooks/readback/layout-confirm/cue/UI |
| Visible latency / UIA / retries | Not measured on Windows | **UNMEASURED / UNTESTED** | Pure state-machine budgets exist (readback 4/12/24 ms, 64 ms; layout 4/12/24/48 ms, 100 ms), no live timing |
| Idle CPU / RAM / working set | No v10 Windows measurement | **UNMEASURED** | Only synthetic/analytical Linux glass data: static 150% panel 9.7 ms/frame, retention stats ~0.42 ms/call, map ≤1 MiB, `col_times` ≤16 KiB, transient DIB ≤1 MiB, window DIB 98–174 KiB, scratch ≤512 KiB, peak capture-time transient ≈2.02 MiB before window DIB/scratch. **These are not application RAM/CPU.** SPEC's ~5–10 MB idle private working-set check is not measured for v10; v8.1's single 4,182,016-byte isolated measurement is historical, not a v10 result. |
| UI cue / refraction live verification | Pure tests + synthetic PNGs only | **UNVERIFIED LIVE** | No DWM/GDI/DirectWrite/timer/power-session/DPI/interactive checks on Windows |

## 6. Why targets are unmet (failure analysis, no cherry-picking)

- **Conservative abstention on short and ambiguous words.** The engine is tuned so a wrong rewrite costs more than a missed correction. On validation, 1–2-letter targets have few lexicon/context cues and frequent collisions with valid source-language words/names; recall is 8.70–71.60%. Legacy `special_dev` short pools are curated high-frequency words and score higher (99.62% contextual, 99.12% isolated), showing the gap is not a single threshold bug but a coverage/conservatism tradeoff on representative text.
- **Lexicon coverage and unknown words.** Validation deliberately includes Gutenberg prose, Russian Wikipedia text and fresh Tatoeba rows with out-of-lexicon vocabulary beyond the top-45k/75k lists. An aggregate diagnostic taxonomy on candidate `b81e6e5` found **489 of 632 ordinary error rows involved out-of-lexicon targets** (464 missed/abstained, 25 wrong); later candidates improved totals (ordinary missed 621/wrong 38 for 8dc741e) while remaining conservative. Source-flagged aggregates on 8dc741e show recall of 77.19% on Russian Wikipedia rows (1,743/2,258; 26 wrong) and 96–99% on Project Gutenberg prose, consistent with prose familiarity and lexicon coverage.
- **Slang out-of-lexicon and non-blind development.** Validation slang has 440 targets: 68 core abbreviations/forms (51 correct, 17 missed) and 372 held-out terms (270 correct, 102 missed; 0 wrong, 0 valid FP). Held-out terms are often outside the embedded lexicon or short forms with high collision risk; 2020s slang-glossary-derived targets scored 62.73% (138/220). v10 added 176 curated entries during the cycle, and validation feedback informed development, so the 72.95% is not a blind generalization estimate.
- **Typo ambiguity.** Bounded one-edit search is allowed only with strong context because many typo candidates map literally to valid words or have several plausible completions. Result: 455 correct, 208 abstained, 537 wrong (mostly literal mappings: 497 literal + 40 other), i.e. 45.87% precision on typo targets, with 0 FP on 500 same-layout valid negatives. Typo exact spelling (37.92%) remains far below the target, and delete/transpose/substitute operations are weaker than insert.
- **Mixed-language metric structure.** Token accuracy 97.01% passes the 97% threshold only because 1,783 valid tokens dominate 1,973 rows and all are left unchanged. Target-level recall is 68.95% (131/190; 58 missed, 1 wrong). This is reported explicitly so the token metric is not mistaken for target recall.
- **High-risk code/identifier FP.** Overall validation FP rate is 0.036% (10/27,483), meeting ≤0.1%, but 8 of those 10 are code/identifier valid tokens (6.25% of that 128-row category): 7 ToEn, 1 ToRu; aggregate subflags are code-context variants (6) and code-prose (2); all were out-of-lexicon. `highrisk_mixed_valid`, names/loanwords and repetitions/slang are 0 FP; `ordinary_valid_ru` has 2 FP (0.017%). The code-suite failure and final holdout remain open risks.
- **Performance vs resources.** Core decision latency meets the p95 ≤5 ms target on Linux, but it has slowed versus v9 (p95 70.1 µs → 289.8 µs) and excludes all Windows integration costs. Glass and memory figures come from synthetic offline renders and analytical bounds, not Task Manager working sets or UI-thread frame times. No v10 Windows performance or idle-resource claim is made.
- **No cherry-picking.** All 37,829 validation rows, both directions, all categories, all length buckets and both fresh/sequential modes are reported; no rows, categories or outliers were excluded. Legacy dev suites and public acceptance are reported alongside validation, and every known unmet target and regression from v9 (slang recall −6.14 pp, mixed target recall −1.58 pp, ordinary ToEn −0.07 pp) is disclosed rather than hidden.

## 7. Reproducibility, evidence and pending follow-ups

- **Reproduce public acceptance and core tests (Linux):**
  ```sh
  cargo test --locked --manifest-path crates/lng-core/Cargo.toml --release
  ```
  Expected: 68 library tests, 28 personalization core, 1 acceptance test over 293/293 rows, 11 engine invariants. Synthetic preview checks: `(cd tools/render_preview && python3 -m unittest -v test_render_preview.py)` (7/7) and `python3 tools/render_preview/render_preview.py --out v10-evidence`.
- **External validation/final data:** `sealed_v10` and `final_v10` live only in the evaluator's sealed-owner storage with the hashes listed in §2.3–§2.4; they are not committed to the repository. `docs/PROVENANCE.md` records provenance, and `THIRD-PARTY-NOTICES.txt` records attribution; committed v10 docs contain aggregates only.
- **To be added in follow-up (not yet available; do not treat as results):**
  1. `final_v10` metrics on the frozen RC engine (overall, per direction/category/length, target scorecard, timing).
  2. Windows-native CI run URL, job conclusions, exact Windows bin/plugin test counts, and verified artifact SHA-256 values (`LNG-v10.0.0-rc.1-Windows-x64.zip` and `.sha256`, `SOURCE-COMMIT.txt`).
  3. Interactive Windows verification results from `docs/testing/WINDOWS-V10-MANUAL.md` / `scripts/windows_v10_probe.ps1` (UIA/hooks/SendInput/readback/layout confirmation/cue/undo/glass/power-session/personalization).
  4. Native Windows CPU/RAM/working-set, visible end-to-end latency and rendered cue/glass checks.
  5. Release tag target SHA, PR link and release URL in `docs/release/v10.0-release-candidate.md` and `docs/CHANGELOG.md` if needed.
- **Known provenance limitations:** Tatoeba-trained lexicon overlap; non-blind validation; held-out slang glossary pages are CC BY-SA 4.0 research inputs used behaviorally/for internal evaluation and not redistributed; Russian Wikipedia validation rows are internal-evaluation-only CC BY-SA 4.0 material and not redistributed; Project Gutenberg headers stripped; fresh Tatoeba unseen-ID volume was insufficient for 10k negatives per direction.
- **Outbound license:** unresolved (D5); no license is granted by this report or by `THIRD-PARTY-NOTICES.txt`.
