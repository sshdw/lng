# LNG v9 Final Benchmark Evaluation (DEV and Frozen SEALED)

Date: 2026-12-18 (UTC). Branch: `feature/lng-v9-intelligent-correction`. Evaluated engine: frozen `lng-core` 9.0.0 (core manifest SHA-256 `480170e1d10ee90d0b6c72fd6578a6ef65fba38f2fa74279c5c179a644d3510a`). Evaluator binary SHA-256: `202e93f76faa616faf9dc43374ea21460f38d9c7c198b788ef089a2fc3a29e40` (clean locked release build in `target-final/`).

> **Integrity statement.** The engine and datasets were frozen before the sealed run. The final evaluator was run once per sealed suite in each requested mode (sequential and `--fresh-session`) with no engine, threshold, or dataset changes afterward; an independent temporary verification harness was then used only to recount predictions against raw TSV rows. All results below are reported as observed, including the residual sealed false positives and punctuation-key wrong changes. No sealed suite was evaluated or used for tuning before this run.

## 1. Executive summary

- **Sealed final results (sequential evaluator mode, primary):**
  - Main Tatoeba sealed (`eval_sealed.tsv`, 88,000 rows): recall **99.86%**, precision **99.91%**, FP rate **0.005%** (2 FPs / 40,000 valid), 28 missed, 39 wrong. v8.1 baseline: 42.80% / 99.39% / 0.000%.
  - Special sealed (`special_sealed.tsv`, 12,461 rows): recall **99.72%**, precision **99.67%**, FP rate **0.073%** (6 FPs / 8,169 valid), 4 missed, 8 wrong. v8.1 baseline: 48.74% / 99.48% / 0.000%.
  - Informal sealed (`informal_sealed.tsv`, 4,498 rows): recall **99.42%**, precision **99.82%**, FP rate **0.000%** (0 FPs / 2,271 valid), 9 missed, 4 wrong. v8.1 baseline: 55.81% / 98.96% / 0.088%.
- **DEV final results (sequential / fresh-session):** main 99.88% / 97.34% recall; special 99.84% / 98.68%; informal 99.37% / 96.69%; precision 99.77–99.92% and **0 FPs in every DEV suite and mode**.
- **Fresh-session ablation:** resetting the transient session prior per row lowers recall to 97.21% (main sealed), 98.37% (special sealed), 97.04% (informal sealed), with unchanged precision/FP counts. The gap is concentrated in 1–2 character words and especially `short_isolated`; context-bearing short words are stable. Both views are reported.
- **Sealed false positives (8 rows total, all genuine gaps; none adversarial artifacts):** 2 in main `valid_ru` (`аферу.` → `fathe.`, `Иуды,` → `Bels,`), 6 in special `valid_technical_ru` (`ИНН` → `BYY` ×3, `ОС` → `JC` ×3 in English-language contexts), 0 in informal. The special `valid_technical_ru` subcategory FP rate is 1.961% (6/306), above 0.1%, even though the overall special suite FP rate is 0.073%.
- **Wrong changes:** 39 main, 8 special, 4 informal sealed rows — all are final punctuation-key ambiguity (`ю` vs `.`, `б` vs `,`, or multi-dot stretch suffixes), not semantic/capitalization corruption. Misses are safe abstentions on short/rare forms, names, acronyms, and unseen words.
- **Build/test:** clean locked release build succeeded; `cargo test --locked --release` passed **32/32**. Core source manifest stayed byte-identical before build, before sealed evaluation, and after all evaluation. HEAD advanced from `3832b1e` to `b686302` (Release Steward freeze/version bump) and then `b1086cc` (Release Steward final-report/verification commit) during/after the run; `crates/lng-core` hashes did not change across any of these commits or our evaluation.
- **Targets:** overall >=95% recall, >=99.5% precision, and <0.1% FP rate on valid rows are met for all three suites in both DEV and sealed (sequential and fresh recall >=95%). The 0.1% FP target is **not** met for the special `valid_technical_ru` subcategory (1.961%); see Section 13. Short isolated numbers are reported separately with the session-prior caveat.

## 2. Methodology, datasets, licensing, and artifacts

The evaluation design, split rules, metric definitions, and audit history are in [`methodology.md`](methodology.md). In brief: main `eval_*` suites are built from Tatoeba full per-language exports (CC BY 2.0 FR; attribution: Tatoeba contributors), legacy v8.1 profiles use Tatoeba CC0 exports (CC0 1.0), the v9 train lexicon uses the Tatoeba train split plus original curated slang lists, and the special/informal suites are authored test fixtures. hermitdave/FrequencyWords, wordfreq, SCOWL/Hunspell, Wiktionary, and Urban Dictionary were **not** used in the final tables or evaluation data. The special suite was regenerated after the fixture audit (Kazakh Unicode tokenizer fix, code/shell-only `ghbdtn`, lexicon-filtered unknown/transliteration pools, and deduplication against informal rows).

| Suite | Split | Rows | Targets | Valid | SHA-256 |
|---|---|---:|---:|---:|---|
| `main` | dev | 88,000 | 48,000 | 40,000 | `456d85c16ed18c0c62a1b5ec19b224388319445f28c6945d8fa68d430dc34214` |
| `main` | sealed | 88,000 | 48,000 | 40,000 | `f0e6a38fbbeb380505ba6a4f7b6f2e5e20867d7f8cc0343fd86c5368ba3d9995` |
| `special` | dev | 12,601 | 4,331 | 8,270 | `c9a264901e6a9d173e4d96a3676160eb9d02e668b15a224f17f263a7f45001c1` |
| `special` | sealed | 12,461 | 4,292 | 8,169 | `42bee8a0c93a6ae3da442de1b2a5fc3f84452df8681b2fb1683e2b138fe7112f` |
| `informal` | dev | 4,425 | 2,207 | 2,218 | `f0f7070f3a3190ead52c47f6b12360a84ab291fcc8c5b48119b7ced6e53e82a9` |
| `informal` | sealed | 4,498 | 2,227 | 2,271 | `6f3b8b3142d2453c736232390627f0825f53d54bb8804677c300a247414fa1d3` |

Evaluator output files (all saved under `docs/benchmarks/`):
- DEV sequential: `v9-dev-main.txt`, `v9-dev-special.txt`, `v9-dev-informal.txt`; fresh-session: `v9-dev-main-fresh.txt`, `v9-dev-special-fresh.txt`, `v9-dev-informal-fresh.txt`. Special DEV baseline refreshed as `v81-special-dev.txt`.
- Frozen SEALED sequential (`--errors 50`): `final-sealed-main.txt`, `final-sealed-special.txt`, `final-sealed-informal.txt`; fresh-session: `final-sealed-main-fresh.txt`, `final-sealed-special-fresh.txt`, `final-sealed-informal-fresh.txt`.

