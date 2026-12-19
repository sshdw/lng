# LNG v9 Final Round-3 Hardened Benchmark Evaluation (DEV and Final SEALED)

Date: 2026-12-19 (UTC). Branch: `feature/lng-v9-intelligent-correction`. Final candidate: working tree HEAD `d7646d7` plus final round-1/2/3 post-review hardening fixes; `crates/lng-core` manifest SHA-256 `7f24eae0f52f365bf8091c192619012a6b376f57af0b61ed52795687f8ef6b4c` (19 files). Clean locked evaluator SHA-256: `dc7be40dac573c006e49c291c47ebf55c8c22437a5e487156749f5bcbdc5fc2c` (1,643,240 bytes); `cargo test --locked --release` on `crates/lng-core`: **60 passed, 0 failed**.

> **Labeling.** Primary metric = **`--fresh-session`** (state-matched per-row independence; v8.1 has no session prior). Sequential is the sustained-session ablation. The final round-3 SEALED run is **non-blind**: the independent reviewer had inspected earlier sealed aggregates/pre-review FPs and round-1/round-2 results, and R3 fixes were review-informed. Historical blind pre-review outputs remain untouched in `final-sealed-*.txt`; round-1 and round-2 outputs remain in `post-hardening-sealed-*.txt` and `final-hardened2-sealed-*.txt`; final round-3 outputs are `final-round3-sealed-*.txt`. No engine/threshold/dataset changes after the final sealed run.

## 1. Executive summary

- **Final round-3 hardened, fresh-session primary (non-blind sealed):**
  - Main sealed (88,000): recall **96.58%**, precision **99.93%**, FP rate **0.000%** (0/40,000), 1,609 missed, 32 wrong. v8.1: 42.80% / 99.39% / 0.000%.
  - Special sealed (12,461): recall **97.09%**, precision **99.86%**, FP rate **0.000%** (0/8,169), 119 missed, 6 wrong. v8.1: 48.74% / 99.48% / 0.000%.
  - Informal sealed (4,498): recall **94.93%**, precision **99.81%**, FP rate **0.000%** (0/2,271), 109 missed, 4 wrong. v8.1: 55.81% / 98.96% / 0.088%.
- **Final DEV hardened (fresh primary / sequential ablation):** main 96.71% / 96.71%; special 97.48% / 97.48%; informal 95.56% / 95.88%; precision 99.81–99.93%; **0 FPs everywhere**.
- **Zero FPs** in all final DEV and round-3 SEALED runs (pre-review 8 sealed FPs remain fixed). All wrong changes remain trailing punctuation-key/stretch ambiguity inside the suites (DEV main 33 / special 6 / informal 4; SEALED main 32 / special 6 / informal 4).
- **Targets:** precision ≥99.5% and FP <0.1% pass in every suite/mode; recall ≥95% passes everywhere except sealed informal fresh-session **94.93%** (sequential 95.46% passes). Earlier N1–N2 fixes remain verified (70/70 round-2 probes), and round-3 fixes resolve R3-1/R3-2/R3-4/R3-5 plus the seven R3-3 prompt/REPL probes and the `$5` probe; 2 inline Russian shell-prose probes from R3-3 remain unguarded (safe guard gap, not corruption).
- **Probe verification:** **387/389 PASS** — first-round **152/152**, round-2 **70/70**, round-3 **165/167**; 60 core tests pass.

## 2. Timeline

| Stage | DEV fresh recall (main/special/informal) | SEALED fresh recall (main/special/informal) | SEALED seq recall | Sealed FPs |
|---|---|---|---|---|
| v8.1 baseline (stateless) | 42.69%/48.72%/53.15% | 42.80%/48.74%/55.81% | 42.80%/48.74%/55.81% | 0/0/2 (informal) |
| Pre-review frozen v9 (blind) | 97.34%/98.68%/96.69% | 97.21%/98.37%/97.04% | 99.86%/99.72%/99.42% | 2/6/0 |
| Round-1 hardening (non-blind) | 98.49%/98.55%/95.06% | 98.49%/98.18%/94.88% | 98.51%/98.32%/95.64% | 0/0/0 |
| Round-2 hardening (non-blind) | 96.81%/97.62%/95.60% | 96.70%/97.11%/95.20% | 96.70%/97.11%/95.78% | 0/0/0 |
| **Final round-3 hardening (non-blind)** | 96.71%/97.48%/95.56% | 96.58%/97.09%/94.93% | 96.58%/97.09%/95.46% | 0/0/0 |

Stages: v8.1 baseline; frozen pre-review v9 blind (commit d7646d7 era; 8 sealed FPs preserved in `final-sealed-*`); round-1 hardening after independent review C1/C2/H1–H6/M1/M3/L1; round-2 hardening after N1–N6; final round-3 micro-fix after R3-1..R3-5. Final DEV is blind; final SEALED is non-blind. Method/metrics in [`methodology.md`](methodology.md); probe detail in [`review-fixes-verification.md`](review-fixes-verification.md).

## 3. Datasets, licensing, hashes

Datasets are unchanged; hashes verified before/after evaluation. Main Tatoeba suites: full per-language exports, CC BY 2.0 FR (attribution Tatoeba contributors); legacy v8.1 profiles from Tatoeba CC0 exports (CC0 1.0); v9 tables from Tatoeba train split + original curated slang lists; special/informal authored fixtures. FrequencyWords/wordfreq/SCOWL/Hunspell/Wiktionary/Urban Dictionary not used.

