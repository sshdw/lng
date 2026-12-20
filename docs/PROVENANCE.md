# LNG Data and Artifact Provenance

Snapshot date: 2026-12-19. Applies to LNG `10.0.0-rc.1` (workspace crates
`lng` and `lng-core`). This document is a factual provenance and change record,
not legal advice. LNG has no top-level `LICENSE` and no outbound license has
been chosen; project-wide outbound licensing remains an owner decision before
stable distribution (D5). Third-party notices in `THIRD-PARTY-NOTICES.txt` are
attribution records, not an outbound license. Related documents:
`docs/benchmarks/NOTICE.md`, `docs/benchmarks/v10-evaluation.md`,
`docs/research/REFERENCES.md`, `docs/research/CLEAN_ROOM.md`,
`docs/benchmarks/evaluation.md` (historical v9), `docs/benchmarks/methodology.md`.

## 1. Embedded language tables (v9/v10 engine)

Committed artifacts in `crates/lng-core/src/data/` (rebuilt for v10 on
2026-12-19 by adding original curated v10 slang entries to the lexicons; raw
Tatoeba source exports and trigram tables are unchanged from v9):

| File | Bytes | SHA-256 |
|---|---:|---|
| `en.lex` | 414,692 | `891cbb81378652338a41b01e6d174467828f94328e31adabb19eea93728b7a96` |
| `ru.lex` | 707,930 | `985658a18df8d0b6537f6702e92632b5fb3c95b291a48df97f1b07b7444ac3c2` |
| `en.tri` | 19,688 | `96d94632105d2cdc5f8e0c2aeb72fbc695c416a8dad2d4fe42d4c722468d7343` (unchanged) |
| `ru.tri` | 39,309 | `0784a921de2fff172e03ccca99016d2c642322d233855df2b7a3813245218824` (unchanged) |
| `build_stats.txt` | 427 | `28899515dd4d2f38b847e2621b85fa6d80eee75b25102dab09dc76207016c6d0` |

The four embedded table files total 1,181,619 bytes (v9: 1,180,251 bytes; the
increase is solely from the lexicon hash additions). `build_stats.txt` records
the unchanged raw source TSV hashes and the new lexicon counts below.

(Identical legacy copies of the v8.1 `eng.bin`/`rus.bin` remain in
`src/correction/`; see Section 2.)

### Source and license

- Generator: `tools/build_language_tables.py` (Python 3 standard library only;
  SHA-256 `2b9359a3ce995628f2bc8a4df55595692678262d025f3810d8ff5e3278d702be`).
- Source: Tatoeba per-language sentence exports downloaded 2026-12-18 (weekly
  exports last modified 2026-12-12 06:39 UTC):
  - `https://downloads.tatoeba.org/exports/per_language/eng/eng_sentences.tsv.bz2`
  - `https://downloads.tatoeba.org/exports/per_language/rus/rus_sentences.tsv.bz2`
  - via `https://tatoeba.org/en/downloads`.
- License: **Creative Commons Attribution 2.0 France (CC BY 2.0 FR)**,
  `https://creativecommons.org/licenses/by/2.0/fr/`. Attribution: **Tatoeba
  Association and Tatoeba contributors**, `https://tatoeba.org`. Per-language
  exports contain sentence IDs, language codes and sentence text, without
  contributor names.
- Pinned source hashes (decompressed TSV; recorded by the builder in
  `build_stats.txt` and matching `THIRD-PARTY-NOTICES.txt` and
  `docs/benchmarks/evaluation.md`):
  - English `39080818f25ad6d79294348dc7e62ab37d385daab3d953579d7fd417f3dad7a9`
  - Russian `5a6412f0993c005b97022012a58f2bd5a9f70799c992c31f578630e5642af1cd`
  - Archive hashes (`.tsv.bz2` as downloaded) are recorded in
    `THIRD-PARTY-NOTICES.txt` (English
    `95f3a21d112ecd4a90f5169120054607165fc3c8444f3247a92e6e4a3eb67272`,
    Russian
    `a800dab81765a6f7ce74331daa1dddfc22003830e0f2dfdc92890709bd9f2c7d`).