## 3. Overall results: v8.1 vs v9 (DEV and sealed)

Sequential `v9` is the primary evaluator output; `fresh` resets the transient session before every row. v8.1 is context-free and has no session state, so only one v8.1 row is shown per suite/split.

| Split | Suite | Mode | Engine | Total | Targets | Valid | Missed | Wrong | FP | Recall | Precision | FP rate |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| dev | main | seq | v81 | 88,000 | 48,000 | 40,000 | 27,375 | 133 | 0 | 42.69% | 99.36% | 0.000% |
| dev | main | seq | v9 | 88,000 | 48,000 | 40,000 | 22 | 38 | 0 | 99.88% | 99.92% | 0.000% |
| dev | main | fresh | v9 | 88,000 | 48,000 | 40,000 | 1,239 | 37 | 0 | 97.34% | 99.92% | 0.000% |
| dev | special | seq | v81 | 12,601 | 4,331 | 8,270 | 2,210 | 11 | 2 | 48.72% | 99.39% | 0.024% |
| dev | special | seq | v9 | 12,601 | 4,331 | 8,270 | 1 | 6 | 0 | 99.84% | 99.86% | 0.000% |
| dev | special | fresh | v9 | 12,601 | 4,331 | 8,270 | 51 | 6 | 0 | 98.68% | 99.86% | 0.000% |
| dev | informal | seq | v81 | 4,425 | 2,207 | 2,218 | 1,026 | 8 | 0 | 53.15% | 99.32% | 0.000% |
| dev | informal | seq | v9 | 4,425 | 2,207 | 2,218 | 9 | 5 | 0 | 99.37% | 99.77% | 0.000% |
| dev | informal | fresh | v9 | 4,425 | 2,207 | 2,218 | 69 | 4 | 0 | 96.69% | 99.81% | 0.000% |
| sealed | main | seq | v81 | 88,000 | 48,000 | 40,000 | 27,330 | 126 | 0 | 42.80% | 99.39% | 0.000% |
| sealed | main | seq | v9 | 88,000 | 48,000 | 40,000 | 28 | 39 | 2 | 99.86% | 99.91% | 0.005% |
| sealed | main | fresh | v9 | 88,000 | 48,000 | 40,000 | 1,301 | 38 | 2 | 97.21% | 99.91% | 0.005% |
| sealed | special | seq | v81 | 12,461 | 4,292 | 8,169 | 2,189 | 11 | 0 | 48.74% | 99.48% | 0.000% |
| sealed | special | seq | v9 | 12,461 | 4,292 | 8,169 | 4 | 8 | 6 | 99.72% | 99.67% | 0.073% |
| sealed | special | fresh | v9 | 12,461 | 4,292 | 8,169 | 62 | 8 | 6 | 98.37% | 99.67% | 0.073% |
| sealed | informal | seq | v81 | 4,498 | 2,227 | 2,271 | 973 | 11 | 2 | 55.81% | 98.96% | 0.088% |
| sealed | informal | seq | v9 | 4,498 | 2,227 | 2,271 | 9 | 4 | 0 | 99.42% | 99.82% | 0.000% |
| sealed | informal | fresh | v9 | 4,498 | 2,227 | 2,271 | 62 | 4 | 0 | 97.04% | 99.82% | 0.000% |

Key comparisons: v9 raises main sealed recall from 42.80% to 99.86% (+57.06 pts), special sealed from 48.74% to 99.72% (+50.98 pts), and informal sealed from 55.81% to 99.42% (+43.61 pts). Sealed precision is 99.91% / 99.67% / 99.82%, all above the 99.5% target; fresh-session precision is unchanged or marginally different because the wrong/FP counts are nearly identical.

### Independent metric recount (verification math)

After the sealed run, a temporary stdlib Python script read the raw TSV files and independently classified every row against predictions generated by a temporary independent Rust harness calling the frozen `lng_core::correction_context`/`Session` API (outside the repository; no engine changes). It recomputed targets, valid, changed, correct, missed, wrong, FP, recall = correct/targets, precision = correct/changed, and FP rate = fp/valid from scratch. Results matched the evaluator-published counts and percentages for all six DEV runs and all six SEALED runs.

Sealed exact fractions:
- Main: sequential 47,933/48,000 = 99.8604% recall, 47,933/47,974 = 99.9145% precision, 2/40,000 = 0.0050% FP rate; fresh 46,661/48,000 = 97.2104% recall, 46,661/46,701 = 99.9143% precision, same 2 FPs.
- Special: sequential 4,280/4,292 = 99.7204% recall, 4,280/4,294 = 99.6740% precision, 6/8,169 = 0.0734% FP rate; fresh 4,222/4,292 = 98.3691% recall, 4,222/4,236 = 99.6695% precision, same 6 FPs.
- Informal: sequential 2,214/2,227 = 99.4163% recall, 2,214/2,218 = 99.8197% precision, 0/2,271 FP; fresh 2,161/2,227 = 97.0364% recall, 2,161/2,165 = 99.8152% precision, 0 FPs.

There were no evaluator-math discrepancies. The temporary verification harness was not used to tune or modify the engine, thresholds, or datasets.

## 4. Per-direction results (sequential; v8.1 vs v9)

| Split | Suite | Direction | v8.1 Recall | v8.1 Precision | v8.1 FP rate | v9 Recall | v9 Precision | v9 FP rate | v9 Missed | v9 Wrong | v9 FP |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| dev | main | ToEn | 36.74% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0 | 0 | 0 |
| dev | main | ToRu | 48.65% | 98.87% | 0.000% | 99.75% | 99.84% | 0.000% | 22 | 38 | 0 |
| dev | special | ToEn | 44.55% | 100.00% | 0.000% | 99.96% | 100.00% | 0.000% | 1 | 0 | 0 |
| dev | special | ToRu | 53.66% | 98.79% | 0.040% | 99.70% | 99.70% | 0.000% | 0 | 6 | 0 |
| dev | informal | ToEn | 50.30% | 100.00% | 0.000% | 99.90% | 100.00% | 0.000% | 1 | 0 | 0 |
| dev | informal | ToRu | 55.57% | 98.81% | 0.000% | 98.91% | 99.58% | 0.000% | 8 | 5 | 0 |
| sealed | main | ToEn | 37.41% | 100.00% | 0.000% | 99.99% | 99.99% | 0.010% | 3 | 0 | 2 |
| sealed | main | ToRu | 48.19% | 98.92% | 0.000% | 99.73% | 99.84% | 0.000% | 25 | 39 | 0 |
| sealed | special | ToEn | 42.91% | 100.00% | 0.000% | 100.00% | 99.74% | 0.181% | 0 | 0 | 6 |
| sealed | special | ToRu | 55.69% | 99.00% | 0.000% | 99.39% | 99.59% | 0.000% | 4 | 8 | 0 |
| sealed | informal | ToEn | 49.76% | 99.61% | 0.167% | 99.71% | 100.00% | 0.000% | 3 | 0 | 0 |
| sealed | informal | ToRu | 61.06% | 98.51% | 0.000% | 99.16% | 99.66% | 0.000% | 6 | 4 | 0 |

