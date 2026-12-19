# Informal-language benchmark (LNG v9)

This document describes the dedicated informal-language evaluation suites for
LNG v9, the expanded curated slang lexicons, and how to regenerate and run the
benchmark.

The suites are deliberately independent of the Tatoeba-derived `eval_dev.tsv` /
`eval_sealed.tsv` sentence splits:

- Conversational sentences are original, authored examples (chat, short
  replies, gaming, programming/tech, emotional language and profanity).
- Isolated word cases provide zero-context vocabulary coverage for slang,
  misspellings, loans, profanity, gaming and tech terms.
- Specialized guard suites cover stretched spelling, Russian transliteration,
  Kazakh protection, mixed-language input, punctuation-key Russian letters,
  case preservation, sequence context and brand/product names.

Generator: `tools/build_informal_benchmark.py` (Python 3 standard library only).

Outputs (default `--out <repo>/target/eval`, where `<repo>` is the repository
root containing `tools/` and `crates/`):

- `<repo>/target/eval/informal_dev.tsv`
- `<repo>/target/eval/informal_sealed.tsv`

Both files use the same 9-column TSV schema as `build_eval_datasets.py`
(`split category length flags dir token expected context_before context_after`),
with `split` set to `dev` or `sealed` so `lng-eval --split dev|sealed` works
unchanged.

## Slang lexicon audit and expansion

The two curated lists were audited for lowercase form, valid alphabet
characters, duplicates and trailing `*` markers, then substantially expanded
with original curated entries. Profanity is kept uncensored.

| File | Before (raw entries) | Before (unique) | After (unique) | Starred after | Invalid / duplicates after |
|---|---:|---:|---:|---:|---:|
| `tools/slang_en.txt` | 1,182 | 1,135 | 2,152 | 162 | 0 / 0 |
| `tools/slang_ru.txt` | 2,835 | 2,630 | 4,833 | 810 | 0 / 0 |

Notes:

- The original files contained 47 (EN) and 205 (RU) duplicate entries and one
  uppercase invalid EN entry (`XD`); duplicates were removed, `XD` is covered
  by lowercase `xd*`. All original unique entries are preserved.
- All lines are lowercase and use only `a-z` + apostrophe (EN) or Cyrillic
  `а-я` + `ё` (RU). Maximum entry length is 17 characters.
- `*` is kept only on high-frequency forms (existing stars preserved; new stars
  assigned sparingly for very common additions).
- Coverage includes Russian chat contractions/misspellings, youth slang,
  inflected English loans, gaming/streaming, programming/AI/DevOps, device
  hardware, crypto, profanity variants, English chat abbreviations/contractions,
  gaming/streaming terms, programming vocabulary, short abbreviations
  (`vs`, `ns`, `ms`, `kb`, `gb`, `id`, `ip`, `pc`, `tv`, etc.) and brand/product
  names (GitHub, Codex, Telegram, Discord, LNG, Nexora, etc.).

## Method

### Authored sentences

Each split and language has its own disjoint set of authored conversational
sentences, organized into six topics. Every sentence contributes:

- valid-input rows for all tokens (expected unchanged in the target language's
  layout, `dir` pointing to the opposite layout candidate);
- wrong-layout target rows for all flippable tokens of length >= 2 (physical
  US/RU keyboard flip, case and trailing punctuation preserved);
- sequence target rows for a subset of sentences: the preceding context is
  already wrong-layout, and the target token is also wrong-layout (flag
  `sequence`).

Authored sentence counts:

| Topic | dev RU | dev EN | sealed RU | sealed EN |
|---|---:|---:|---:|---:|
| chat | 15 | 14 | 14 | 14 |
| short | 10 | 10 | 10 | 10 |
| gaming | 12 | 12 | 12 | 12 |
| programming | 12 | 12 | 12 | 12 |
| emotional | 10 | 10 | 10 | 10 |
| profanity | 9 | 9 | 9 | 9 |
| **Total** | **68** | **67** | **67** | **67** |

### Isolated vocabulary

- A required core slang list (95 RU / 70 EN entries spanning the prompt's
  vocabulary, gaming, programming and chat terms) is partitioned disjointly
  between dev and sealed with a fixed seeded shuffle.