### Split rule and build pipeline (verified in script)

1. Only training sentences with `sentence_id % 10 < 8` (i.e. 0..7) are read.
   Development (`id % 10 == 8`) and sealed (`id % 10 == 9`) sentences never enter
   the embedded tables (`build_language()` skips `sid % 10 >= 8`).
2. Text is lowercased and tokenized into English (`[A-Za-z]+` with internal
   apostrophe; contractions kept in lexicon only) and Russian
   (`[А-Яа-яЁё]+`) words of length at most 32.
3. Lexicon: top 45,000 English / 75,000 Russian train words plus LNG's original
   curated slang lists (Section 3), stored as sorted 64-bit FNV-1a hashes with
   quantized `log10` word probabilities (`LXL1`). Final embedded lexicon totals
   include slang: 46,076 English entries (45,000 corpus + 1,076 slang
   additions) and 78,658 Russian entries (75,000 corpus + 3,658 slang
   additions). The v10 rebuild added 35 English / 117 Russian slang entries
   absent from the corpus top lists; raw source exports and trigram tables did
   not change.
4. Trigram model: quantized smoothed character-trigram conditional `log10`
   probabilities with shared start/end sentinels (`TRI1`); `en.tri` and
   `ru.tri` are byte-identical to v9.
5. Build statistics from `build_stats.txt`:
   - English: 1,634,714 train sentences, 12,624,344 tokens, 74,890 types,
     46,076 total lexicon entries including slang (45,000 corpus + 1,076 slang
     additions), 19,683 trigram bytes.
   - Russian: 996,485 train sentences, 5,697,190 tokens, 147,505 types,
     78,658 total lexicon entries including slang (75,000 corpus + 3,658 slang
     additions), 39,304 trigram bytes.
   - Raw source TSV SHA-256 values recorded by the builder are unchanged from
     v9 (`39080818…` English, `5a6412f0…` Russian).
6. No sentence text is stored in the embedded tables; they contain only hashes
   and quantized statistics. Attribution/change notice for the derived tables
   is in `THIRD-PARTY-NOTICES.txt`.

## 2. v8.1 baseline tables and profiles (CC0)

- Committed artifacts: `crates/lng-core/src/eng.bin` (2,461 bytes, SHA-256
  `a9f078d770f9fd6c7ce3dbb24a1eeed6e1df60499d8fcab9a9ed7651257f760c`) and
  `crates/lng-core/src/rus.bin` (4,913 bytes, SHA-256
  `59499d9f4f9ff0db7b7787a3eda40eca08c97ebbac3777c13cc22ba96fed2c85`).
  Identical legacy copies exist at `src/correction/eng.bin` and
  `src/correction/rus.bin` (verified identical SHA-256 on 2026-12-19).
- Source: Tatoeba CC0 per-language exports
  `https://downloads.tatoeba.org/exports/per_language/eng/eng_sentences_CC0.tsv.bz2`
  and
  `https://downloads.tatoeba.org/exports/per_language/rus/rus_sentences_CC0.tsv.bz2`,
  made available under **CC0 1.0 Universal**,
  `https://creativecommons.org/publicdomain/zero/1.0/`.
- Generator: `tests/make-trigrams.mjs` (legacy build-time research script only;
  not called from Cargo or the application; SHA-256
  `c51552ab8734e7bb1f01985eb523016898751ecc9599ad6dd36beedf51c81bcc`). It
  verifies pinned decompressed-TSV SHA-256 values and skips sentence IDs with
  `id % 5 === 0`; it emits character-triplet presence bitsets over lowercase
  words of length 4–32 with shared sentinel 0.
  - Pinned decompressed TSV hashes: English
    `da8dfb7921eb811424bbc4d28d2caf91d1a3858d7a80ee19522f36e90ccb0134`,
    Russian
    `c6dd1bd81d48d56e1a832e5d435273e1f9246289f9ced0d4196fa866dcae3b9c`.