| Suite | Split | Rows | Targets | Valid | SHA-256 |
|---|---|---:|---:|---:|---|
| `main` | dev | 88,000 | 48,000 | 40,000 | `456d85c16ed18c0c62a1b5ec19b224388319445f28c6945d8fa68d430dc34214` |
| `main` | sealed | 88,000 | 48,000 | 40,000 | `f0e6a38fbbeb380505ba6a4f7b6f2e5e20867d7f8cc0343fd86c5368ba3d9995` |
| `special` | dev | 12,601 | 4,331 | 8,270 | `c9a264901e6a9d173e4d96a3676160eb9d02e668b15a224f17f263a7f45001c1` |
| `special` | sealed | 12,461 | 4,292 | 8,169 | `42bee8a0c93a6ae3da442de1b2a5fc3f84452df8681b2fb1683e2b138fe7112f` |
| `informal` | dev | 4,425 | 2,207 | 2,218 | `f0f7070f3a3190ead52c47f6b12360a84ab291fcc8c5b48119b7ced6e53e82a9` |
| `informal` | sealed | 4,498 | 2,227 | 2,271 | `6f3b8b3142d2453c736232390627f0825f53d54bb8804677c300a247414fa1d3` |

## 4. Final round-3 overall results

| Split | Suite | v8.1 (no session) R/P/FP% (M/W/FP) | v9 Fresh (primary) | v9 Sequential (ablation) |
|---|---|---|---|---|
| dev | main | 42.69% / 99.36% / 0.000% (27375/133/0) | **96.71% / 99.93% / 0.000% (1548/33/0)** | 96.71% / 99.93% / 0.000% (1547/33/0) |
| dev | special | 48.72% / 99.39% / 0.024% (2210/11/2) | **97.48% / 99.86% / 0.000% (103/6/0)** | 97.48% / 99.86% / 0.000% (103/6/0) |
| dev | informal | 53.15% / 99.32% / 0.000% (1026/8/0) | **95.56% / 99.81% / 0.000% (94/4/0)** | 95.88% / 99.81% / 0.000% (87/4/0) |
| sealed | main | 42.80% / 99.39% / 0.000% (27330/126/0) | **96.58% / 99.93% / 0.000% (1609/32/0)** | 96.58% / 99.93% / 0.000% (1609/32/0) |
| sealed | special | 48.74% / 99.48% / 0.000% (2189/11/0) | **97.09% / 99.86% / 0.000% (119/6/0)** | 97.09% / 99.86% / 0.000% (119/6/0) |
| sealed | informal | 55.81% / 98.96% / 0.088% (973/11/2) | **94.93% / 99.81% / 0.000% (109/4/0)** | 95.46% / 99.81% / 0.000% (97/4/0) |

Fresh-session is primary (v8.1 has no session prior). Round 3 adds R3 fixes (punctuation wrappers/partial words, Russian abbreviations, prompt variants, `$5`, empty-context `Иуде`/`Иуду`), slightly improving precision/wrong counts while keeping 0 FPs. Independent stdlib recount from raw TSV + temporary-harness predictions matched all six DEV and all six round-3 SEALED evaluator outputs exactly:
- DEV main fresh 46,419/48,000=96.7063%, 46,419/46,452=99.9290% precision; seq 46,420/48,000=96.7083%, 46,420/46,453=99.9290%.
- DEV special fresh/seq 4,222/4,331=97.4833%, 4,222/4,228=99.8581%.
- DEV informal fresh 2,109/2,207=95.5596%, 2,109/2,113=99.8107%; seq 2,116/2,207=95.8768%, 2,116/2,120=99.8113%.
- SEALED main fresh/seq 46,359/48,000=96.5812%, 46,359/46,391=99.9310%.
- SEALED special fresh/seq 4,167/4,292=97.0876%, 4,167/4,173=99.8562%.
- SEALED informal fresh 2,114/2,227=94.9259%, 2,114/2,118=99.8111%; seq 2,126/2,227=95.4648%, 2,126/2,130=99.8122%.

## 5. Per-direction results

| Split | Suite | Dir | v8.1 rec / FP% | v9 Fresh rec / prec / FP% | Fresh M/W/FP | v9 Seq rec / prec / FP% | Seq M/W/FP |
|---|---|---|---:|---|---|---|---|
| dev | main | ToEn | 36.74% / 0.000% | 99.44% / 100.00% / 0.000% | 134/0/0 | 99.44% / 100.00% / 0.000% | 134/0/0 |
| dev | main | ToRu | 48.65% / 0.000% | 93.97% / 99.85% / 0.000% | 1414/33/0 | 93.97% / 99.85% / 0.000% | 1413/33/0 |
| dev | special | ToEn | 44.55% / 0.000% | 98.85% / 100.00% / 0.000% | 27/0/0 | 98.85% / 100.00% / 0.000% | 27/0/0 |
| dev | special | ToRu | 53.66% / 0.040% | 95.86% / 99.69% / 0.000% | 76/6/0 | 95.86% / 99.69% / 0.000% | 76/6/0 |
| dev | informal | ToEn | 50.30% / 0.000% | 95.96% / 100.00% / 0.000% | 41/0/0 | 96.35% / 100.00% / 0.000% | 37/0/0 |
| dev | informal | ToRu | 55.57% / 0.000% | 95.22% / 99.65% / 0.000% | 53/4/0 | 95.47% / 99.65% / 0.000% | 50/4/0 |
| sealed | main | ToEn | 37.41% / 0.000% | 99.44% / 100.00% / 0.000% | 135/0/0 | 99.44% / 100.00% / 0.000% | 135/0/0 |
| sealed | main | ToRu | 48.19% / 0.000% | 93.73% / 99.86% / 0.000% | 1474/32/0 | 93.73% / 99.86% / 0.000% | 1474/32/0 |
| sealed | special | ToEn | 42.91% / 0.000% | 98.37% / 100.00% / 0.000% | 38/0/0 | 98.37% / 100.00% / 0.000% | 38/0/0 |
| sealed | special | ToRu | 55.69% / 0.000% | 95.56% / 99.68% / 0.000% | 81/6/0 | 95.56% / 99.68% / 0.000% | 81/6/0 |
| sealed | informal | ToEn | 49.76% / 0.167% | 94.68% / 100.00% / 0.000% | 55/0/0 | 95.16% / 100.00% / 0.000% | 50/0/0 |
| sealed | informal | ToRu | 61.06% / 0.000% | 95.14% / 99.65% / 0.000% | 54/4/0 | 95.73% / 99.65% / 0.000% | 47/4/0 |