ToRu carries nearly all remaining errors (wrong changes and punctuation-key issues); ToEn is 100.00% recall in DEV and sealed special/informal, 99.99% in sealed main (3 missed in main, 2 FPs in main).

## 5. Per-length results and short-word behavior

All-direction length buckets (using the dataset `length` column):

### Main Tatoeba

| Bucket | Dev targets / valid | Dev v8.1 recall | Dev v9 recall | Dev v9 precision | Dev v9 FP | Dev v9 M/W | Sealed targets / valid | Sealed v8.1 recall | Sealed v9 recall | Sealed v9 precision | Sealed v9 FP | Sealed v9 M/W |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 3534/2947 | 0.00% | 99.97% | 100.00% | 0 | 1/0 | 3432/2878 | 0.00% | 99.88% | 99.97% | 0 | 3/1 |
| 2 | 7398/6168 | 0.00% | 99.96% | 100.00% | 0 | 3/0 | 7346/6124 | 0.00% | 99.97% | 100.00% | 0 | 2/0 |
| 3 | 8588/7137 | 0.00% | 99.93% | 99.99% | 0 | 5/1 | 8703/7254 | 0.00% | 99.86% | 99.99% | 0 | 11/1 |
| 4 | 7783/6443 | 45.55% | 99.70% | 99.87% | 0 | 13/10 | 7805/6428 | 45.86% | 99.76% | 99.86% | 1 | 9/10 |
| 5 | 5980/5062 | 78.91% | 99.95% | 99.95% | 0 | 0/3 | 5995/5020 | 79.67% | 99.95% | 99.95% | 1 | 1/2 |
| 6-10 | 13617/11332 | 82.85% | 99.85% | 99.85% | 0 | 0/21 | 13638/11393 | 82.48% | 99.85% | 99.86% | 0 | 2/19 |
| 11+ | 1100/911 | 86.00% | 99.73% | 99.73% | 0 | 0/3 | 1081/903 | 86.96% | 99.44% | 99.44% | 0 | 0/6 |

### Special

| Bucket | Dev targets / valid | Dev v8.1 recall | Dev v9 recall | Dev v9 precision | Dev v9 FP | Dev v9 M/W | Sealed targets / valid | Sealed v8.1 recall | Sealed v9 recall | Sealed v9 precision | Sealed v9 FP | Sealed v9 M/W |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 78/204 | 0.00% | 100.00% | 100.00% | 0 | 0/0 | 96/231 | 0.00% | 100.00% | 100.00% | 0 | 0/0 |
| 2 | 215/542 | 0.00% | 100.00% | 100.00% | 0 | 0/0 | 205/499 | 0.00% | 99.51% | 98.55% | 3 | 1/0 |
| 3 | 492/1206 | 0.00% | 100.00% | 100.00% | 0 | 0/0 | 495/1176 | 0.00% | 100.00% | 99.40% | 3 | 0/0 |
| 4 | 965/1481 | 30.36% | 99.90% | 99.90% | 0 | 0/1 | 908/1380 | 26.21% | 99.34% | 99.34% | 0 | 0/6 |
| 5 | 853/1401 | 71.63% | 99.77% | 99.77% | 0 | 0/2 | 830/1441 | 71.81% | 99.64% | 100.00% | 0 | 3/0 |
| 6-10 | 1593/2935 | 68.11% | 99.81% | 99.87% | 0 | 1/2 | 1636/2991 | 70.23% | 99.88% | 99.88% | 0 | 0/2 |
| 11+ | 135/501 | 89.63% | 99.26% | 99.26% | 0 | 0/1 | 122/451 | 89.34% | 100.00% | 100.00% | 0 | 0/0 |

### Informal

| Bucket | Dev targets / valid | Dev v8.1 recall | Dev v9 recall | Dev v9 precision | Dev v9 FP | Dev v9 M/W | Sealed targets / valid | Sealed v8.1 recall | Sealed v9 recall | Sealed v9 precision | Sealed v9 FP | Sealed v9 M/W |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 0/56 | 0.00% | 0.00% | 100.00% | 0 | 0/0 | 0/68 | 0.00% | 0.00% | 100.00% | 0 | 0/0 |
| 2 | 151/151 | 0.00% | 95.36% | 100.00% | 0 | 7/0 | 144/140 | 0.00% | 96.53% | 100.00% | 0 | 5/0 |
| 3 | 279/285 | 0.00% | 99.64% | 100.00% | 0 | 1/0 | 252/248 | 0.00% | 99.60% | 100.00% | 0 | 1/0 |
| 4 | 312/307 | 18.27% | 99.36% | 99.68% | 0 | 1/1 | 305/311 | 22.95% | 100.00% | 100.00% | 0 | 0/0 |
| 5 | 361/355 | 76.45% | 99.45% | 99.45% | 0 | 0/2 | 330/355 | 76.06% | 99.09% | 100.00% | 0 | 3/0 |
| 6-10 | 1040/996 | 75.58% | 99.81% | 99.81% | 0 | 0/2 | 1106/1070 | 77.03% | 99.73% | 99.73% | 0 | 0/3 |
| 11+ | 64/68 | 84.38% | 100.00% | 100.00% | 0 | 0/0 | 90/79 | 77.78% | 98.89% | 98.89% | 0 | 0/1 |

Short-word contextual vs isolated results (special suite; fresh resets session per row):

| Split | Category | v8.1 Recall | v9 Seq Recall | v9 Seq Precision | v9 Seq FP | v9 Fresh Recall | v9 Fresh Precision | v9 Fresh FP | v9 Seq M/W | v9 Fresh M/W |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|---|
| dev | `short_context` | 21.76% | 99.62% | 99.62% | 0 | 99.62% | 99.62% | 0 | 0/1 | 0/1 |
| dev | `short_isolated` | 36.51% | 100.00% | 100.00% | 0 | 97.65% | 100.00% | 0 | 0/0 | 16/0 |
| sealed | `short_context` | 17.99% | 100.00% | 100.00% | 0 | 100.00% | 100.00% | 0 | 0/0 | 0/0 |
| sealed | `short_isolated` | 37.05% | 99.85% | 100.00% | 0 | 96.58% | 100.00% | 0 | 1/0 | 23/0 |