- The v8.1 detector profiles, bigram/vowel/suffix scoring and development corpus
  (`tests/corpus.txt`) were adapted from Switch Please under the MIT License
  (Copyright (c) 2026 Oleksii Ozerov); full notice is in
  `THIRD-PARTY-NOTICES.txt`. The 8.1 baseline implementation is preserved in
  `crates/lng-core/src/v81.rs` + `profiles_v81.rs` for baseline evaluation and
  rollback reference only; it is not used to build the v9/v10 embedded tables.
  Legacy copies remain under `src/correction/`. The v9/v10 engine is an
  independent implementation.

## 3. Original curated slang lists

- `tools/slang_en.txt` (15,750 bytes, 2,218 lines including comments and blank
  lines; SHA-256
  `b86b3c1a80e983a8b5668b8a5eac7cb855ba59c30e6e16c4086ff507952b575a`) and
  `tools/slang_ru.txt` (74,241 bytes, 4,969 lines including comments and blank
  lines; SHA-256
  `b0c1c116fff4b52da48956867c37e577f7c54a34f9a7486e6269877ddf8e53b5`).
- Both files state in their headers that they are original LNG work curated for
  v9, created for LNG and not copied from third-party slang dictionaries; v10
  appends new sections marked as original v10 curated additions. A trailing `*`
  marks a common form with a higher prior (builder uses `-4.7` for starred and
  `-5.6` for unstarred entries).
- **v10 additions (176 original curated entries):** +55 English and +121
  Russian token lines (plus 2 comment lines plus a blank separator per file). Of these, 35 English and
  117 Russian entries were absent from the corpus top lists and were added to
  the embedded lexicons (`build_stats.txt`: 1,076 EN / 3,658 RU total slang
  additions, up from 1,041 / 3,541 in v9); the remainder already appeared in
  the corpus lexicons. Entries include the short forms `чд*`, `бл*`, `эт*` and
  contemporary slang, internet, gaming and developer loanword forms (for
  example `вайбкодинг`, `кринжа`, `тильт`, `клатчу`, `ростер`, `ишью`,
  `мердж`, `фичефлаг`, `чекать`, `орнуть`; `vibecode`, `slop`, `frag`,
  `smurfs`, `tilts`, `pwned`, `glitch`, `laggy`, `pinged` inflections).
- **Clean-room basis:** the v10 additions are original LNG authorship derived
  only from behavioral public usage observations recorded in R1 research
  (`docs/research/REFERENCES.md`, accessed 2026-12-19). No definitions or
  example text were copied from Wiktionary/Kaikki, Wikipedia, GitHub Docs,
  CLDR, Gramota, ADS, Urban Dictionary or any other third-party dictionary or
  word list; no CC BY-SA data was ingested. No sealed, evaluation or holdout
  rows (`sealed_v10`, `final_v10` or legacy v9 suites) were used to choose or
  add entries.
- `tools/build_language_tables.py` (SHA-256
  `2b9359a3ce995628f2bc8a4df55595692678262d025f3810d8ff5e3278d702be`,
  unchanged from v9) lowercases entries, skips comments/blank lines, filters
  tokens outside the EN/RU alphabet or longer than 32 characters, and appends
  entries absent from the corpus top lists. Entries are compiled into
  `en.lex`/`ru.lex` as hashes; the plaintext lists are committed only in
  `tools/`. `tools/build_informal_benchmark.py` samples isolated-word
  benchmark rows from these lists with a fixed seed (dev/sealed disjoint).
- **v10 vocabulary rule:** fresh v10 vocabulary must remain original LNG
  authorship or be derived from behaviorally observed usage only, unless a
  specific data-compatible license is recorded and its attribution/change
  notice and any share-alike terms are satisfied (see
  `docs/research/CLEAN_ROOM.md` and `docs/research/REFERENCES.md`). Usage
  observations in R1 (Wiktionary/Kaikki CC BY-SA 4.0, Wikipedia CC BY-SA 4.0,
  GitHub Docs CC BY 4.0, CLDR Unicode License v3, Gramota/ADS all rights
  reserved) are not a source of copied lists; CC BY-SA material must not be
  ingested without attribution/share-alike/change notice, isolation and owner
  legal review. All-rights-reserved vocabulary sources are behavioral only.