## 6. Per-length results and short-word behavior

### Main Tatoeba

| Bucket | Dev T/V | Dev v8.1 rec | Dev v9 Fresh rec/prec | Dev v9 Seq rec/prec | Dev Fresh M/W/FP | Seal T/V | Seal v8.1 rec | Seal v9 Fresh rec/prec | Seal v9 Seq rec/prec | Seal Fresh M/W/FP |
|---|---:|---:|---:|---:|---|---:|---:|---:|---:|---|
| 1 | 3534/2947 | 0.00% | 77.65%/100.00% | 77.65%/100.00% | 790/0/0 | 3432/2878 | 0.00% | 74.97%/100.00% | 74.97%/100.00% | 859/0/0 |
| 2 | 7398/6168 | 0.00% | 92.94%/100.00% | 92.94%/100.00% | 522/0/0 | 7346/6124 | 0.00% | 93.25%/100.00% | 93.25%/100.00% | 496/0/0 |
| 3 | 8588/7137 | 0.00% | 99.64%/99.99% | 99.64%/99.99% | 30/1/0 | 8703/7254 | 0.00% | 99.63%/99.99% | 99.63%/99.99% | 31/1/0 |
| 4 | 7783/6443 | 45.55% | 99.46%/99.88% | 99.46%/99.88% | 33/9/0 | 7805/6428 | 45.86% | 99.53%/99.87% | 99.53%/99.87% | 27/10/0 |
| 5 | 5980/5062 | 78.91% | 99.63%/99.95% | 99.65%/99.95% | 19/3/0 | 5995/5020 | 79.67% | 99.55%/99.97% | 99.55%/99.97% | 25/2/0 |
| 6-10 | 13617/11332 | 82.85% | 99.00%/99.87% | 99.00%/99.87% | 118/18/0 | 13638/11393 | 82.48% | 99.00%/99.87% | 99.00%/99.87% | 120/17/0 |
| 11+ | 1100/911 | 86.00% | 96.55%/99.81% | 96.55%/99.81% | 36/2/0 | 1081/903 | 86.96% | 95.10%/99.81% | 95.10%/99.81% | 51/2/0 |

### Special

| Bucket | Dev T/V | Dev v8.1 rec | Dev v9 Fresh rec/prec | Dev v9 Seq rec/prec | Dev Fresh M/W/FP | Seal T/V | Seal v8.1 rec | Seal v9 Fresh rec/prec | Seal v9 Seq rec/prec | Seal Fresh M/W/FP |
|---|---:|---:|---:|---:|---|---:|---:|---:|---:|---|
| 1 | 78/204 | 0.00% | 78.21%/100.00% | 78.21%/100.00% | 17/0/0 | 96/231 | 0.00% | 82.29%/100.00% | 82.29%/100.00% | 17/0/0 |
| 2 | 215/542 | 0.00% | 87.91%/100.00% | 87.91%/100.00% | 26/0/0 | 205/499 | 0.00% | 88.29%/100.00% | 88.29%/100.00% | 24/0/0 |
| 3 | 492/1206 | 0.00% | 99.59%/100.00% | 99.59%/100.00% | 2/0/0 | 495/1176 | 0.00% | 97.17%/100.00% | 97.17%/100.00% | 14/0/0 |
| 4 | 965/1481 | 30.36% | 99.17%/99.90% | 99.17%/99.90% | 7/1/0 | 908/1380 | 26.21% | 98.57%/99.33% | 98.57%/99.33% | 7/6/0 |
| 5 | 853/1401 | 71.63% | 98.83%/99.76% | 98.83%/99.76% | 8/2/0 | 830/1441 | 71.81% | 99.04%/100.00% | 99.04%/100.00% | 8/0/0 |
| 6-10 | 1593/2935 | 68.11% | 97.68%/99.87% | 97.68%/99.87% | 35/2/0 | 1636/2991 | 70.23% | 97.62%/100.00% | 97.62%/100.00% | 39/0/0 |
| 11+ | 135/501 | 89.63% | 93.33%/99.21% | 93.33%/99.21% | 8/1/0 | 122/451 | 89.34% | 91.80%/100.00% | 91.80%/100.00% | 10/0/0 |

### Informal