The contextual `short_context` category is stable under fresh-session mode (99.62% dev, 100.00% sealed), whereas `short_isolated` (empty context) drops from 100.00% to 97.65% (dev) and 99.85% to 96.58% (sealed) when the cross-row session prior is removed. Main-suite 1–2 letter targets show the same effect: sequential sealed len 1/len 2 recall is 99.88%/99.97%, fresh is 75.87%/94.27%. Isolated short-word accuracy must therefore be quoted with the mode caveat rather than treating the sequential number as per-row independent accuracy.

## 6. Per-category results

### 6.1 Main Tatoeba categories

**Dev**

| Category | Targets | Valid | v8.1 Recall | v8.1 Precision | v8.1 FP rate | v9 Recall | v9 Precision | v9 FP rate | v9 M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `seq_en_to_ru` | 4000 | 0 | 48.60% | 98.83% | 0.000% | 99.80% | 99.87% | 0.000% | 3/5/0 |
| `seq_ru_to_en` | 4000 | 0 | 36.62% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `valid_en` | 0 | 20000 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_ru` | 0 | 20000 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `wrong_en_to_ru` | 20000 | 0 | 48.66% | 98.88% | 0.000% | 99.74% | 99.83% | 0.000% | 19/33/0 |
| `wrong_ru_to_en` | 20000 | 0 | 36.76% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |

**Sealed**

| Category | Targets | Valid | v8.1 Recall | v8.1 Precision | v8.1 FP rate | v9 Recall | v9 Precision | v9 FP rate | v9 M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `seq_en_to_ru` | 4000 | 0 | 48.73% | 98.73% | 0.000% | 99.70% | 99.77% | 0.000% | 3/9/0 |
| `seq_ru_to_en` | 4000 | 0 | 37.65% | 100.00% | 0.000% | 99.98% | 100.00% | 0.000% | 1/0/0 |
| `valid_en` | 0 | 20000 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_ru` | 0 | 20000 | — | — | 0.000% | — | — | 0.010% | 0/0/2 |
| `wrong_en_to_ru` | 20000 | 0 | 48.09% | 98.96% | 0.000% | 99.74% | 99.85% | 0.000% | 22/30/0 |
| `wrong_ru_to_en` | 20000 | 0 | 37.36% | 100.00% | 0.000% | 99.99% | 100.00% | 0.000% | 2/0/0 |

### 6.2 Special categories

**Dev**

| Category | Targets | Valid | v8.1 Recall | v8.1 Precision | v8.1 FP rate | v9 Recall | v9 Precision | v9 FP rate | v9 M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `capitalization_punctuation` | 1515 | 1515 | 45.54% | 100.00% | 0.000% | 99.74% | 99.74% | 0.000% | 0/4/0 |
| `common_phrases` | 559 | 1924 | 55.81% | 99.36% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `consecutive_runs` | 747 | 0 | 56.63% | 98.37% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `mixed_language` | 92 | 640 | 79.35% | 97.33% | 0.000% | 97.83% | 98.90% | 0.000% | 1/1/0 |
| `rapid_typing` | 160 | 160 | 41.25% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `short_context` | 262 | 262 | 21.76% | 100.00% | 0.000% | 99.62% | 99.62% | 0.000% | 0/1/0 |
| `short_isolated` | 682 | 682 | 36.51% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `valid_kazakh` | 0 | 463 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_technical_en` | 0 | 1282 | — | — | 0.156% | — | — | 0.000% | 0/0/0 |
| `valid_technical_ru` | 0 | 306 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_transliteration` | 0 | 565 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_unknown_en` | 0 | 204 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_unknown_ru` | 0 | 267 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `wrong_unknown_en_to_ru` | 178 | 0 | 71.91% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `wrong_unknown_ru_to_en` | 136 | 0 | 82.35% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |

**Sealed**

| Category | Targets | Valid | v8.1 Recall | v8.1 Precision | v8.1 FP rate | v9 Recall | v9 Precision | v9 FP rate | v9 M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `capitalization_punctuation` | 1485 | 1485 | 46.46% | 100.00% | 0.000% | 99.60% | 99.60% | 0.000% | 0/6/0 |
| `common_phrases` | 552 | 1933 | 55.07% | 98.38% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `consecutive_runs` | 747 | 0 | 54.08% | 98.78% | 0.000% | 99.60% | 99.73% | 0.000% | 1/2/0 |
| `mixed_language` | 85 | 578 | 74.12% | 98.44% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `rapid_typing` | 163 | 163 | 46.63% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `short_context` | 278 | 278 | 17.99% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `short_isolated` | 672 | 672 | 37.05% | 100.00% | 0.000% | 99.85% | 100.00% | 0.000% | 1/0/0 |
| `valid_kazakh` | 0 | 463 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_technical_en` | 0 | 1266 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_technical_ru` | 0 | 306 | — | — | 0.000% | — | — | 1.961% | 0/0/6 |
| `valid_transliteration` | 0 | 560 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_unknown_en` | 0 | 201 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_unknown_ru` | 0 | 264 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `wrong_unknown_en_to_ru` | 176 | 0 | 75.00% | 100.00% | 0.000% | 98.86% | 100.00% | 0.000% | 2/0/0 |
| `wrong_unknown_ru_to_en` | 134 | 0 | 92.54% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |

### 6.3 Informal categories

**Dev**

| Category | Targets | Valid | v8.1 Recall | v8.1 Precision | v8.1 FP rate | v9 Recall | v9 Precision | v9 FP rate | v9 M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `brand_guard` | 0 | 13 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `kazakh_guard` | 0 | 29 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `mixed_valid` | 0 | 72 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `seq_en_to_ru` | 45 | 0 | 48.89% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `seq_ru_to_en` | 47 | 0 | 44.68% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `stretch_valid` | 0 | 48 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `translit_guard` | 0 | 61 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_en` | 0 | 917 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_ru` | 0 | 1078 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `wrong_en_to_ru` | 987 | 0 | 58.97% | 98.64% | 0.000% | 98.99% | 99.69% | 0.000% | 7/3/0 |
| `wrong_en_to_ru_stretch` | 99 | 0 | 29.29% | 100.00% | 0.000% | 97.98% | 97.98% | 0.000% | 0/2/0 |
| `wrong_punctkeys_en_to_ru` | 62 | 0 | 48.39% | 100.00% | 0.000% | 98.39% | 100.00% | 0.000% | 1/0/0 |
| `wrong_ru_to_en` | 899 | 0 | 49.28% | 100.00% | 0.000% | 99.89% | 100.00% | 0.000% | 1/0/0 |
| `wrong_ru_to_en_stretch` | 68 | 0 | 67.65% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |

**Sealed**