- Filler vocabulary is sampled deterministically from the cleaned
  `slang_ru.txt` / `slang_en.txt` files (600 RU + 500 EN words per split,
  2-18 characters), excluding core words, punctuation-key words, case-variant
  bases and stretch bases. Dev/sealed isolated pools are disjoint and the
  generator asserts this.
- Every isolated word emits both a wrong-layout target row (`ToRu` for RU
  intended words typed in EN layout; `ToEn` for EN intended words typed in RU
  layout) and a valid correctly-typed row with empty context.
- Final isolated pool sizes: RU 647/648 (dev/sealed), plus punctuation-key
  pools 62/75; EN 535/535. All lowercase isolated pools are mutually disjoint
  across splits.

### Specialized suites

- **Punctuation-key words** (`wrong_punctkeys_en_to_ru`): Russian words whose
  flipped token contains physical punctuation keys `, . ; ' [ ] `` ` ``.
  Dev includes `спасибо`, `люблю`, `хорошо`, `это`, `ещё`; sealed uses a
  disjoint set. The script asserts the `punctkeys` flag is set. Valid
  correctly-typed forms are also included.
- **Case variants**: titlecase and uppercase variants for both languages,
  emitted as wrong-layout and valid rows with `cap` / `caps` flags.
- **Stretched spelling** (`wrong_*_stretch`, `stretch_valid`): intended
  stretched words are flipped physically while preserving repeated letters
  (e.g. `привееет` -> `ghbdtttn` -> expected `привееет`; `hellooo` ->
  `руддщщщ` -> expected `hellooo`). Correctly typed stretched words must stay
  unchanged (both scripts). A few trailing `!` and capitalized stretch forms
  are included.
- **Transliteration guards** (`translit_guard`): Latin Russian transliteration
  (`privet`, `kak dela`, `spasibo`, `horosho`, etc.) must stay unchanged in
  isolated, phrase, Russian-context and English-context rows (`ToRu`).
- **Kazakh protection** (`kazakh_guard`): Kazakh Cyrillic words/phrases
  (including both Kazakh-only letters and shared Cyrillic forms such as
  `рахмет`, `салем`, `калайсын`) must stay unchanged under `ToEn`.
- **Mixed-language** (`mixed_valid`): code-switched RU/EN sentences; valid
  tokens of both scripts must stay unchanged.
- **Brand guards** (`brand_guard`): GitHub, Codex, Telegram, Discord, LNG,
  Nexora, ChatGPT, OpenAI, etc. (plus uppercase variants) must stay unchanged.

### Wrong-layout mapping and flags

Flipping uses the standard physical US/RU key positions (letters and
apostrophe), preserves original capitalization, and appends trailing
punctuation `.,!?` verbatim (expected = intended word + punctuation; token =
flipped word + punctuation). Flags follow the existing dataset conventions:
`cap`, `caps`, `punctkeys`, `sequence`, or `none` (combinable with commas, e.g.
`cap,punctkeys`; sequence rows use `sequence`).

## Determinism and file hashes

The default seed is `20261218`. Sentence banks and explicit guard pools are
fixed in the script; seeded shuffles control core partition, filler sampling
and ordering. Dev and sealed TSV outputs are generated deterministically from
the current script and `tools/slang_*.txt`: re-running from the repository
root, or from another working directory with `PYTHONHASHSEED=random`, produces
byte-identical files.

Current SHA-256 hashes (default seed `20261218`, current slang lists):

| File | Rows | SHA-256 |
|---|---:|---|
| `informal_dev.tsv` | 4,425 | `f0f7070f3a3190ead52c47f6b12360a84ab291fcc8c5b48119b7ced6e53e82a9` |
| `informal_sealed.tsv` | 4,498 | `6f3b8b3142d2453c736232390627f0825f53d54bb8804677c300a247414fa1d3` |

Regeneration into a clean temporary directory was compared byte-for-byte with
the frozen files in the evaluation directory; all hashes matched.

## Counts

### By category