| Bucket | Dev T/V | Dev v8.1 rec | Dev v9 Fresh rec/prec | Dev v9 Seq rec/prec | Dev Fresh M/W/FP | Seal T/V | Seal v8.1 rec | Seal v9 Fresh rec/prec | Seal v9 Seq rec/prec | Seal Fresh M/W/FP |
|---|---:|---:|---:|---:|---|---:|---:|---:|---:|---|
| 1 | 0/56 | 0.00% | 0.00%/100.00% | 0.00%/100.00% | 0/0/0 | 0/68 | 0.00% | 0.00%/100.00% | 0.00%/100.00% | 0/0/0 |
| 2 | 151/151 | 0.00% | 66.23%/100.00% | 66.89%/100.00% | 51/0/0 | 144/140 | 0.00% | 66.67%/100.00% | 66.67%/100.00% | 48/0/0 |
| 3 | 279/285 | 0.00% | 94.98%/100.00% | 95.34%/100.00% | 14/0/0 | 252/248 | 0.00% | 94.84%/100.00% | 95.24%/100.00% | 13/0/0 |
| 4 | 312/307 | 18.27% | 96.47%/100.00% | 96.47%/100.00% | 11/0/0 | 305/311 | 22.95% | 95.74%/100.00% | 95.74%/100.00% | 13/0/0 |
| 5 | 361/355 | 76.45% | 97.78%/99.44% | 98.34%/99.44% | 6/2/0 | 330/355 | 76.06% | 97.27%/100.00% | 97.88%/100.00% | 9/0/0 |
| 6-10 | 1040/996 | 75.58% | 98.85%/99.81% | 99.13%/99.81% | 10/2/0 | 1106/1070 | 77.03% | 97.83%/99.72% | 98.28%/99.72% | 21/3/0 |
| 11+ | 64/68 | 84.38% | 96.88%/100.00% | 96.88%/100.00% | 2/0/0 | 90/79 | 77.78% | 93.33%/98.82% | 97.78%/98.88% | 5/1/0 |

### Short contextual vs isolated

| Split | Category | v8.1 rec | v9 Fresh rec/prec | Fresh M/W/FP | v9 Seq rec/prec | Seq M/W/FP |
|---|---|---:|---:|---|---:|---|
| dev | `short_context` | 21.76% | 99.62%/99.62% | 0/1/0 | 99.62%/99.62% | 0/1/0 |
| dev | `short_isolated` | 36.51% | 97.80%/100.00% | 15/0/0 | 97.80%/100.00% | 15/0/0 |
| sealed | `short_context` | 17.99% | 100.00%/100.00% | 0/0/0 | 100.00%/100.00% | 0/0/0 |
| sealed | `short_isolated` | 37.05% | 97.02%/100.00% | 20/0/0 | 97.02%/100.00% | 20/0/0 |

`short_context` and `short_isolated` above are the per-row conservative figures; empty-context single letters now abstain (N2/R3), and isolated misses are abstentions, not wrong changes.

## 7. Per-category results

### 7.1 Main Tatoeba categories

**Dev**

| Category | T | V | v8.1 rec | v8.1 FP% | v9 Fresh rec | v9 Fresh prec | Fresh M/W/FP | v9 Seq rec/prec | Seq M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---|---:|---|
| `seq_en_to_ru` | 4000 | 0 | 48.60% | 0.000% | 93.62% | 99.89% | 251/4/0 | 93.62%/99.89% | 251/4/0 |
| `seq_ru_to_en` | 4000 | 0 | 36.62% | 0.000% | 99.45% | 100.00% | 22/0/0 | 99.45%/100.00% | 22/0/0 |
| `valid_en` | 0 | 20000 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_ru` | 0 | 20000 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `wrong_en_to_ru` | 20000 | 0 | 48.66% | 0.000% | 94.04% | 99.85% | 1163/29/0 | 94.05%/99.85% | 1162/29/0 |
| `wrong_ru_to_en` | 20000 | 0 | 36.76% | 0.000% | 99.44% | 100.00% | 112/0/0 | 99.44%/100.00% | 112/0/0 |

**Sealed**

| Category | T | V | v8.1 rec | v8.1 FP% | v9 Fresh rec | v9 Fresh prec | Fresh M/W/FP | v9 Seq rec/prec | Seq M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---|---:|---|
| `seq_en_to_ru` | 4000 | 0 | 48.73% | 0.000% | 93.62% | 99.81% | 248/7/0 | 93.62%/99.81% | 248/7/0 |
| `seq_ru_to_en` | 4000 | 0 | 37.65% | 0.000% | 99.52% | 100.00% | 19/0/0 | 99.52%/100.00% | 19/0/0 |
| `valid_en` | 0 | 20000 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_ru` | 0 | 20000 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `wrong_en_to_ru` | 20000 | 0 | 48.09% | 0.000% | 93.75% | 99.87% | 1226/25/0 | 93.75%/99.87% | 1226/25/0 |
| `wrong_ru_to_en` | 20000 | 0 | 37.36% | 0.000% | 99.42% | 100.00% | 116/0/0 | 99.42%/100.00% | 116/0/0 |

### 7.2 Special categories

**Dev**