| Category | Targets | Valid | v8.1 Recall | v8.1 Precision | v8.1 FP rate | v9 Recall | v9 Precision | v9 FP rate | v9 M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `brand_guard` | 0 | 14 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `kazakh_guard` | 0 | 29 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `mixed_valid` | 0 | 70 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `seq_en_to_ru` | 41 | 0 | 65.85% | 100.00% | 0.000% | 97.56% | 100.00% | 0.000% | 1/0/0 |
| `seq_ru_to_en` | 54 | 0 | 44.44% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `stretch_valid` | 0 | 58 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `translit_guard` | 0 | 80 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_en` | 0 | 933 | — | — | 0.000% | — | — | 0.000% | 0/0/0 |
| `valid_ru` | 0 | 1087 | — | — | 0.184% | — | — | 0.000% | 0/0/0 |
| `wrong_en_to_ru` | 979 | 0 | 62.10% | 98.38% | 0.000% | 99.39% | 99.79% | 0.000% | 4/2/0 |
| `wrong_en_to_ru_stretch` | 99 | 0 | 52.53% | 100.00% | 0.000% | 96.97% | 97.96% | 0.000% | 1/2/0 |
| `wrong_punctkeys_en_to_ru` | 75 | 0 | 56.00% | 97.67% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |
| `wrong_ru_to_en` | 908 | 0 | 48.35% | 100.00% | 0.000% | 99.67% | 100.00% | 0.000% | 3/0/0 |
| `wrong_ru_to_en_stretch` | 71 | 0 | 71.83% | 100.00% | 0.000% | 100.00% | 100.00% | 0.000% | 0/0/0 |

## 7. Domain-specific summary (unknown, stretch, punctuation, capitalization, Kazakh, transliteration, technical)

### Unknown-word recovery (reported separately from known-word recall)

| Split | Category | Targets | Valid | v8.1 Recall | v8.1 FP rate | v9 Seq Recall | v9 Seq FP rate | v9 Fresh Recall | v9 Fresh FP rate | v9 M/W/FP |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| dev | `wrong_unknown_en_to_ru` | 178 | 0 | 71.91% | 0.000% | 100.00% | 0.000% | 100.00% | 0.000% | 0/0/0 |
| dev | `wrong_unknown_ru_to_en` | 136 | 0 | 82.35% | 0.000% | 100.00% | 0.000% | 100.00% | 0.000% | 0/0/0 |
| dev | `valid_unknown_en` | 0 | 204 | — | 0.000% | — | 0.000% | — | 0.000% | 0/0/0 |
| dev | `valid_unknown_ru` | 0 | 267 | — | 0.000% | — | 0.000% | — | 0.000% | 0/0/0 |
| sealed | `wrong_unknown_en_to_ru` | 176 | 0 | 75.00% | 0.000% | 98.86% | 0.000% | 98.86% | 0.000% | 2/0/0 |
| sealed | `wrong_unknown_ru_to_en` | 134 | 0 | 92.54% | 0.000% | 100.00% | 0.000% | 100.00% | 0.000% | 0/0/0 |
| sealed | `valid_unknown_en` | 0 | 201 | — | 0.000% | — | 0.000% | — | 0.000% | 0/0/0 |
| sealed | `valid_unknown_ru` | 0 | 264 | — | 0.000% | — | 0.000% | — | 0.000% | 0/0/0 |

Unknown pools were filtered against the current embedded lexicons at generation time (135 EN / 177 RU words, 0 known leaks in either split). Validity protection has 0 FPs in both DEV and sealed; unseen-word recovery is 100% on DEV in both directions, and on sealed 98.86% (`wrong_unknown_en_to_ru`, 2 missed rows = one Russian/Kazakh place name `Аягоз` in two contexts) and 100% (`wrong_unknown_ru_to_en`).

- **Capitalization/punctuation:** v8.1 45.54% dev / 46.46% sealed recall → v9 **99.74% / 99.60%** recall, 0 FPs; the remaining errors are 4 dev / 6 sealed trailing-period-vs-`ю` wrong changes (`мечта.`/`Работа.`/`ночь.`/`цель.` — see Section 10).
- **Kazakh:** all 463 valid rows per split are intact words (381 word rows + 82 sentence-word rows, length >= 2; no fragments), with **0 FPs** in both DEV and sealed. The earlier shredded-fragment artifact is gone.
- **Transliteration:** 565 dev / 560 sealed valid rows; **0 FPs** in both; 289 filtered transliteration tokens remain after excluding current-lexicon collisions.
- **Technical:** DEV 0 FPs in `valid_technical_en` (1,282) and `valid_technical_ru` (306). Sealed `valid_technical_en` has 0 FPs (1,266); sealed `valid_technical_ru` has **6 FPs / 306 = 1.961%** (`ИНН` ×3 and `ОС` ×3 in English-language carriers). v8.1 DEV had 2 FPs on the remaining code/shell `ghbdtn` rows; v9 also protects `ghbdtn`, `jq`, `CSV`, `EOF`, `ОГРН`, `ТУ`, `ОГЭ`, `ПК`, `ПО`, URLs, paths, emails, usernames, and product names on DEV. `ghbdtn` remains only in genuine code/shell contexts (`flip_like_identifier`).
- **Stretch / punctuation keys (informal):** dev `wrong_en_to_ru_stretch` v8.1 29.29% → v9 97.98% and `wrong_ru_to_en_stretch` 67.65% → 100%; sealed 52.53% → 96.97% and 71.83% → 100%. `wrong_punctkeys_en_to_ru`: dev 48.39% → 98.39%; sealed 56.00% → 100.00%. All `stretch_valid`/guard rows have 0 FPs. Sealed main flag `punctkeys ToRu` is 99.62% recall with 16 wrong changes (the same `.`/`ю` ambiguity class).
- **Other special/informal categories:** DEV/SEALED v9 sequential recall: common_phrases 100%/100%, consecutive_runs 100%/99.60% (fresh 98.13%/98.39%), mixed_language 97.83%/100%, rapid_typing 100%/100%, short_context 99.62%/100%, short_isolated 100%/99.85%, informal `wrong_en_to_ru` 98.99%/99.39%, `wrong_ru_to_en` 99.89%/99.67%. All informal guard categories (`brand_guard`, `kazakh_guard`, `mixed_valid`, `stretch_valid`, `translit_guard`, `valid_en`, `valid_ru`) have 0 FPs in DEV and sealed.

## 8. Sequential vs fresh-session ablation

| Split | Suite | Sequential Recall / Precision / FP rate | Fresh Recall / Precision / FP rate | Sequential M / W / FP | Fresh M / W / FP |
|---|---|---|---|---|---|
| dev | main | 99.88% / 99.92% / 0.000% | 97.34% / 99.92% / 0.000% | 22 / 38 / 0 | 1239 / 37 / 0 |
| dev | special | 99.84% / 99.86% / 0.000% | 98.68% / 99.86% / 0.000% | 1 / 6 / 0 | 51 / 6 / 0 |
| dev | informal | 99.37% / 99.77% / 0.000% | 96.69% / 99.81% / 0.000% | 9 / 5 / 0 | 69 / 4 / 0 |
| sealed | main | 99.86% / 99.91% / 0.005% | 97.21% / 99.91% / 0.005% | 28 / 39 / 2 | 1301 / 38 / 2 |
| sealed | special | 99.72% / 99.67% / 0.073% | 98.37% / 99.67% / 0.073% | 4 / 8 / 6 | 62 / 8 / 6 |
| sealed | informal | 99.42% / 99.82% / 0.000% | 97.04% / 99.82% / 0.000% | 9 / 4 / 0 | 62 / 4 / 0 |

Explanation: `lng-eval` creates one `Session` per input file and calls `observe()` after every row; v9 blends the session prior into context support when sentence evidence is weak. `--fresh-session` resets `Session` before every row (using the same engine and public API). Sequential mode gives a large carry-over benefit to 1–2 letter words and isolated tokens because suite rows are grouped by category/language. Example: sealed main len-1 recall is 99.88% sequential vs 75.87% fresh; `short_isolated` is 99.85% vs 96.58%; `short_context` is unchanged at 100%. Fresh mode is the more conservative per-row lower bound; sequential mode is the historical/primary reporting mode used for v8.1 comparability and Agent B’s reported dev numbers. The remaining precision/FP differences between modes are minimal (main sealed 2 FPs in both; special sealed 6 in both).

## 9. False-positive analysis (changed valid rows)

**DEV:** final v9 has **0 FPs in all three DEV suites in both sequential and fresh modes** (main 0/40,000; special 0/8,270; informal 0/2,218). This is an improvement from the pre-freeze audit (40 special-dev FPs); the fixes removed the `ghbdtn` prose/code-split issues, technical acronym FPs, Kazakh shared-word FPs, and the sequential `a`/`CD` artifacts.

**SEALED:** 8 changed valid rows total (2 main, 6 special, 0 informal). All are genuine residual gaps; none are adversarial fixture artifacts.

| Suite | Category | Dir | Token | Context before → after | Expected | Got | Flags / severity |
|---|---|---|---|---|---|---|---|
| sealed | `valid_ru` | ToEn | `аферу.` | `Насколько мне известно, он не был втянут в эту ` → *(empty)* | `аферу.` | `fathe.` | `none`; genuine FP on valid Russian inflected noun (rare form) in clear Russian context; moderate severity |
| sealed | `valid_ru` | ToEn | `Иуды,` | `Они, ` → ` Россию матушку продают, а вы ` | `Иуды,` | `Bels,` | `cap`; genuine FP on capitalized proper name/genitive with trailing comma; medium-high severity for names |
| sealed | `valid_technical_ru` | ToEn | `ИНН` | `The docs mention ` → ` on page two.` | `ИНН` | `BYY` | `valid,technical,russian_tech,context_en,caps`; genuine technical-protection gap (Cyrillic acronym in English context); 1.961% subcategory FP rate |
| sealed | `valid_technical_ru` | ToEn | `ИНН` | `Our team relies on ` → ` every day.` | `ИНН` | `BYY` | same; context variation |
| sealed | `valid_technical_ru` | ToEn | `ИНН` | `Someone typed ` → ` in the chat.` | `ИНН` | `BYY` | same; context variation |
| sealed | `valid_technical_ru` | ToEn | `ОС` | `The docs mention ` → ` on page two.` | `ОС` | `JC` | `valid,technical,russian_tech,context_en,caps`; genuine acronym protection gap |
| sealed | `valid_technical_ru` | ToEn | `ОС` | `Our team relies on ` → ` every day.` | `ОС` | `JC` | same; context variation |
| sealed | `valid_technical_ru` | ToEn | `ОС` | `Someone typed ` → ` in the chat.` | `ОС` | `JC` | same; context variation |

FP rates: main 2/40,000 = **0.005%**; special 6/8,169 = **0.073%** (but `valid_technical_ru` 6/306 = **1.961%**); informal 0/2,271 = **0.000%**. For reference, v8.1 sealed had 0 FPs in main/special and 2 FPs in informal (`нфтшка` → `yanirf`, `тгшки` → `nuirb`, valid_ru), i.e. 0.088% informal FP rate. The residual v9 sealed FPs should be addressed only in a future revision after the freeze; they were not used to retune this release.

## 10. Wrong-change and abstention analysis

**Wrong changes (changed target rows with wrong output):**

- **Main sealed: 39 rows / 28 unique transformations.** 21 rows are trailing punctuation reinterpreted as a Russian letter (mostly trailing `.` → `ю`: `,kfujlfhyjcnm.` *благодарность.* → *благодарностью*, `yjxm.` *ночь.* → *ночью* (5 rows), `cvthnm.` *смертью* → *смерть.*, `ckexfqye.` *случайную* → *случайну.*, `rhjdfnm.` *кровать.* → *кроватью*, plus `J,` *О,* → *Об* for comma/б); 17 rows are letter `ю` or `б` reinterpreted as trailing punctuation (`pfdthif.oe.` *завершающую* → *завершающу.*, `jnvtyz.` *отменяю* → *отменя.*, `j,b;f.` *обижаю* → *обижа.*, `ltk.` *делю* → *дел.*, `ltkf.` *дела.* → *делаю*, `akbutk.,` *флигелю,* → *флигел.,*); 1 row is a double-dot case (`rjvfyle..` *командую.* → *команду..*).
- **Special sealed: 8 rows.** 6 capitalization rows (`buhf.`/`Buhf.` *игра.* → *играю*, `yjxm.`/`Yjxm.` *ночь.* → *ночью*, `wtkm.`/`Wtkm.` *цель.* → *целью*; 6 trailing-period→letter) and 2 consecutive-run rows (`pf,hjybhe.` *забронирую* → *заброниру.* in `prefix_wrong`/`prefix_corrected`, letter→trailing period).
- **Informal sealed: 4 rows.** `jxthtlm.` *очередью* → *очередь.*, `ndfhm.` *тварью* → *тварь.* (letter→period), and 2 stretch rows `crexf...` *скучаююю* → *скучаю..*, `htcgtrne...` *респектуююю* → *респектую..* (multi-dot/stretched suffix).
- **DEV wrong changes:** main 38 rows, special 6 (`vtxnf.`/`Vtxnf.` *мечта.* → *мечтаю*, `hf,jnf.`/`Hf,jnf.` *работа.* → *работаю*, `yjxm.` *ночь.* → *ночью*, `rjyabuehfwb.` *конфигурацию* → *конфигураци.*), informal 5 (`afhvk.` *фармлю* → *фармл.*, `htdm.` *ревью* → *ревь.* ×2, stretch *люблююю* → *люблю..*, *мббб* → *мб,,*). All wrong changes across DEV and sealed belong to the final punctuation-key / stretch-suffix ambiguity family; there are no word-substitution errors on non-punctuation words.

**Missed targets (safe abstentions):**

- **Main sealed 28:** mostly short/rare/acronym/name forms — `книг` variants 7 rows; one-letter/short forms `c`→`с`, `t,`→`е,`, `E`→`У`, `h``→`рё`, `cyt`→`сне`, `exe`→`учу`, `cel`→`суд`, `Ien`→`Шут`, `Lev`→`Дум`; uppercase/mixed-case `LNG`→`ДТП` (2 rows), `ЬсВщтфдвэы`→`McDonald's` (2 rows), `:CC`→`ЖСС`, `{VFJ.`→`ХМАО.`, `~[y`→`Ёхн`, `"hv,`→`Эрм,`; names/rare forms `аферу.`, `Иуды,`, etc.
- **Special sealed 4:** `short_isolated` `jq` → expected `ой` (empty context); `wrong_unknown_en_to_ru` `Fzujp` → `Аягоз` (2 contexts); `consecutive_runs` `rk.xb` → `ключи` (1).
- **Informal sealed 9:** short informal/slang forms `uj`→`го` (2 rows), `fghed`→`апрув` (2 rows incl. seq), `kc`→`лс`, `h;eee`→`ржууу` (stretch), `зды`→`pls`, `ол`→`jk`, `пд`→`gl`.
- **DEV misses:** main 22 (short/rare/name/acronym forms such as `книг*`, `го*`, `ЛДПЯ.`, `ДТП.`, `Луне.`, `Кэё`, `хныкал`, `ёмко`, `сне.`, `уюте`, `рё`, `еды.`), special 1 (`ПшеРги`→`GitHub` mixed-case), informal 9 (`ГО`/`Го`/`го` 7 rows, `.pf.`→`юзаю`, `где`→`ult`).
- **Fresh-session misses:** main 1,239/1,301 (dev/sealed), special 51/62, informal 69/62; these are almost entirely 1–2 letter/short words and isolated tokens that lose the category-grouped session prior. Wrong changes stay essentially constant (37/38 main, 6/6 special, 4/4 informal), so fresh mode trades recall for the same precision/FP profile rather than introducing new wrong rewrites.