| Category | dev | sealed |
|---|---:|---:|
| `wrong_en_to_ru` | 987 | 979 |
| `wrong_ru_to_en` | 899 | 908 |
| `wrong_punctkeys_en_to_ru` | 62 | 75 |
| `wrong_en_to_ru_stretch` | 99 | 99 |
| `wrong_ru_to_en_stretch` | 68 | 71 |
| `seq_en_to_ru` | 45 | 41 |
| `seq_ru_to_en` | 47 | 54 |
| `valid_ru` | 1,078 | 1,087 |
| `valid_en` | 917 | 933 |
| `stretch_valid` | 48 | 58 |
| `translit_guard` | 61 | 80 |
| `kazakh_guard` | 29 | 29 |
| `mixed_valid` | 72 | 70 |
| `brand_guard` | 13 | 14 |
| **Total rows** | **4,425** | **4,498** |
| **Wrong-layout targets** | **2,207** | **2,227** |
| **Valid rows** | **2,218** | **2,271** |

Both splits exceed the targets of >= 4,000 rows and >= 2,000 wrong-layout
target rows. Wrong-layout targets mix ToRu (RU intended, typed in EN layout:
`wrong_en_to_ru`, `wrong_punctkeys_en_to_ru`, `wrong_en_to_ru_stretch`,
`seq_en_to_ru`) and ToEn (EN intended, typed in RU layout:
`wrong_ru_to_en`, `wrong_ru_to_en_stretch`, `seq_ru_to_en`).

### By topic (row counts, including both targets and valid rows)

| Topic | dev | sealed |
|---|---:|---:|
| `isolated_vocab` | 2,364 | 2,366 |
| `chat` | 292 | 305 |
| `gaming` | 299 | 302 |
| `programming` | 274 | 264 |
| `emotional` | 234 | 227 |
| `profanity` | 182 | 189 |
| `short` | 82 | 87 |
| `punctkeys` | 124 | 150 |
| `stretch` | 215 | 228 |
| `case_variants` | 92 | 92 |
| `sequence` | 92 | 95 |
| `translit_guard` | 61 | 80 |
| `kazakh_guard` | 29 | 29 |
| `mixed_language` | 72 | 70 |
| `brand_guard` | 13 | 14 |

### By flag

Flags can co-occur, so totals are not mutually exclusive row counts.

| Flag | dev | sealed |
|---|---:|---:|
| `cap` | 84 | 91 |
| `caps` | 64 | 61 |
| `punctkeys` | 340 | 360 |
| `sequence` | 92 | 95 |

## How to run

Regenerate the suites from the repository root (default output:
`target/eval/informal_dev.tsv` and `target/eval/informal_sealed.tsv`):

```bash
python3 tools/build_informal_benchmark.py

# or choose an explicit repo-relative output directory and seed:
python3 tools/build_informal_benchmark.py \
  --out target/eval \
  --seed 20261218
```

Options: `--out DIR` (default `<repo>/target/eval`, resolved from the script
location), `--seed N` (default `20261218`), `--slang-ru PATH`, `--slang-en PATH`
(default to `slang_ru.txt` / `slang_en.txt` next to the script). The generator
prints category, topic, flag, target/valid and disjointness summaries and
fails if minimum counts or disjointness checks are not met.

Build and run the evaluator on the dev split from the repository root:

```bash
CARGO_TARGET_DIR=target cargo build \
  --manifest-path crates/lng-core/Cargo.toml \
  --release --bin lng-eval

target/release/lng-eval \
  --engine v81 --split dev target/eval/informal_dev.tsv
```

`target/release/lng-eval` can also be pointed at any generated file explicitly,
for example `--engine v9 --split sealed target/eval/informal_sealed.tsv`.

## Baseline v8.1 (dev split, measured)

Measured on 2026-12-18 against `informal_dev.tsv` (4,425 rows: 2,207 targets,
2,218 valid; identical bytes to the current hash above). The engine was still
being tuned while this benchmark was prepared; final v9 numbers will be
updated later by Agent F.

**OVERALL: recall 53.15%, precision 99.32%, FP rate 0.000%, missed 1,026,
wrong 8, FP 0.**