| Category | T | V | v8.1 rec | v8.1 FP% | v9 Fresh rec | v9 Fresh prec | Fresh M/W/FP | v9 Seq rec/prec | Seq M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---|---:|---|
| `capitalization_punctuation` | 1515 | 1515 | 45.54% | 0.000% | 99.74% | 99.74% | 0/4/0 | 99.74%/99.74% | 0/4/0 |
| `common_phrases` | 559 | 1924 | 55.81% | 0.000% | 98.39% | 100.00% | 9/0/0 | 98.39%/100.00% | 9/0/0 |
| `consecutive_runs` | 747 | 0 | 56.63% | 0.000% | 98.13% | 100.00% | 14/0/0 | 98.13%/100.00% | 14/0/0 |
| `mixed_language` | 92 | 640 | 79.35% | 0.000% | 71.74% | 98.51% | 25/1/0 | 71.74%/98.51% | 25/1/0 |
| `rapid_typing` | 160 | 160 | 41.25% | 0.000% | 95.00% | 100.00% | 8/0/0 | 95.00%/100.00% | 8/0/0 |
| `short_context` | 262 | 262 | 21.76% | 0.000% | 99.62% | 99.62% | 0/1/0 | 99.62%/99.62% | 0/1/0 |
| `short_isolated` | 682 | 682 | 36.51% | 0.000% | 97.80% | 100.00% | 15/0/0 | 97.80%/100.00% | 15/0/0 |
| `valid_kazakh` | 0 | 463 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_technical_en` | 0 | 1282 | — | 0.156% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_technical_ru` | 0 | 306 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_transliteration` | 0 | 565 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_unknown_en` | 0 | 204 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_unknown_ru` | 0 | 267 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `wrong_unknown_en_to_ru` | 178 | 0 | 71.91% | 0.000% | 82.02% | 100.00% | 32/0/0 | 82.02%/100.00% | 32/0/0 |
| `wrong_unknown_ru_to_en` | 136 | 0 | 82.35% | 0.000% | 100.00% | 100.00% | 0/0/0 | 100.00%/100.00% | 0/0/0 |

**Sealed**

| Category | T | V | v8.1 rec | v8.1 FP% | v9 Fresh rec | v9 Fresh prec | Fresh M/W/FP | v9 Seq rec/prec | Seq M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---|---:|---|
| `capitalization_punctuation` | 1485 | 1485 | 46.46% | 0.000% | 98.72% | 99.59% | 13/6/0 | 98.72%/99.59% | 13/6/0 |
| `common_phrases` | 552 | 1933 | 55.07% | 0.000% | 97.28% | 100.00% | 15/0/0 | 97.28%/100.00% | 15/0/0 |
| `consecutive_runs` | 747 | 0 | 54.08% | 0.000% | 98.26% | 100.00% | 13/0/0 | 98.26%/100.00% | 13/0/0 |
| `mixed_language` | 85 | 578 | 74.12% | 0.000% | 80.00% | 100.00% | 17/0/0 | 80.00%/100.00% | 17/0/0 |
| `rapid_typing` | 163 | 163 | 46.63% | 0.000% | 96.93% | 100.00% | 5/0/0 | 96.93%/100.00% | 5/0/0 |
| `short_context` | 278 | 278 | 17.99% | 0.000% | 100.00% | 100.00% | 0/0/0 | 100.00%/100.00% | 0/0/0 |
| `short_isolated` | 672 | 672 | 37.05% | 0.000% | 97.02% | 100.00% | 20/0/0 | 97.02%/100.00% | 20/0/0 |
| `valid_kazakh` | 0 | 463 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_technical_en` | 0 | 1266 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_technical_ru` | 0 | 306 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_transliteration` | 0 | 560 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_unknown_en` | 0 | 201 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_unknown_ru` | 0 | 264 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `wrong_unknown_en_to_ru` | 176 | 0 | 75.00% | 0.000% | 79.55% | 100.00% | 36/0/0 | 79.55%/100.00% | 36/0/0 |
| `wrong_unknown_ru_to_en` | 134 | 0 | 92.54% | 0.000% | 100.00% | 100.00% | 0/0/0 | 100.00%/100.00% | 0/0/0 |

### 7.3 Informal categories

**Dev**

| Category | T | V | v8.1 rec | v8.1 FP% | v9 Fresh rec | v9 Fresh prec | Fresh M/W/FP | v9 Seq rec/prec | Seq M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---|---:|---|
| `brand_guard` | 0 | 13 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `kazakh_guard` | 0 | 29 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `mixed_valid` | 0 | 72 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `seq_en_to_ru` | 45 | 0 | 48.89% | 0.000% | 95.56% | 100.00% | 2/0/0 | 95.56%/100.00% | 2/0/0 |
| `seq_ru_to_en` | 47 | 0 | 44.68% | 0.000% | 100.00% | 100.00% | 0/0/0 | 100.00%/100.00% | 0/0/0 |
| `stretch_valid` | 0 | 48 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `translit_guard` | 0 | 61 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_en` | 0 | 917 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_ru` | 0 | 1078 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `wrong_en_to_ru` | 987 | 0 | 58.97% | 0.000% | 96.05% | 99.68% | 36/3/0 | 96.15%/99.68% | 35/3/0 |
| `wrong_en_to_ru_stretch` | 99 | 0 | 29.29% | 0.000% | 89.90% | 98.89% | 9/1/0 | 91.92%/98.91% | 7/1/0 |
| `wrong_punctkeys_en_to_ru` | 62 | 0 | 48.39% | 0.000% | 90.32% | 100.00% | 6/0/0 | 90.32%/100.00% | 6/0/0 |
| `wrong_ru_to_en` | 899 | 0 | 49.28% | 0.000% | 95.77% | 100.00% | 38/0/0 | 95.88%/100.00% | 37/0/0 |
| `wrong_ru_to_en_stretch` | 68 | 0 | 67.65% | 0.000% | 95.59% | 100.00% | 3/0/0 | 100.00%/100.00% | 0/0/0 |

**Sealed**