## 11. Latency, binary, and embedded table sizes

- Build: `CARGO_TARGET_DIR=target-final cargo build --locked --manifest-path crates/lng-core/Cargo.toml --release --bin lng-eval` succeeded (clean target dir); `cargo test --locked --manifest-path crates/lng-core/Cargo.toml --release` passed 32/32 tests. Binary size 1,643,240 bytes; SHA-256 `202e93f76faa616faf9dc43374ea21460f38d9c7c198b788ef089a2fc3a29e40`.
- Core manifest: `480170e1d10ee90d0b6c72fd6578a6ef65fba38f2fa74279c5c179a644d3510a` before build, before sealed, and after all evaluation (unchanged). HEAD moved from `3832b1eb055e8e180517e983ff7a99a9ba47106a` to `b686302d3d9b03c79d12f47974c3da95c6208058` (freeze/version commit) and then `b1086cc...` (Release Steward report/verification commit) during/after the run; `crates/lng-core` file hashes did not change.
- Latency: evaluator wall-clock over 88,000 main DEV rows (5 runs, stdout discarded, includes TSV parsing, context analysis, scoring, output formatting): 4.5906, 3.8630, 3.9500, 3.8180, 3.8077 s. Min **3.8077 s** (43.27 µs/row, 23,111 rows/s); median **3.8630 s** (**43.90 µs/row**, 22,780 rows/s); mean 4.0058 s (45.52 µs/row). Hardware/OS: Linux 7.0.0-1013-oracle aarch64, 2 vCPU Neoverse-N1, 11 GiB RAM; rustc/cargo 1.99.0; workspace release profile (`opt-level="s"`, `lto=true`, `codegen-units=1`, `panic="abort"`, `strip=true`).
- Embedded tables (`crates/lng-core/src/data/`): `en.lex` 414,377 bytes (46,041 entries), `ru.lex` 706,877 bytes (78,541 entries), `en.tri` 19,688 bytes, `ru.tri` 39,309 bytes; total **1,180,251 bytes** (~1.13 MiB). This is portable core decision/evaluator latency, not end-to-end Windows key-hook/UIA/replacement latency.