## 4. Benchmark datasets and committed output excerpts

Datasets are external inputs built from raw downloads; they are not committed.
Builders are Python 3 standard-library only. Frozen hashes below match
`docs/benchmarks/evaluation.md` and `docs/benchmarks/methodology.md`.

| Suite | Split | Rows | Targets | Valid | SHA-256 | Source / authorship |
|---|---|---:|---:|---:|---|---|
| `main` | dev | 88,000 | 48,000 | 40,000 | `456d85c16ed18c0c62a1b5ec19b224388319445f28c6945d8fa68d430dc34214` | Tatoeba full exports, `tools/build_eval_datasets.py` |
| `main` | sealed | 88,000 | 48,000 | 40,000 | `f0e6a38fbbeb380505ba6a4f7b6f2e5e20867d7f8cc0343fd86c5368ba3d9995` | Tatoeba full exports, `tools/build_eval_datasets.py` |
| `special` | dev | 12,601 | 4,331 | 8,270 | `c9a264901e6a9d173e4d96a3676160eb9d02e668b15a224f17f263a7f45001c1` | Original authored, `tools/build_special_datasets.py` |
| `special` | sealed | 12,461 | 4,292 | 8,169 | `42bee8a0c93a6ae3da442de1b2a5fc3f84452df8681b2fb1683e2b138fe7112f` | Original authored, `tools/build_special_datasets.py` |
| `informal` | dev | 4,425 | 2,207 | 2,218 | `f0f7070f3a3190ead52c47f6b12360a84ab291fcc8c5b48119b7ced6e53e82a9` | Original authored, `tools/build_informal_benchmark.py` |
| `informal` | sealed | 4,498 | 2,227 | 2,271 | `6f3b8b3142d2453c736232390627f0825f53d54bb8804677c300a247414fa1d3` | Original authored, `tools/build_informal_benchmark.py` |

- **Main:** built from the Tatoeba full per-language exports above; rows use
  `id % 10` (0..7 train, 8 dev, 9 sealed), are token-level with optional
  trailing punctuation, deterministic physical EN/RU layout flips, contexts
  truncated to last 200 characters before / 30 after. License: CC BY 2.0 FR
  (attribution Tatoeba Association and Tatoeba contributors).
- **Special:** original authored work generated by
  `tools/build_special_datasets.py`; no Tatoeba sentences are copied.
  Deterministic dev/sealed partition (seed 20261218), uniqueness/dedup
  assertions, unknown/transliteration pools filtered against the current
  embedded lexicon hashes, and cross-suite exclusion against informal rows.
- **Informal:** original authored conversational examples generated by
  `tools/build_informal_benchmark.py` (not taken from Tatoeba); isolated word
  cases are sampled with a fixed seed from `tools/slang_en.txt` and
  `tools/slang_ru.txt` with disjoint dev/sealed pools; guard suites cover
  stretch, punctuation keys, transliteration, Kazakh, mixed language, brand
  and sequence cases.
- **Evaluator output excerpts committed under `docs/benchmarks/`:** the
  `*.txt` output files contain aggregate tables plus a "sample errors" section
  (up to 50 failing rows per run) with `token`, `expected`, `got` and
  `before=` context. Main-suite output files (`*-main*.txt` and `v9-dev-main*`)
  therefore contain truncated Tatoeba sentence fragments, which remain under
  CC BY 2.0 FR with attribution to Tatoeba Association and Tatoeba
  contributors; the attribution and change notice is in
  `docs/benchmarks/NOTICE.md`. Special/informal outputs contain authored
  fixture text (original LNG work). `v81-special-dev.txt` is summary-only.