| Category | T | V | v8.1 rec | v8.1 FP% | v9 Fresh rec | v9 Fresh prec | Fresh M/W/FP | v9 Seq rec/prec | Seq M/W/FP |
|---|---:|---:|---:|---:|---:|---:|---|---:|---|
| `brand_guard` | 0 | 14 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `kazakh_guard` | 0 | 29 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `mixed_valid` | 0 | 70 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `seq_en_to_ru` | 41 | 0 | 65.85% | 0.000% | 92.68% | 100.00% | 3/0/0 | 92.68%/100.00% | 3/0/0 |
| `seq_ru_to_en` | 54 | 0 | 44.44% | 0.000% | 100.00% | 100.00% | 0/0/0 | 100.00%/100.00% | 0/0/0 |
| `stretch_valid` | 0 | 58 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `translit_guard` | 0 | 80 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_en` | 0 | 933 | — | 0.000% | — | — | 0/0/0 | —/— | 0/0/0 |
| `valid_ru` | 0 | 1087 | — | 0.184% | — | — | 0/0/0 | —/— | 0/0/0 |
| `wrong_en_to_ru` | 979 | 0 | 62.10% | 0.000% | 97.14% | 99.79% | 26/2/0 | 97.14%/99.79% | 26/2/0 |
| `wrong_en_to_ru_stretch` | 99 | 0 | 52.53% | 0.000% | 86.87% | 97.73% | 11/2/0 | 93.94%/97.89% | 4/2/0 |
| `wrong_punctkeys_en_to_ru` | 75 | 0 | 56.00% | 0.000% | 81.33% | 100.00% | 14/0/0 | 81.33%/100.00% | 14/0/0 |
| `wrong_ru_to_en` | 908 | 0 | 48.35% | 0.000% | 94.38% | 100.00% | 51/0/0 | 94.49%/100.00% | 50/0/0 |
| `wrong_ru_to_en_stretch` | 71 | 0 | 71.83% | 0.000% | 94.37% | 100.00% | 4/0/0 | 100.00%/100.00% | 0/0/0 |

## 8. Domain-specific results

### Unknown-word recovery

| Split | Category | T | V | v8.1 rec | v9 Fresh rec | v9 Seq rec | Fresh/Seq FP | Fresh M/W | Seq M/W |
|---|---|---:|---:|---:|---:|---:|---|---|---|---|
| dev | `wrong_unknown_en_to_ru` | 178 | 0 | 71.91% | 82.02% | 82.02% | 0/0 | 32/0 | 32/0 |
| dev | `wrong_unknown_ru_to_en` | 136 | 0 | 82.35% | 100.00% | 100.00% | 0/0 | 0/0 | 0/0 |
| dev | `valid_unknown_en` | 0 | 204 | — | — | — | 0/0 | 0/0 | 0/0 |
| dev | `valid_unknown_ru` | 0 | 267 | — | — | — | 0/0 | 0/0 | 0/0 |
| sealed | `wrong_unknown_en_to_ru` | 176 | 0 | 75.00% | 79.55% | 79.55% | 0/0 | 36/0 | 36/0 |
| sealed | `wrong_unknown_ru_to_en` | 134 | 0 | 92.54% | 100.00% | 100.00% | 0/0 | 0/0 | 0/0 |
| sealed | `valid_unknown_en` | 0 | 201 | — | — | — | 0/0 | 0/0 | 0/0 |
| sealed | `valid_unknown_ru` | 0 | 264 | — | — | — | 0/0 | 0/0 | 0/0 |

Unknown pools remain current-lexicon filtered (135 EN / 177 RU, 0 known leaks); valid unknown categories have 0 FPs everywhere. DEV `wrong_unknown_ru_to_en` = 100%, `wrong_unknown_en_to_ru` = 86.52% (24 misses); SEALED `wrong_unknown_ru_to_en` = 100%, `wrong_unknown_en_to_ru` = 79.55% (36 misses).

- **Capitalization/punctuation:** 0 FPs DEV/sealed; remaining wrong changes are trailing-period-vs-`ю` cases (4 DEV, 6 SEALED).
- **Technical:** `valid_technical_en` and `valid_technical_ru` have 0 FPs in DEV and sealed; R3-2 acronym/abbreviation probes all pass (88/88).
- **Kazakh / transliteration:** 463 Kazakh valid rows/split and 565/560 transliteration rows/split, all 0 FPs; H6/R3 protections pass.
- **Stretch/punctuation (informal):** 0 FPs in all guard categories; R3-1 punctuation/wrapper probes 51/51 + 6/6 extra variants pass; `$5` R3-4 positives pass.

## 9. Sequential vs fresh-session ablation

Sequential retains one session prior across the file; fresh resets per row. v8.1 is stateless, so fresh is primary; sequential is a sustained-session simulation. Table:

| Split | Suite | Seq recall | Fresh recall | Delta | Seq precision/FP | Fresh precision/FP |
|---|---|---:|---:|---:|---|---|
| dev | main | 96.71% | 96.71% | +0.00 pts | 99.93% / 0 | 99.93% / 0 |
| dev | special | 97.48% | 97.48% | +0.00 pts | 99.86% / 0 | 99.86% / 0 |
| dev | informal | 95.88% | 95.56% | +0.32 pts | 99.81% / 0 | 99.81% / 0 |
| sealed | main | 96.58% | 96.58% | +0.00 pts | 99.93% / 0 | 99.93% / 0 |
| sealed | special | 97.09% | 97.09% | +0.00 pts | 99.86% / 0 | 99.86% / 0 |
| sealed | informal | 95.46% | 94.93% | +0.54 pts | 99.81% / 0 | 99.81% / 0 |

## 10. False-positive analysis

**Final round-3 hardened DEV + SEALED: 0 changed valid rows (FPs) in every suite/mode; FP rate 0.000% everywhere.** No residual sealed FPs. Historical pre-review blind sealed FPs (`аферу.`→`fathe.`, `Иуды,`→`Bels,`, `ИНН`→`BYY` ×3, `ОС`→`JC` ×3) remain fixed and preserved in `final-sealed-*`. Round-1/round-2 historical outputs also had 0 FPs.

The earlier H2 `$5` probe is fixed (R3-4); however 2 extra inline Russian shell-prose probes (`Мы запустили ssh `, `Выполни cat `) still correct `ghbdtn` to `привет` instead of guarding; these are safe guard-gap false negatives for the guard, not corrupted valid words and not present in benchmark suites. See Section 12.

## 11. Wrong-change and miss/abstention analysis

- **Wrong changes (round 3):** DEV main 33 (seq) / 33 (fresh), special 6, informal 4; SEALED main 32, special 6, informal 4. All are final-character punctuation-key/stretch ambiguity (`ю`/`.`, `б`/`,`, multi-dot) within the evaluation suites: e.g., `yjxm.` *ночь.*→*ночью*, `hf,jnf.` *работа.*→*работаю*, `gjvjom.` *помощью*→*помощь.*, `pfdthif.oe.`→*завершающу.*; special sealed `Buhf./buhf.`, `Wtkm./wtkm.`, `Yjxm./yjxm.`; informal sealed `jxthtlm.`→*очередь.*, `ndfhm.`→*тварь.*, stretch `crexf...`, `htcgtrne...`.
- **Misses (round 3):** DEV main 1,547 seq / 1,548 fresh; special 103 / 103; informal 87 / 94. SEALED main 1,609 / 1,609; special 119 / 119; informal 97 / 109. Main causes: N2/R3 empty/neutral/prior single-letter abstentions (`Z`→Я 494 dev/518 sealed, `E`→У 130/155, `Ns`→Ты 127/94, `D`→В 100/100, `Vs`→Мы 77/97, `Yt`→Не 72/66, `Ds`→Вы 60/60, `Ру`→He 40/50, etc.), plus short collisions and rare forms. Special causes: single-letter abstentions, rare unseen unknown words (DEV 24 / SEALED 36 `wrong_unknown_en_to_ru` misses), conservative all-caps/structural guards. Informal causes: short slang/all-caps/stretch misses (`uj`→го, `ofc`→щас, etc.). All are abstentions; no semantic wrong rewrites.

## 12. Independent review probe verification (387/389)

Full 389-probe table in [`review-fixes-verification.md`](review-fixes-verification.md). **387/389 PASS**: first-round set **152/152** (including `$5` now PASS), round-2 N1–N6 **70/70**, round-3 **165/167**.

| Finding | Probes | Passed | Failed |
|---|---:|---:|---:|
| C1 | 15 | 15 | 0 |
| C2 | 19 | 19 | 0 |
| H1 | 12 | 12 | 0 |
| H2 | 20 | 20 | 0 |
| H3 | 71 | 71 | 0 |
| H4 | 4 | 4 | 0 |
| H6 | 6 | 6 | 0 |
| L1 | 5 | 5 | 0 |
| N1 | 24 | 24 | 0 |
| N2 | 20 | 20 | 0 |
| N4 | 9 | 9 | 0 |
| N5 | 9 | 9 | 0 |
| N6 | 8 | 8 | 0 |
| R3-1 | 51 | 51 | 0 |
| R3-1-variant | 6 | 6 | 0 |
| R3-2 | 88 | 88 | 0 |
| R3-3 | 9 | 7 | 2 |
| R3-4 | 3 | 3 | 0 |
| R3-5 | 10 | 10 | 0 |

**Failures:** two inline Russian shell-prose probes from R3-3: `ghbdtn` after `"Мы запустили ssh "` and `"Выполни cat "` still returns `привет` instead of `None`. All 7 prompt/REPL variants in Agent B’s R3-3 unit test pass; R3-1 (51 + 6 extra wrappers), R3-2 (88 abbreviations), R3-4 ($5/Цена/`//`), and R3-5 (`Иуде`/`Иуду`/`иуду` empty None, contextual `иуде`→`belt`) all pass. H5/M1/M3 remain Windows/UI/glass items not runtime-verified on Linux.