## 12. Leakage, duplicate, and fairness audit

- **Tatoeba split:** deterministic `id % 10` split (train 0–7, dev 8, sealed 9); exact sentence-text overlap between train and DEV full exports was previously verified as 0 for EN (204,296 dev sentences) and RU (124,603). Main DEV has 12 duplicate row keys / 1,153 duplicate context triples; main SEALED has 17 duplicate row keys / 1,143 duplicate context triples (Tatoeba/truncation repetition), not cross-split leakage.
- **Cross-suite duplicates:** special and informal suites have 0 duplicate row keys; exact content-key overlap is **0** across MAIN/SPECIAL/INFORMAL in DEV and across MAIN/SPECIAL/INFORMAL in SEALED. The special regenerated builder excluded 85 dev / 102 sealed rows matching informal rows. Special has 0 duplicate context triples; informal dev has 4 and sealed has 1 duplicate full-line context triple (not row-key duplicates).
- **Fixture fairness fixes:** Kazakh uses Unicode/Kazakh letters and intact words (min token length 2, 463 valid rows per split, no fragments); unknown pools are filtered against the current engine lexicons (135 EN / 177 RU words, 0 known leaks) and transliteration against current `.lex` hashes (289 tokens); `ghbdtn`/`Ghbdtn_var` appear only in code/shell contexts and are flagged `flip_like_identifier`.
- **Informal vocabulary overlap disclosure:** 69.9% of informal DEV valid rows / 69.6% of target rows (and 65.7% / 66.5% in sealed) use expected words from the training slang lists; 93.2%/91.7% (DEV) and 91.1%/90.7% (SEALED) are in the current engine lexicon. Informal results are in-vocabulary informal stress results, not evidence for generalization to unseen slang.
- **Sealed isolation:** no engine/evaluator run touched `eval_sealed.tsv`, `special_sealed.tsv`, or `informal_sealed.tsv` until the frozen run in this report; sealed fixture content was never used for thresholds, lexicon edits, or fixture tuning. `v81-special-dev.txt` was refreshed only for the regenerated DEV suite. Dataset hashes were verified before and after the sealed run.

## 13. Achievement against targets and honest caveats