| Category | targets | valid | recall | precision | missed | wrong | fp |
|---|---:|---:|---:|---:|---:|---:|---:|
| `wrong_en_to_ru` | 987 | 0 | 58.97% | 98.64% | 397 | 8 | 0 |
| `wrong_ru_to_en` | 899 | 0 | 49.28% | 100.00% | 456 | 0 | 0 |
| `wrong_punctkeys_en_to_ru` | 62 | 0 | 48.39% | 100.00% | 32 | 0 | 0 |
| `wrong_en_to_ru_stretch` | 99 | 0 | 29.29% | 100.00% | 70 | 0 | 0 |
| `wrong_ru_to_en_stretch` | 68 | 0 | 67.65% | 100.00% | 22 | 0 | 0 |
| `seq_en_to_ru` | 45 | 0 | 48.89% | 100.00% | 23 | 0 | 0 |
| `seq_ru_to_en` | 47 | 0 | 44.68% | 100.00% | 26 | 0 | 0 |
| `valid_ru` | 0 | 1,078 | — | 100.00% | 0 | 0 | 0 |
| `valid_en` | 0 | 917 | — | 100.00% | 0 | 0 | 0 |
| `stretch_valid` | 0 | 48 | — | 100.00% | 0 | 0 | 0 |
| `translit_guard` | 0 | 61 | — | 100.00% | 0 | 0 | 0 |
| `kazakh_guard` | 0 | 29 | — | 100.00% | 0 | 0 | 0 |
| `mixed_valid` | 0 | 72 | — | 100.00% | 0 | 0 | 0 |
| `brand_guard` | 0 | 13 | — | 100.00% | 0 | 0 | 0 |

Direction split: ToEn 1,014 targets / 1,186 valid, recall 50.30%, precision
100.00%; ToRu 1,193 targets / 1,032 valid, recall 55.57%, precision 98.81%.
By flag: `cap` ToRu 50.00% (14 targets), `cap` ToEn 47.37% (19 targets);
`caps` ToRu 0.00% (15 targets), `caps` ToEn 0.00% (15 targets);
`punctkeys` ToRu 37.94% (340 targets, 8 wrong); `sequence` ToRu 48.89%,
`sequence` ToEn 44.68%. The 8 wrong corrections are all in the
`wrong_en_to_ru` bucket and are also reflected in the `punctkeys` slice.

Informational v9 snapshot measured at the same time with the then-current
embedded tables (`build_stats`: EN `slang_added=536`, RU `slang_added=1982`,
i.e. before a rebuild with the expanded slang lists): recall 95.79%, precision
99.62%, FP rate 0.271% (6 FP, all in `valid_en`), missed 91, wrong 2. This is
not an acceptance gate and should be re-measured after the lexicon tables are
rebuilt.

The sealed split was generated and structurally validated but was not run
through the engine here; it is reserved for final evaluation.

## Assumptions and limitations

- **Slang-list overlap is intentional for isolated vocabulary coverage.**
  Isolated word rows are drawn from (a disjoint partition of) the curated
  slang lists, so isolated recall reflects lexicon coverage directly. Authored
  sentences include both slang-listed and ordinary/colloquial words and
  provide the more realistic generalization signal.
- Core slang and isolated pools are disjoint across dev/sealed, and authored
  sentences are distinct across splits, but natural conversational vocabulary
  (e.g. `норм`, `го`, `lol`, `bro`) recurs in sentences and across categories.
- Tokens contain letters (and apostrophes for English), plus one trailing
  punctuation character from `.,!?`; digits, emoji, hyphens and multi-word
  tokens are out of scope for this suite.
- Wrong-layout tests flip one token at a time (plus `sequence` rows where the
  preceding context is already wrong-layout). Context strings are authored
  sentences, not random text.
- Transliteration, Kazakh, punctuation-key and brand guard lists are curated
  representative sets, not exhaustive dictionaries.
- The evaluator processes rows sequentially and updates session context from
  `context_before`; isolated empty-context rows are emitted first while the
  session prior is zero.
- `lng-eval` reports precision as correct/changed and FP rate over valid rows;
  target rows where output equals input count as `missed`, and changed-but-wrong
  target outputs count as `wrong`.