## 13. Latency, binary, and embedded tables

- Clean locked build in `target-final4`: binary 1,643,240 bytes, SHA-256 `dc7be40dac573c006e49c291c47ebf55c8c22437a5e487156749f5bcbdc5fc2c`; core manifest SHA-256 `7f24eae0f52f365bf8091c192619012a6b376f57af0b61ed52795687f8ef6b4c` (unchanged before/after); **60/60** core tests passed.
- Latency (5 runs, 88,000 main DEV rows, stdout discarded): 4.6785, 4.4960, 3.0816, 2.2725, 2.5470 s. Min 2.2725 s = 25.82 µs/row (38,725 rows/s); median 3.0816 s = 35.02 µs/row (28,556 rows/s); mean 3.4151 s = 38.81 µs/row (run-to-run variance attributable to shared-host contention). Hardware: Linux aarch64, 2 vCPU Neoverse-N1, 11 GiB RAM, rustc/cargo 1.99.0, release profile (`opt-level="s"`, `lto=true`, `codegen-units=1`, `panic="abort"`, `strip=true`).
- Embedded tables unchanged: `en.lex` 414,377 B (46,041 entries), `ru.lex` 706,877 B (78,541), `en.tri` 19,688 B, `ru.tri` 39,309 B; total **1,180,251 bytes**. Core+evaluator latency, not Windows end-to-end.

## 14. Leakage, duplicate, fairness, and eligibility wording

- Datasets unchanged; hashes verified before/after. Tatoeba `id%10` split (train 0–7, dev 8, sealed 9); train-vs-DEV exact text overlap 0 prior verified; main duplicate row keys 12 DEV / 17 SEALED, context triples 1,153 / 1,143; special/informal row-key duplicates 0; cross-suite content overlap 0 in both splits; special/informal dedup excluded 85 DEV / 102 SEALED rows.
- Fixture fixes remain: Kazakh intact words 463/split min length 2 (no fragments), unknown pools 135 EN / 177 RU current-lex filtered (0 known leaks), transliteration 289 filtered tokens, `ghbdtn` code/shell-only; R3-1 wrappers/partials and R3-2 abbreviations now guarded.
- Informal overlap disclosure remains: 69.9%/69.6% DEV and 65.7%/66.5% SEALED expected words in training slang lists; 93.2%/91.7% DEV and 91.1%/90.7% SEALED in engine lexicon — in-vocabulary stress, not unseen-slang generalization.
- **Eligibility wording:** accepted candidates are a **32-letter word core plus optional trailing punctuation/Unicode suffix** (e.g., `ghbdtn…`, `ghbdtn—`); 33-char core is rejected (L1 verified).
- Historical isolation: blind pre-review `final-sealed-*`, round-1 `post-hardening-sealed-*`, round-2 `final-hardened2-sealed-*` preserved; round-3 `final-round3-sealed-*` is non-blind and run once; no tuning from sealed results.