- **Sealed v9 caveats:** committed sealed outputs expose up to 50 sample
  errors per run, and historical files preserve the pre-review sealed FPs
  (`final-sealed-*`). The final round-3 sealed evaluation is **non-blind**
  (the reviewer had seen earlier sealed aggregates/FPs; fixes were
  review-informed). Sealed files are frozen and must not be used for tuning or
  table construction; the sealed split is no longer a blind holdout for future
  work. No engine, threshold or dataset changes were made after the final
  sealed run per `docs/benchmarks/evaluation.md`.

### v10 evaluation data (external; aggregate reporting only)

- **Public acceptance suite (committed):** `tests/v10_acceptance.tsv` (293
  original authored rows: 102 targets, 188 negatives, 3 ambiguity guards; 40
  `required` rows) and `crates/lng-core/tests/v10_acceptance.rs`, authored
  under independent EVAL-OWNER from the public `lng_core` API with no
  allowlist. Documentation: `docs/benchmarks/v10-acceptance.md`.
- **Validation `sealed_v10` (external, not committed):** 37,829 rows (10,346
  targets / 27,483 valid), SHA-256
  `c94fe19fc8b30a93c0708d9d65c1aa154745198dcff19b8030e25f40a18db1fc`,
  manifest SHA-256
  `710b514f50d5e91bd47a730d0c3461fe5b7f6557cd8c6dfc66962fffbc2f8e72`, seed
  `20261219`. Built 2026-12-19 from fresh Tatoeba CC BY 2.0 FR exports
  (downloaded 2026-12-19; only 507 unseen English / 1,370 unseen Russian
  sentence IDs beyond the v9 exports, insufficient for 10,000 negatives per
  direction), Project Gutenberg public-domain English texts (Project Gutenberg
  headers stripped), 600 Russian Wikipedia articles (CC BY-SA 4.0; used only
  for internal evaluation and not redistributed), held-out public slang
  research terms absent from the v9 `tools/slang_*.txt` hashes, and authored
  mixed-language/typo/high-risk fixtures. All v9 raw sentence IDs were
  excluded; dedup and split transforms are recorded in its external manifest.
  Because category/taxonomy aggregates were shared across multiple candidate
  iterations, `sealed_v10` is now **non-blind development/validation**, not a
  blind holdout. Final validation numbers are from code commit `42aed76`.
  `docs/benchmarks/v10-evaluation.md` reports aggregates only and reproduces
  no sealed rows.
- **Final holdout `final_v10` (external, not committed):** 31,410 rows
  (6,075 targets / 25,335 valid), seed `20261220`, SHA-256
  `16a748c7d0e35632f914c58b9c4a95f0a18612ba24373a50998f0c13face8af1`,
  manifest SHA-256
  `f73ccafeaf36f6c25e56fc22baab147a31253654a17acd3cab597d7c0860f640`. Built
  from strict-disjoint novel/rare/archaic sources (a novelty holdout dominated
  by out-of-lexicon rare/archaic words). Frozen outside the repository and
  untouched until its **first and only evaluation after code freeze** on final
  code commit `42aed76`; no tuning or row inspection was performed. Aggregate
  results (fresh recall 59.39%, precision 76.81%, FP 2/25,335 = 0.0079%) and
  the failed recall/precision targets are reported in
  `docs/benchmarks/v10-evaluation.md`; no rows are reproduced or redistributed.

## 5. Exclusions (not used)