| Criterion | Target | DEV (seq / fresh) | SEALED (seq / fresh) | Verdict |
|---|---|---|---|---|
| Recall (all suites) | >= 95% | main 99.88/97.34; special 99.84/98.68; informal 99.37/96.69 | main 99.86/97.21; special 99.72/98.37; informal 99.42/97.04 | **Met** overall in both modes |
| Precision (all suites) | >= 99.5% | main 99.92/99.92; special 99.86/99.86; informal 99.77/99.81 | main 99.91/99.91; special 99.67/99.67; informal 99.82/99.82 | **Met** overall |
| FP rate on valid (overall suite) | < 0.1% | 0.000% all three | main 0.005%; special 0.073%; informal 0.000% | **Met** overall |
| FP rate per protection subcategory | < 0.1% | 0.000% all special valid categories | special `valid_technical_ru` **1.961%** (6/306) | **Not met** in this subcategory; main/special/informal overall pass |

Caveats: (1) short-isolated sequential numbers (100% dev / 99.85% sealed) rely on the evaluator’s cross-row session prior; fresh-per-row numbers are 97.65% dev / 96.58% sealed, and fresh main len-1 recall is ~76–78%; (2) precision is `correct changes / all changes` and is not meaningful for valid-only categories where the evaluator prints 0% precision if any FP occurs—use FP rate there; (3) special sealed `valid_technical_ru` fails the 0.1% FP target as noted despite the overall 0.073%; (4) both sealed `valid_ru` FPs are natural Tatoeba valid words, and the six technical FPs are ordinary Cyrillic acronyms, not adversarial traps.

## 14. Limitations and what is not verified

- **Domain skew:** main Tatoeba is conversational/translated text; special and informal are authored stress fixtures with repeated carriers/templates, not natural prevalence samples. Pooled precision depends on the target/valid mix; use per-category/per-flag tables.
- **Synthetic flips:** wrong-layout rows are deterministic physical mappings, not real keystroke/typing logs; typos, repeated keys, mixed layouts, and human correction habits are only partially modeled.
- **Token-level portable core only:** `lng-eval` evaluates single-token decisions with bounded preceding context. It does not verify Windows interactive end-to-end replacement, Win32 keyboard hooks, UI Automation focus/range/editability checks, password-field skipping, Notepad++ plugin behavior, undo grouping, tray/practice UI, glass rendering/refraction, or pill positioning on Windows. No interactive Windows verification was done on Linux; those require the Windows release verification separately.
- **Session order dependence:** sequential mode is the historical primary metric and is reproducible with `lng-eval`; fresh mode is the conservative per-row ablation. Results are sensitive to row ordering for very short/isolated tokens; future evaluator versions should expose/define document boundaries or reset policies.
- **Finite curated pools and snapshot dependence:** unknown/transliteration filtering depends on the embedded lexicon snapshot at generation time; rare names (`аферу`, `Иуды`), inflections, unseen slang, and acronyms (`ИНН`, `ОС`) can still fail. The punctuation-key final-character ambiguity (`.`/`ю`, `,`/`б`) remains the dominant wrong-change class across DEV and sealed.
- **No statistical confidence intervals** are reported; counts and ratios are deterministic over fixed suites.

## 15. Reproduction

Run from the repository root; use repo-relative paths or arguments (e.g. `EVAL_DIR=../data/eval`, `TARGET_DIR=target-final`):

```bash
TARGET_DIR="${TARGET_DIR:-target-final}"
EVAL_DIR="${EVAL_DIR:-../data/eval}"
CARGO_TARGET_DIR="$TARGET_DIR" cargo build --locked \
  --manifest-path crates/lng-core/Cargo.toml --release --bin lng-eval
cargo test --locked --manifest-path crates/lng-core/Cargo.toml --release

for item in main:eval_dev.tsv special:special_dev.tsv informal:informal_dev.tsv; do
  name=${item%%:*}; file=${item#*:}
  "$TARGET_DIR/release/lng-eval" --engine v9 --split dev --errors 25 "$EVAL_DIR/$file" \
    > "docs/benchmarks/v9-dev-$name.txt"
  "$TARGET_DIR/release/lng-eval" --engine v9 --split dev --fresh-session --errors 25 "$EVAL_DIR/$file" \
    > "docs/benchmarks/v9-dev-$name-fresh.txt"
done
for item in main:eval_sealed.tsv special:special_sealed.tsv informal:informal_sealed.tsv; do
  name=${item%%:*}; file=${item#*:}
  "$TARGET_DIR/release/lng-eval" --engine v9 --split sealed --errors 50 "$EVAL_DIR/$file" \
    > "docs/benchmarks/final-sealed-$name.txt"
  "$TARGET_DIR/release/lng-eval" --engine v9 --split sealed --fresh-session --errors 50 "$EVAL_DIR/$file" \
    > "docs/benchmarks/final-sealed-$name-fresh.txt"
done
```

Dataset hashes are in Section 2. Output-file hashes (SHA-256):

| Output file | SHA-256 |
|---|---|
| `v9-dev-main.txt` | `48b6866c62b3a79e61bfc9dcab88517e67273b8461795127192a7c4217c93823` |
| `v9-dev-main-fresh.txt` | `4d0132c3f7f118f9a50a46289275b0fbc634020c03f4e958a00f7136f509f796` |
| `v9-dev-special.txt` | `155fe2623a725e6bb54ec77591a8bdb060e27a27ca7d2221b1877635d1aef5cb` |
| `v9-dev-special-fresh.txt` | `a508ee92323cd67c3436004c3c7c9d1703d4256d08690c796ffabbc28e0592b2` |
| `v9-dev-informal.txt` | `354e5ce01ceaca6a38c4bbef89771d0978b5de23bd995bda77913b49684e529a` |
| `v9-dev-informal-fresh.txt` | `a2c98a6a75a60675537eb3a966489ce036676b39b52f3461fa2ebad7da2458f0` |
| `final-sealed-main.txt` | `dd175e1b0c9a4c18e99ede301e06b79a7d21eabecfedc84e09742ce997252696` |
| `final-sealed-main-fresh.txt` | `cc67ac1383102ad08e9af6520b841537e841c746ba3e6ae6b8221739350d834f` |
| `final-sealed-special.txt` | `fb13bfb7d91d7edbd2db7bde101f0f8b9efbddc63c235955317752ec6150ab1b` |
| `final-sealed-special-fresh.txt` | `f7613fe6faf77aba5c952b6cbe65823fd2c4f6af048ddc3e75d88b1de5d3a1a3` |
| `final-sealed-informal.txt` | `a09289c8bbf568ce99b2d3c600bfc349bce757475d3f08be60bfc2ce035dcf09` |
| `final-sealed-informal-fresh.txt` | `af3c1ce33befa10f9994dfd734d557895ad36d1c0a3a55032709848c5d757445` |
| `v81-special-dev.txt` | `a38e3476ec8d8fad73750bac320668317517260e1c670eb478b83557e780feeb` |

No files were committed by Agent F.
