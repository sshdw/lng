# Benchmark Data Notice and Attribution

This notice covers the benchmark documentation, frozen datasets' derivations
and committed evaluator output excerpts under `docs/benchmarks/`. It is a
factual attribution and change record, not legal advice and not an outbound
license for LNG. LNG currently has no top-level `LICENSE`; outbound licensing
remains an owner decision (see `THIRD-PARTY-NOTICES.txt` and
`docs/PROVENANCE.md`).

## 1. Tatoeba attribution (CC BY 2.0 FR)

The frozen main suites `eval_dev.tsv` and `eval_sealed.tsv` (88,000 rows each;
externally built inputs, not committed to the repository) and the committed
main-suite output excerpts derived from them use Tatoeba sentence data:

- Source exports (Tatoeba per-language full exports, downloaded 2026-12-18;
  weekly exports last modified 2026-12-12 06:39 UTC):
  - `https://downloads.tatoeba.org/exports/per_language/eng/eng_sentences.tsv.bz2`
  - `https://downloads.tatoeba.org/exports/per_language/rus/rus_sentences.tsv.bz2`
  - via `https://tatoeba.org/en/downloads`
- License: **Creative Commons Attribution 2.0 France (CC BY 2.0 FR)**,
  `https://creativecommons.org/licenses/by/2.0/fr/`.
- Attribution: **Tatoeba Association and Tatoeba contributors**,
  `https://tatoeba.org`.
- The per-language export files contain sentence IDs, language codes and
  sentence text, without contributor names.
- Pinned hashes: decompressed English TSV
  `39080818f25ad6d79294348dc7e62ab37d385daab3d953579d7fd417f3dad7a9`,
  Russian TSV
  `5a6412f0993c005b97022012a58f2bd5a9f70799c992c31f578630e5642af1cd`;
  archive and frozen-suite hashes are recorded in `THIRD-PARTY-NOTICES.txt`
  and `docs/benchmarks/evaluation.md`.

### Changes made by LNG

The main suites are built by `tools/build_eval_datasets.py`:

- Sentences are filtered (3–50 words, at most 240 characters, no tabs/newlines,
  no `http`, `www.` or `@`) and split deterministically by Tatoeba sentence ID:
  `id % 10` in `0..7` train, `8` development, `9` sealed. Only dev/sealed IDs
  8/9 form the suites; train feeds the v9/v10 embedded language tables.
- Sentences are tokenized into single-word rows with one optional trailing
  punctuation character. Wrong-layout rows replace a word with its deterministic
  physical US/RU layout flip; sequence rows also flip preceding tokens to model
  a wrong-layout prefix. `context_before` is the sentence text before the token
  truncated to the last 200 characters; `context_after` is the remainder
  truncated to 30 characters. Tabs/newlines are normalized to spaces.

### Committed output excerpts

The committed evaluator outputs `docs/benchmarks/*-main*.txt`
(`v9-dev-main.txt`, `v9-dev-main-fresh.txt`, `final-sealed-main*.txt`,
`post-hardening-sealed-main*.txt`, `final-hardened2-sealed-main*.txt`,
`final-round3-sealed-main*.txt`) include a "sample errors" section with up to
50 failing rows per run. Each line shows `token`, `expected`, `got` and
`before=` (a substring of the Tatoeba-derived `context_before`). These
excerpts, and individual example tokens/fragments quoted in
`docs/benchmarks/evaluation.md`, `methodology.md` and
`short-word-context-analysis.md`, are Tatoeba-derived material and remain
under **CC BY 2.0 FR** with the attribution above. Changes made for these
excerpts: tokenization, layout flipping, truncation to bounded context,
row-level formatting/aggregation and selection of failing rows. No endorsement
by Tatoeba is implied.

The `special` and `informal` output files (`*-special*.txt`, `*-informal*.txt`)
and `v81-special-dev.txt` (summary only) contain no Tatoeba sentence text:
the special and informal suites are original authored LNG fixtures generated
by `tools/build_special_datasets.py` and `tools/build_informal_benchmark.py`
(informal isolated words are sampled from the original LNG lists
`tools/slang_en.txt` / `tools/slang_ru.txt`). Their evaluator outputs
nevertheless follow the same sample-error format and are original LNG
benchmark material.

## 2. Sealed v9 caveat: committed sample errors and non-blind evaluation

Committed sealed output files include up to 50 sample errors per run, so
sealed tokens, expected outputs and context fragments are visible in this
repository. In particular:

- The blind pre-review sealed outputs preserved as `final-sealed-*.txt`
  contain the pre-review sealed false positives (8 total: examples preserved
  in `docs/benchmarks/evaluation.md`), and all later sealed output files
  (`post-hardening-sealed-*`, `final-hardened2-sealed-*`,
  `final-round3-sealed-*`) similarly expose failing sealed examples.
- The final round-3 sealed run is **non-blind**: the independent reviewer had
  inspected earlier sealed aggregates/false positives and prior round results,
  and later fixes were review-informed. See `docs/benchmarks/evaluation.md`
  for the labeling and preserved historical outputs.
- Consequently the sealed split is no longer a blind holdout for future work.
  Do not use sealed files, sealed sample errors or sealed aggregates for
  lexicon/trigram construction, parameter or threshold selection,
  transliteration-list expansion, or manual rule tuning. Any future claim of
  blind sealed performance would require a newly authored or newly held-out
  split.

## 3. Provenance and related records

- `docs/PROVENANCE.md` — full data provenance: embedded v9/v10 table pipeline
  (`tools/build_language_tables.py`, Tatoeba train split `id % 10 < 8`, CC BY
  2.0 FR), v8.1 CC0 tables, original slang lists, dataset builders, excluded
  sources (no FrequencyWords, wordfreq, SCOWL, Hunspell, Wiktionary/Urban
  Dictionary, competitor code/assets/tables/tests, private chat scraping) and
  versioned-release/local-personalization rules.
- `THIRD-PARTY-NOTICES.txt` — attribution, license texts and outbound-license
  status.
- `docs/benchmarks/evaluation.md` and `docs/benchmarks/methodology.md` —
  metrics, split rules, hashes and limitations.