- **No third-party frequency/word lists in final tables or evaluation data:**
  hermitdave/FrequencyWords (CC BY-SA 4.0), rspeer/wordfreq (CC BY-SA 4.0),
  SCOWL/Hunspell/LibreOffice dictionaries, dwyl/english-words,
  Wiktionary/Kaikki extracts, Urban Dictionary scrapes, or any other external
  word-frequency list. These were only considered in research notes
  (`docs/research/external-solutions.md`, `docs/research/REFERENCES.md`) and
  are not inputs to `tools/build_language_tables.py`,
  `tools/build_eval_datasets.py`, `tools/build_special_datasets.py` or
  `tools/build_informal_benchmark.py` (which read only Tatoeba exports and/or
  LNG's own slang lists/lexicon hashes). The external `sealed_v10` validation
  split used fresh Tatoeba exports, Gutenberg and Russian Wikipedia text as
  described in Section 4 for internal evaluation only; none of it entered the
  embedded language tables or slang lists.
- **No competitor code, assets, tables, models or tests:** none from KeySwitch,
  Mahou, Switcher, Ghbdtn, Yandex Punto, AML Maple, XNeur, FluentSwitcher,
  Caramba or other layout switchers is copied, translated or ported into LNG.
  The only competitor-derived code/data is the attributed Switch Please (MIT)
  v8.1 adaptation described in Section 2 and `THIRD-PARTY-NOTICES.txt`; the
  v9/v10 engine and tables are independent.
- **No private chat scraping or user data:** no private chat logs, user
  messages, telemetry or scraped social-media text were used for tables,
  slang lists or benchmarks. R1 vocabulary research used public dictionary,
  documentation and glossary pages only and is behavioral only. The
  application keeps no typing history, writes no logs, uses no clipboard,
  makes no network requests, and analyzes context transiently (see README /
  `V9.md` privacy notes); practice window contents are discarded on close.
- **No third-party runtimes/packages shipped:** Python tools and
  `tests/make-trigrams.mjs` are build/research-only; `tools/render_preview/**`
  compiles repository code against a minimal stub with Python stdlib only and
  produces synthetic offline PNGs, not desktop captures. CI workflow actions
  are build-time only and not part of the distributed binary.

## 6. Rules for v10+ releases, data changes and future personalization

1. **Versioned releases only; no background fetching.** Data and models ship
   embedded in versioned releases built from pinned sources/hashes. LNG makes
   no network requests, has no auto-updater and must not fetch vocabulary,
   tables, models or updates in the background at runtime. Any table change
   requires a new versioned release with updated hashes, notices and
   provenance.
2. **Local personalization (v10).** Learning/personalization remains local
   and user-controlled, with no raw logs and no telemetry/network upload by
   default. Do not persist raw typed text, preceding context or chat content;
   v10 persists only keyed identifiers, coarse context buckets, counters,
   stamps and integrity data under `%LOCALAPPDATA%\LNG` with a DPAPI-protected
   key, plus in-memory bounded feedback snapshots, and provides tray
   enable/disable and reset. v10's bounded engine wiring is active and
   reviewed: real active store bias applies only after hard guards, only to
   marginal known-target/typo thresholds, with no-bias legacy parity,
   canonical injective keys, Keep+Prefer evidence, unknown targets immune and
   high-margin conversions unchanged; Windows DPAPI/UIA runtime remains
   compile-only, typo Prefer is skipped for the typed typo, and pre-canonical-key
   entries were never shipped and have no migration (reset). Any further
   extension or new persisted fields requires privacy review, tests and
   documentation before shipping.
3. **Contribution firewall.** Every new data source, list, table, fixture or
   benchmark row requires the provenance manifest and review in
   `docs/research/CLEAN_ROOM.md`: source URL, access date, snapshot/version,
   license and attribution, source and derived SHA-256, modifications/split,
   allowed-use class, and clean-room attestation. Original or
   license-compatible data only; CC BY-SA/AGPL/GPL/MPL/proprietary data is not
   admitted without explicit owner/legal review.
4. **Existing attribution must be preserved** in `THIRD-PARTY-NOTICES.txt` and
   `docs/benchmarks/NOTICE.md` when files are regenerated.
5. **Outbound license unresolved (D5).** Do not add a project `LICENSE`, choose
   an outbound license, or describe these notices as an outbound license;
   project-wide outbound licensing remains an owner decision before stable
   distribution.

## 7. Verification log (2026-12-19)

- **Script/pipeline checks (read-only):** `tools/build_language_tables.py`
  filters `sid % 10 >= 8`, uses only Tatoeba train sentences plus
  `tools/slang_*.txt`, writes hashed `LXL1` / `TRI1` tables and `build_stats.txt`;
  `tools/build_eval_datasets.py` uses `id % 10` split 0..7/8/9;
  `tools/build_special_datasets.py` and `tools/build_informal_benchmark.py`
  declare original authored data; `tests/make-trigrams.mjs` pins the CC0 TSV
  hashes.
- **Hash checks (2026-12-19):** embedded v10 tables match Section 1
  (`en.lex` `891cbb81…`, `ru.lex` `985658a1…`, unchanged `en.tri`
  `96d94632…` and `ru.tri` `0784a921…`, `build_stats.txt` `28899515…`);
  `tools/slang_en.txt` (`b86b3c1a…`, 2,218 lines) and `tools/slang_ru.txt`
  (`b0c1c116…`, 4,969 lines) match Section 3; `build_stats.txt` raw TSV hashes
  are unchanged and match `THIRD-PARTY-NOTICES.txt` and
  `docs/benchmarks/evaluation.md`; legacy `src/correction/{eng,rus}.bin` are
  byte-identical to `crates/lng-core/src/{eng,rus}.bin`; external
  `sealed_v10.tsv`/`manifest.json` and `final_v10.tsv`/`manifest.json` match
  the SHA-256 values listed in Section 4 (rows were not read or inspected for
  this documentation pass).
- **v10 test verification (Linux aarch64, final code `42aed76`, 2026-12-19):**
  `lng-core` release tests pass 68 library + 28 personalization core + 13
  engine wiring tests + 12 engine invariants (including
  `isolated_two_letter_collisions_require_sentence_evidence`, covering the
  Windows root-test regression where isolated `vs`/prior-only two-letter
  collision now requires sentence evidence while Russian context still
  converts) + public acceptance 293/293;
  `edit_guard` 24 pure tests and `personal_host` 36 pure tests;
  `render_preview` 7/7 Python tests and 36 stub glass/backdrop tests; v10
  synthetic preview PNG hashes reproduce. Windows-target `cargo check --tests`
  passes locally (compile-only); Windows-native CI/build/test/package/artifact
  re-verification runs via GitHub Actions on the PR (exact run links, counts
  and artifact hashes are recorded in the PR checks and GitHub prerelease
  notes), and has not run in this Linux environment. No live Windows v10
  interactive verification or probe run exists, and live DPAPI/UIA runtime
  personalization checks have not been run. Final holdout `final_v10` was
  evaluated first and only once on frozen code `42aed76`: fresh recall 59.39%,
  precision 76.81%, FP 2/25,335 = 0.0079% (recall/precision targets failed);
  aggregate-only results are in `docs/benchmarks/v10-evaluation.md`.
- **Cargo.lock / crate verification (offline):** 17 locked packages = 2
  first-party workspace crates + 15 registry crates. All 15 registry `.crate`
  archives exist in the local cargo cache and their SHA-256 matched the
  `Cargo.lock` checksum. License metadata: 14 crates `MIT OR Apache-2.0`,
  `unicode-ident 1.0.27` `(MIT OR Apache-2.0) AND Unicode-3.0`; no crate ships
  a NOTICE file; full license texts and attribution are reproduced in
  `THIRD-PARTY-NOTICES.txt`.
- **URL checks:** Tatoeba download URLs, `https://tatoeba.org/en/downloads`,
  CC BY 2.0 FR and CC0 1.0 URLs returned HTTP 200 on 2026-12-19. External
  research URLs are checked in `docs/research/REFERENCES.md` (all reachable
  except the intentionally noted 404/500 pages).
- **Not re-verified in this pass:** raw Tatoeba TSV/archive contents were not
  re-downloaded or re-hashed; their hashes are taken from `build_stats.txt`,
  `THIRD-PARTY-NOTICES.txt`, `evaluation.md` and script constants. No legal
  review has been performed.