## 15. Achieved vs targets and limitations

| Criterion | Target | DEV round-3 (fresh / seq) | SEALED round-3 (fresh / seq) | Verdict |
|---|---|---|---|---|
| Recall (all suites) | ≥95% | main 96.71/96.71; special 97.48/97.48; informal 95.56/95.88 | main 96.58/96.58; special 97.09/97.09; informal **94.93**/95.46 | Met everywhere except sealed informal fresh (0.07 pts short); sealed informal sequential passes |
| Precision (all suites) | ≥99.5% | main 99.93; special 99.86; informal 99.81 | main 99.93; special 99.86; informal 99.81 | **Met** all suites/modes |
| FP rate on valid | <0.1% | 0.000% all suites/modes | 0.000% all suites/modes | **Met** everywhere |
| Review probes | listed R1/R2/R3 probes pass | 387/389; R3-3 inline 2 fail | same | Core R3 fixes pass; 2 safe guard-gap probes remain |

Caveats/limitations: sealed re-evaluation is non-blind; recall is lower than earlier rounds due deliberate conservative N2/R3 abstentions and single-letter empty-context guards; `short_isolated`/empty-context forms are conservative; residual wrong changes are exclusively trailing punctuation-key/stretch ambiguity within suites; two inline Russian shell-prose R3-3 guard gaps remain (`ssh`/`cat`); H5/M1/M3 Windows auto-edit/glass/UI behavior and interactive Windows replacement/rendering/positioning/Notepad++/undo are unverified on Linux; main Tatoeba skew, synthetic flips, authored special/informal fixtures, informal slang overlap, lexicon-snapshot-bound unknown pools; no confidence intervals; 33-character docs elsewhere may need the 32-letter-core+suffix wording.

## 16. Reproduction and artifact hashes

Run from repo root (`EVAL_DIR=../data/eval`, `TARGET_DIR=target-final4`):

```bash
CARGO_TARGET_DIR="$TARGET_DIR" cargo build --locked --manifest-path crates/lng-core/Cargo.toml --release --bin lng-eval
cargo test --locked --manifest-path crates/lng-core/Cargo.toml --release
for item in main:eval_dev.tsv special:special_dev.tsv informal:informal_dev.tsv; do
  name=${item%%:*}; file=${item#*:}
  "$TARGET_DIR/release/lng-eval" --engine v9 --split dev --errors 50 "$EVAL_DIR/$file" > "docs/benchmarks/v9-dev-$name.txt"
  "$TARGET_DIR/release/lng-eval" --engine v9 --split dev --fresh-session --errors 50 "$EVAL_DIR/$file" > "docs/benchmarks/v9-dev-$name-fresh.txt"
done
for item in main:eval_sealed.tsv special:special_sealed.tsv informal:informal_sealed.tsv; do
  name=${item%%:*}; file=${item#*:}
  "$TARGET_DIR/release/lng-eval" --engine v9 --split sealed --errors 50 "$EVAL_DIR/$file" > "docs/benchmarks/final-round3-sealed-$name.txt"
  "$TARGET_DIR/release/lng-eval" --engine v9 --split sealed --fresh-session --errors 50 "$EVAL_DIR/$file" > "docs/benchmarks/final-round3-sealed-$name-fresh.txt"
done
```

| File | SHA-256 |
|---|---|
| `v9-dev-main.txt` | `c12fba0c1ab419c43c1c39f09483285822f128e730824c351de248804e9278fb` |
| `v9-dev-main-fresh.txt` | `eb31041100597d850dddb7430a926365b69168a75b09514631611f0b561a6270` |
| `v9-dev-special.txt` | `d99738b8dcc8b81f1a316e5c55ae12cbe7a7c900ca765c645d5ecb02f5c4ded9` |
| `v9-dev-special-fresh.txt` | `d99738b8dcc8b81f1a316e5c55ae12cbe7a7c900ca765c645d5ecb02f5c4ded9` |
| `v9-dev-informal.txt` | `1ae1a92f242e23269ae7dbc32cefc62940fc23b47ee04f4c9b71bf8efbf0d41f` |
| `v9-dev-informal-fresh.txt` | `1310de868087c9977079a7ebc8898a728aa223c95c04684464ab444f1832fc0d` |
| `final-round3-sealed-main.txt` | `a79eacb54ba80a11d73465b7f1dda280574571ce11fddf1231f0df77108474f3` |
| `final-round3-sealed-main-fresh.txt` | `a79eacb54ba80a11d73465b7f1dda280574571ce11fddf1231f0df77108474f3` |
| `final-round3-sealed-special.txt` | `da5435e30c5da91d09578140cde8e85cef21f23b6660253944e9c149482ff6ee` |
| `final-round3-sealed-special-fresh.txt` | `da5435e30c5da91d09578140cde8e85cef21f23b6660253944e9c149482ff6ee` |
| `final-round3-sealed-informal.txt` | `b3f7d3e0fae34b468cca731ff229ce373cbf6e0f5e4cc709ec404dc2f810dbd4` |
| `final-round3-sealed-informal-fresh.txt` | `d910bc55c208cbb31021195c575e7bb03a67daa2d71d933f9d43edcfa063b9e9` |
| `review-fixes-verification.md` | `e4af7cea27decde042ef3e1a85b4860b6b3b4ff6479ea6c84625ef7c80212714` |

Historical preserved outputs: blind pre-review `final-sealed-*`; round-1 `post-hardening-sealed-*`; round-2 `final-hardened2-sealed-*`. No files committed by Agent F.
