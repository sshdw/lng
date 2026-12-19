# LNG v9 — Performance and Memory Audit

Author: Agent I (Performance & Memory), 2026-12-18.

> **Supersession note (2026-12-19):** This file is a historical pre-review snapshot measured against commit `b686302` (pre-hardening, 32 core tests, sequential-primary 99.88% dev metric). Final round-3 results are in [`evaluation.md`](evaluation.md): frozen core passes **60/60** unit tests; `lng-eval` over the 88,000-row main DEV suite (5 runs) measured **25.82 µs/row minimum**, **35.02 µs/row median** and 38.81 µs/row mean on the shared host; embedded tables remain **1,180,251 bytes** across the same four files. The core/allocation measurements and optimization recommendations below remain historical Linux core observations and future-work guidance; native Windows runtime measurements (private working set, capture/compose timing, end-to-end input latency) remain planned in §9 and were not performed on Linux.

Scope: read-only audit of the frozen v9 snapshot plus independent Linux measurements of
`crates/lng-core`; only this report was added to the repository.
No Windows measurements were fabricated: every Windows-side statement below is either
static code analysis or an explicitly labelled v8.1 baseline / measurement plan.

Historical snapshot audited (pre-round-1/2/3 hardening): commit `b686302d3d9b03c79d12f47974c3da95c6208058`
("Freeze LNG v9 engine, bump package to 9.0.0 and add final evaluation outputs").
All core source/table hashes recorded during measurement matched that commit
(`engine.rs` `89f8439b…`, `context.rs` `f73b7992…`, `score.rs` `e3ffa95d…`,
`kazakh.rs` `bb9cf92a…`, `layout.rs` `3d826ca2…`, `translit.rs` `7f280af7…`,
`tables.rs` `c866543d…`; table files `9e840446…`, `b19f76aa…`, `96d94632…`,
`0784a921…`).

---

## 1. Executive summary

- **Evaluator (`lng-eval --engine v9`, 88,000 dev rows):** CPU time median **1.863 s**
  (**21.17 µs/row**, min 21.11 µs/row) across 9 runs. Wall time under shared-VPS
  co-tenant load: median **2.049 s** (23.29 µs/row), min 1.969 s (22.37 µs/row).
- **Decision-only probe (no file I/O, in-process):** median **12.58 µs/row** CPU
  (1.107 s for 88k rows); with the sequential `Session::observe` call that mirrors
  `lng-eval`/the Windows integration path: **21.36 µs/row** CPU (1.879 s).
  Evaluator file parsing/formatting/bucketing overhead is within measurement noise
  (<1 µs/row); the engine decision plus session update account for essentially all
  evaluator CPU.
- **Typical 160-character context:** `correction_context` takes **17.5–21.2 µs**
  CPU depending on direction/token; `context::analyze_context` alone is 12.6 µs;
  `Session::observe` repeats a full context analysis at 15.0 µs. With no context,
  a typical correction is 5.6 µs CPU. A 10-character word with 160-char context is
  19.1 µs CPU.
- **Worst observed portable-core hotspot:** `translit::is_russian_transliteration`
  on adversarial 24-character lowercase tokens: **272–379 µs CPU** and
  **3,756–5,437 heap allocations** (148–263 KB allocated churn, ~75 KB peak live)
  per call, versus 2.9 µs / 30 allocations for typical words. 25+ character tokens
  exit immediately (the length guard). This is bounded and sub-millisecond, but it
  is the clearest avoidable allocation/latency spike in the engine.
- **Typical hot-path heap churn:** 100 allocations / 12.3 KB allocated / 7.1 KB
  peak for a ToRu correction with 160-char context; ~146 allocations and ~22 KB
  allocated when `Session::observe` also runs. All of it is transient on the UIA
  worker thread; the low-level keyboard hook performs no heap allocation.
- **Memory:** embedded tables total **1,180,251 bytes** (1.126 MiB) and are verified
  present in the Windows-target LTO `.rdata` (total `.rdata` 1,244,224 bytes;
  `.text` 334,401 bytes). Gzip-9 compresses the tables only to 1,082,484 bytes
  (8.3% reduction), so the release ZIP should grow by roughly 1.08 MB before ZIP
  overhead. Legacy v8.1 `eng.bin`/`rus.bin` tables (7,374 bytes) are **not** linked
  into the production object.
- **Windows idle/timer audit:** no periodic wakeups at rest. `TIMER_ANIM` (16 ms)
  runs only while on-screen and not settled and is killed by `sync_anim_timer`;
  `TIMER_BACKDROP` is one-shot and is killed when it fires, with no re-arm in live
  fallback; `hide_now` stops both timers and frees the backdrop map, DIB and scratch.
  A pre-existing (v8.1) 24 ms `TIMER_LAYOUT` poll runs only while a text field is
  authorized. `draw_once` is still called on every animation tick, but redundant
  `UpdateLayeredWindow` uploads are suppressed by the submitted-frame/hit digest.
- **Top recommendations:** (1) make transliteration matching allocation-light and
  bounded; (2) remove `Vec<char>` alphabet rebuilding in `layout::map_core` and
  allocation churn in context analysis / `Session::observe`; (3) measure Windows
  private working set, GDI/USER handles, compose/capture time and idle CPU using the
  plan in §9; (4) replace the UIA worker's synchronous 4/12/24 ms retry sleeps with
  a queued retry and coalesce `WM_APP_WAKE` posts; (5) consider lazy frame stats.

---

## 2. Environment and methodology

### 2.1 Hardware, toolchain, profile

| Item | Value |
| --- | --- |
| Host | Linux 7.0.0-1013-oracle aarch64, 2 vCPU ARM Neoverse-N1, 11 GiB RAM, 4 GiB swap |
| Toolchain | rustc 1.99.0 (`b940084d7`), cargo 1.99.0 (`5f94df478`) |
| Crate | `lng-core` 9.0.0, no third-party dependencies, release bin `lng-eval` |
| Build profile | Workspace `[profile.release]`: `opt-level="s"`, `lto=true`, `codegen-units=1`, `panic="abort"`, `strip=true` (inherited because `lng-core` is a workspace member) |
| Evaluator binary | release `lng-eval` from a temporary scratch target directory, 1,643,240 bytes, sha256 `202e93f76faa616faf9dc43374ea21460f38d9c7c198b788ef089a2fc3a29e40` |
| Probe binary | standalone probe build from a temporary scratch target directory (same release profile), sha256 `f303a9f1f60cd6fde282c4356185c09aecdde21a977c366178a4b9b283102b77` |
| Main dev dataset | `eval_dev.tsv` from the external evaluation data directory, 88,000 data rows, sha256 `456d85c16ed18c0c62a1b5ec19b224388319445f28c6945d8fa68d430dc34214` |

Build command used:

```bash
CARGO_TARGET_DIR=target-i cargo build --locked \
  --manifest-path crates/lng-core/Cargo.toml --release --bin lng-eval
```

### 2.2 Shared-VPS contention and CPU-time metric

The VPS runs concurrent co-tenant workloads (a persistent process at ~100% of one
vCPU plus other agents' builds/benchmarks during the audit; load average fluctuated
between ~1.3 and ~3.3). Wall-clock timings therefore showed large preemption outliers
(e.g. one 88k evaluator run took 5.18 s wall while using 1.96 s CPU).

To keep measurements meaningful, the final dataset benchmark recorded both wall
time and child CPU time (`getrusage`), and the probe used
`clock_gettime(CLOCK_PROCESS_CPUTIME_ID)`. CPU-time figures are stable to ±0.5% and
are the primary numbers below; wall medians/minima are reported alongside.
Windows CPU/latency is expected to differ (x64, different microarchitecture, actual
UIA/GDI work) and cannot be measured on this host.

### 2.3 Probe design (in-process, no file I/O)

The temporary harness (outside the repository, not committed) links the repo
`lng-core` crate with the same release profile and:

1. Loads `eval_dev.tsv` once into memory (`token`, `context_before`, `dir`).
2. Runs five timed passes of:
   - decision-only: `correction_context(token, dir, before, 0.0)` (no session);
   - decision+observe (mirrors `lng-eval`): same plus `session.observe(before, observed)`
     with a fresh `Session` per pass.
3. Times focused micro-calls with 5 batches × 1,000–200,000 iterations and reports
   both wall and process-CPU latency.
4. Measures allocation count, allocated bytes and peak live bytes per call with a
   counting `#[global_allocator]` wrapping the system allocator.
5. Measures adversarial tokens/contexts within the real input bounds: token ≤33
   characters (`engine.rs::correction_context`), transliteration only 2–24 lowercase
   ASCII characters (`translit.rs`), automatic context ≤160 characters (`auto_edit`
   `CONTEXT_CHARS`), practice 120 characters, plugin 240 bytes.

Reproduction artifacts (logs, probe source, hashes) were kept in a temporary
scratch directory outside the repository (not committed).

---

## 3. Measured portable-core latency

### 3.1 Full 88,000-row dev suite

`lng-eval --engine v9 --split dev eval_dev.tsv` — output verified as
`OVERALL total=88000 targets=48000 valid=40000 recall=99.88% precision=99.92%
fp_rate=0.000% missed=22 wrong=38 fp=0` (matches frozen
`docs/benchmarks/v9-dev-main.txt`).

| Measurement | Wall median | Wall min | CPU median | CPU min | CPU max |
| --- | --- | --- | --- | --- | --- |
| `lng-eval` v9, 9 runs (includes TSV parse/format/bucketing) | 2.0491 s = **23.29 µs/row** | 1.9687 s = 22.37 µs/row | 1.8633 s = **21.17 µs/row** | 1.8575 s = 21.11 µs/row | 1.9624 s = 22.30 µs/row |
| Probe decision-only, 5 passes (no I/O, prior=0, no observe) | 1.1973 s = 13.61 µs/row | 1.1676 s = 13.27 µs/row | 1.1070 s = **12.58 µs/row** | 1.1045 s = 12.55 µs/row | 1.108 s = 12.59 µs/row |
| Probe decision + `Session::observe`, 5 passes | 2.0403 s = 23.19 µs/row | 2.0008 s = 22.74 µs/row | 1.8794 s = **21.36 µs/row** | 1.8748 s = 21.30 µs/row | 1.890 s = 21.48 µs/row |

Interpretation:

- The evaluator's I/O, row `String` allocation, `BTreeMap` bucketing and stdout
  formatting add little CPU over the in-process decision+observe loop; the engine
  decision and session update account for essentially all evaluator CPU.
- `Session::observe` is **~41% of combined per-row CPU** on this dataset
  (21.36 − 12.58 = 8.78 µs/row) and ~42% with a 160-character context
  (15.0 of 36.2 µs), because it re-runs `analyze_context` over the preceding
  context; avoiding the duplicate analysis is the single largest typical-path
  optimization opportunity.
- Dataset contexts are short: `eval_dev.tsv` `context_before` is 19.7 bytes mean,
  16 median, 42 p90, 93 p99, 200 max; 12,664 rows have empty context. This is why
  the dataset average (12.6 µs decision-only) is below the 160-character-context
  probe numbers in §3.3.

### 3.2 Evaluator startup

30 process launches each, wall clock, on the now-quieter VPS:

| Command | Median | Min | p90 | Max |
| --- | --- | --- | --- | --- |
| `lng-eval --engine v9 --split dev empty.tsv` (header only) | 0.91 ms | 0.81 ms | 1.80 ms | 4.47 ms |
| `lng-eval --engine v9 --split dev one.tsv` (1 data row) | 0.95 ms | 0.88 ms | 1.13 ms | 1.93 ms |
| `lng-eval --engine v81 empty.tsv` | 0.91 ms | 0.82 ms | 1.63 ms | 1.94 ms |
| `/bin/true` spawn baseline | 0.66 ms | 0.56 ms | 1.66 ms | 2.21 ms |

Tables are compile-time `include_bytes!` read-only data with no startup parsing or
deserialization, so startup is dominated by process creation; the incremental cost of
the v9 evaluator over `/bin/true` is ~0.25 ms. First lookups fault in table pages on
demand.

### 3.3 Typical calls and primitives (160-character context)

Contexts in this section are exactly 160 characters:
RU prose = "Я постараюсь не мешать тебе и сделаю всё, что смогу, чтобы сегодня
вечером мы наконец-то закончили эту работу и спокойно пошли домой. Завтра…" (first
160 chars); EN prose = equivalent English sentence (first 160 chars).

| Call | CPU median (µs) | CPU min (µs) | Wall median (µs) | Heap per call (allocs / bytes / peak live) |
| --- | --- | --- | --- | --- |
| `correction_context("ghbdtn", ToRu, RU ctx160, 0.0)` | **21.15** | 21.00 | 22.59 | 100 / 12,281 B / 7,110 B |
| `correction_context("ghbdtn", ToRu, EN ctx160, 0.0)` | 20.05 | 19.98 | 21.32 | 108 / 7,729 B / 3,946 B |
| `correction_context("руддщ", ToEn, EN ctx160, 0.0)` | 17.54 | 17.52 | 18.27 | 108 / 7,729 B / 3,946 B |
| `correction_context("gjcnfhf.cm", ToRu, RU ctx160, 0.0)` (10-char word + 160 ctx) | 19.14 | 19.07 | 19.84 | 75 / 10,943 B / 7,114 B |
| `correction_context("ghbdtn", ToRu, "", 0.0)` (no context) | 5.58 | 5.55 | 5.98 | 55 / 3,082 B / 1,412 B |
| `context::analyze_context(RU ctx160)` | **12.56** | 12.53 | 13.22 | 45 / 9,199 B / 7,104 B |
| `context::analyze_context(EN ctx160)` | not isolated (see decisions) | — | — | 85 / 6,198 B / 3,936 B |
| `Session::observe(RU ctx160, "привет")` | **15.02** | 14.96 | 16.08 | 46 / 10,040 B / 7,697 B |
| `layout::map_core("ghbdtnkjdf", ToRu)` (10 chars) | 1.56 | 1.55 | 1.62 | 15 / 982 B / 628 B |
| `score::analyze(En, "ghbdtn")` (unknown) | 0.42 | 0.42 | 0.43 | 6 / 108 B / 48 B |
| `score::analyze(Ru, "привет")` (known) | 0.31 | 0.31 | 0.32 | 0 / 0 B / 0 B |
| `tables::lexicon(Ru).lookup("привет")` | 0.08 | 0.08 | 0.08 | 0 |
| `tables::lexicon(En).lookup("hello")` | 0.07 | 0.07 | 0.08 | 0 |
| `tables::lexicon(Ru).lookup(absent)` | 0.09 | 0.09 | 0.10 | 0 |
| `tables::trigram(Ru).score("привет")` | 0.22 | 0.22 | 0.23 | 0 |
| `score::protected_identifier("github")` | 0.07 | 0.07 | 0.07 | 0 |
| `kazakh::is_protected_word("ауыл")` | 0.09 | 0.09 | 0.09 | 0 |
| `kazakh::context_is_kazakh(RU ctx160)` | 2.09 | 2.09 | 6.29* | 0 |

\* wall median for `context_is_kazakh` was inflated by co-tenant preemption; CPU time
is 2.09 µs.

Observations:

- **Context analysis dominates typical decisions.** For a 160-character context:
  12.6 µs of the 21.2 µs `ghbdtn` decision (≈59%); the remainder is mapping,
  scoring/analysis and transliteration protection. `Session::observe` adds another
  full 15.0 µs pass.
- **Empty-context decision (5.58 µs)** breaks down roughly as `layout::map_core`
  1.56 µs + transliteration DP ~2.9 µs + two `score::analyze` calls (~0.4 µs each)
  + `token` lowercasing/candidate scaffolding. Both `map_core` and transliteration
  are larger than all lexicon/trigram lookups combined (sub-0.1 µs each).
- **Lexicon binary search is fast:** sorted 64-bit FNV-1a hashes in `tables.rs`;
  46,041 and 78,541 entries → ~16–17 comparisons, measured 0.07–0.09 µs (tables fit
  in L2/L3 on this host; cold-cache Windows behavior will be slower on first touches).
- **Kazakh/protected lookups are logarithmic and negligible:** `PROTECTED` has 190
  sorted unique entries (`binary_search`, 0.07 µs); `KAZAKH_WORDS` has 340 sorted
  unique entries (`binary_search`, 0.09 µs) — both verified sorted/unique. The
  linear slices (`PROTECTED_UPPER_ACRONYMS` 13/16 entries, `CODE_KEYWORDS` 30 entries
  only in ToRu code context, `DOMAIN_TLDS` 75 entries only when a token contains
  `.`) are cold or tiny; `looks_like_identifier` only runs if the token contains
  `.` and then allocates a lowercase copy plus one `String` per dot.
  `kazakh::context_is_kazakh` scans only the current sentence fragment (2.1 µs for
  160 chars).

---

## 4. Adversarial inputs and allocation hotspots

### 4.1 Transliteration DP worst case

`translit::is_russian_transliteration` (`crates/lng-core/src/translit.rs:76`) is
called from `translit_blocked` (`engine.rs:307`) in both the known-target and
unknown-target branches of `evaluate`, for ToRu tokens that are 3–24 lowercase ASCII
characters and not in the EN lexicon. It runs a layered DP over `TOKENS` with a
64-candidate cap per position, cloning `Vec<String>` layers and allocating a new
`String` for every candidate prefix.

| Input (standalone function) | Result | CPU median (µs) | Allocs | Bytes allocated | Peak live |
| --- | --- | --- | --- | --- | --- |
| `"privet"` | true | 2.98 | 32 | 1,594 | 974 |
| `"ghbdtn"` | false | 2.90 | 30 | 1,548 | 928 |
| `"shchshchshchshchshchshchsh"` (26 chars) | false | 0.00 (length guard) | 0 | 0 | 0 |
| `"shch"×6` (24 chars) | false | **275.4** | 3,756 | 148,044 | 50,884 |
| `"c"×24` | false | **379.1** | 5,437 | 251,304 | 74,692 |
| `"y"×24` | false | 275.9 | 3,795 | 199,812 | 70,858 |
| `"j"×24` | false | 286.9 | — | — | — |
| `"e"×24` | false | 272.3 | — | — | — |
| `"x"×24` | false | 287.6 | — | — | — |
| `"yeye"×6` | false | 315.6 | — | — | — |
| `"shch"×3` (12 chars) | false | 106.9 | — | — | — |

Token calls with a 160-character RU context (includes the ~21 µs context cost):

| Token (ToRu, RU ctx160) | CPU median (µs) | Result | Notes |
| --- | --- | --- | --- |
| `ghbdtttn` (stretched) | 23.35 | Some | typical |
| `k.,k.` (punctuation keys) | 20.24 | Some | typical |
| `ghbdtn...` (trailing punctuation candidates) | 34.45 | Some | 219 allocs / 17,583 B / 7,113 B peak; 4 `Mapping` candidates |
| `gjybvf..` | 34.60 | Some | multiple candidates |
| `"shch"×6` | **301.8** | None | DP |
| `"c"×24` | **400.6** | Some | DP; 5,515 allocs / 262,975 B / 75,284 B peak |
| `"y"×24` | 297.3 | None | DP |
| `"j"×24` | 314.0 | None | DP |
| `"e"×24` | 297.7 | Some | DP |
| `"x"×24` | 316.0 | None | DP |
| `"yeye"×6` | 343.0 | Some | DP |
| 32-char `abcdefghijklmnopqrstuvwxyzabcdef` | 22.19 (ToRu) / 15.81 (ToEn) | None | >24 skips translit |

Random lowercase ASCII tokens (40 deterministic seeds each, alternating RU/EN
160-char contexts):

- 24 characters: min 15.59 µs, median **37.17 µs**, max **230.20 µs** (ToRu).
- 32 characters: min 15.56 µs, median 22.14 µs, max 29.97 µs (translit length guard
  skips the DP; remaining cost is context + mapping + scoring).

Assessment: the DP is bounded (positions ≤24, ≤64 candidates/layer) and sub-ms, so
it is not an operational DoS, but it is a **3–4 order-of-magnitude allocation spike**
over normal words (3.7k–5.4k heap allocations in <0.4 ms). The main cause is
`layers[pos].clone()` deep-cloning every `String` plus allocating a new `String` per
candidate; replacing strings with compact fixed-size candidate state or parent-index
links should make the worst case ~10× faster with ~20× fewer allocations.

### 4.2 Adversarial contexts

All contexts are 160 characters except the code-keyword case; token = `ghbdtn` ToRu.

| Context (160 chars) | CPU median (µs) | Notes |
| --- | --- | --- |
| Typical RU prose | 21.15 | baseline |
| Typical EN prose | 20.05 | baseline |
| `"hj,jnf. "` × 20 (wrong-layout `работаю.`) | **142.97** | Each chunk has punctuation-key mapping + lowercase + analysis; all 20 chunks parsed before only the last 12 are used |
| `"я и в на да нет "` × 12 | 50.77 | Many short words → many `analyze`/`flip_word` calls |
| `"а"` × 160 (single 160-char token) | 43.59 | One huge word (rejected by word_evidence >32 chars after lowercasing) |
| 24 random 7-char Latin words | 37.05 | worst of random-word set |
| Mixed punctuation chunks (`"ghbdtn,... hj,jnf.. xnj? "` × 8) | 15.16 | |
| 159 characters of `"qzx"` repeated | 10.87 | |
| 25 newline-separated lines | 9.98 | |
| 160 dots | 7.99 | boundary scan; allocs 6 / 5,072 B / 4,096 peak (Vec<(usize,char)>) |
| `"const "` × 20 (120 chars) | 1.03 | `in_code_or_shell_context` early exit before context analysis |

Pathological punctuation/context behavior is bounded by the context limit (160
chars in `auto_edit`, 120 in practice, 240 bytes in the Npp plugin), so the worst
observed context adds ~0.14 ms. Still, two avoidable patterns exist:

- `last_sentence_boundary` (`context.rs:179`) collects `Vec<(usize, char)>` on every
  call, and for each non-letter-adjacent `.` builds a `chunk: String` and scans
  around it; repeated dots within one whitespace chunk make this O(n²) in the bounded
  chunk length.
- `context_words` (`context.rs:137`) maps/lowercases/analyzes **every** whitespace
  chunk in the context before `analyze_context` takes only the last 12 words
  (`words.iter().rev().take(12)`). The "working dots" case is dominated by analyzing
  chunks that are never used.

### 4.3 Hot-path allocation accounting

Measured with the counting allocator for single calls (all allocations in the probe
are from `lng-core`; numbers include Rust `String`/`Vec` growth):

| Operation | Allocs | Bytes allocated | Peak live | Main allocation sites |
| --- | --- | --- | --- | --- |
| `correction_context` typical 160-char ctx (ghbdtn ToRu) | 100 | 12,281 | 7,110 | `analyze_context` 45 allocs/9,199 B; `map_core` 15 allocs/982 B; translit DP 30 allocs/1,548 B; `token.to_lowercase`, `in_code_or_shell_context` `to_ascii_lowercase`, candidate/output `String`s |
| `correction_context` 160-char EN ctx (руддщ ToEn) | 108 | 7,729 | 3,946 | `analyze_context` EN 85 allocs/6,198 B |
| `correction_context` empty context (ghbdtn ToRu) | 55 | 3,082 | 1,412 | `map_core` (15), translit DP (30), lowercasing/candidates (10) |
| `correction_context` valid word (hello ToRu, 160 ctx) | 69 | 10,720 | 7,109 | context + mapping/scoring before rejecting |
| `correction_context` `ghbdtn...` (160 ctx) | 219 | 17,583 | 7,113 | 4 `Mapping` candidates, each remapping/scoring |
| `correction_context` `c`×24 (160 ctx) | 5,515 | 262,975 | 75,284 | translit DP (5,437 allocs / 251,304 B) |
| `context::analyze_context` RU 160 | 45 | 9,199 | 7,104 | `last_sentence_boundary` `Vec<(usize,char)>`; `context_words` lowercased Strings + word strings; `flip_word` Strings; `collapse_runs` Vec<char>+String on unknown words |
| `context::analyze_context` EN 160 | 85 | 6,198 | 3,936 | More words (apostrophes/punctuation chunks add mapped Strings) |
| `Session::observe` RU 160 + word | 46 | 10,040 | 7,697 | Builds a new bounded `String` (~context+word), then `analyze_context` |
| `layout::map_core` 10 chars | 15 | 982 | 628 | Four `Vec<char>` alphabet copies (lines 66–69) + 3–4 output Strings |
| `translit` typical `ghbdtn` | 30 | 1,548 | 928 | `Vec<Vec<String>>` layers 0..n plus prefix Strings |
| `translit` `shch`×6 / `c`×24 / `y`×24 | 3,756 / 5,437 / 3,795 | 148,044 / 251,304 / 199,812 | 50,884 / 74,692 / 70,858 | Deep `layers[pos].clone()` and per-candidate `String` |
| `score::analyze` unknown EN `ghbdtn` | 6 | 108 | 48 | `collapse_runs` for min_run 3 and 2 (each `Vec<char>` + `String`) |
| `score::analyze` known RU `привет` | 0 | 0 | 0 | Fast path |

No O(n²) or unbounded allocation appears in the engine for legal inputs: all bounds
are enforced (token ≤33 chars, transliteration ≤24 chars, context ≤160 chars in
`auto_edit`, practice 120, Npp 240 bytes). The heaviest avoidable allocations are the
transliteration DP and per-chunk/context String creation; `map_core`'s alphabet Vecs
are the easiest zero-risk win.

---

## 5. Static and empirical memory accounting

### 5.1 Embedded tables and binary sections

| Item | Bytes | Notes |
| --- | ---: | --- |
| `en.lex` | 414,377 | 46,041 entries (8-byte sorted FNV-1a hash + 1-byte quantized log prob + 8-byte header); 389,271 gzip-9 |
| `ru.lex` | 706,877 | 78,541 entries; 651,444 gzip-9 |
| `en.tri` | 19,688 | 27³ quantized trigram table; 15,746 gzip-9 |
| `ru.tri` | 39,309 | 34³ quantized trigram table; 26,023 gzip-9 |
| **Total tables** | **1,180,251** (1.126 MiB) | 1,082,484 gzip-9 (only 8.3% compression; ~1.08 MB uncompressed ZIP-member impact) |

Windows-target release LTO object compiled from the frozen source for
`x86_64-pc-windows-msvc` (compiled on Linux with cargo; a runnable exe could not be
linked because MSVC import libraries/`mt.exe` are unavailable here):

| Section | Bytes | Notes |
| --- | ---: | --- |
| `.rdata` | 1,244,224 | Contains four table sections of exactly 414,377 / 706,877 / 19,688 / 39,309 bytes; remaining `.rdata` constants/strings = 63,973 bytes |
| `.text` | 334,401 | Rust + windows-rs + `lng-core` code after LTO |
| `.data` / `.tls$` / `.bss` | 561 / 469 / 433 | |
| `.xdata` / `.pdata` | 24,424 / 9,840 | unwind metadata |
| `.debug$S` / `.debug$T` in object | 577,152 / 75,272 | object debug info; not part of the packaged archive (only `.exe`/`.dll` are zipped) |

The v8.1 baseline tables in `src/correction/eng.bin` + `rus.bin` (2,461 + 4,913 =
7,374 bytes) and their duplicates in `crates/lng-core/src/eng.bin` + `rus.bin` are
**not present** in the production LTO object (verified by byte search). They remain
only for the v81 baseline module / `lng-eval --engine v81` and as dead legacy files
under `src/correction/` (not compiled by `src/correction.rs`). `lng-eval` itself
includes both engine tables in its Linux ELF (1,643,240 bytes) but is never packaged.

### 5.2 Backdrop/render memory at typical pill sizes

`backdrop.rs`: `MAX_CELLS = 262_144` (1 MiB at BGRA 4 bytes/cell);
`grid(w,h)` chooses the smallest integer `cell` with
`ceil(w/cell)·ceil(h/cell) ≤ MAX_CELLS`. A typical 3-segment pill is approximated
here as 3 labels of ~15 logical px text at 12 px font, `pad_x=10`, `gap=6`,
`inset=3`, `body_h=32`, `shadow_pad=16` logical px, yielding window
`155×64` logical px at 96 DPI before DPI rounding. (Exact DirectWrite widths vary;
higher DPI scales dimensions.)

| DPI | Window (px) | Grid | Backdrop map | Window DIB | Supersample scratch | Glyph coverage | Steady buffers | Capture peak (+transient map DIB) |
| ---: | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 96 (100%) | 155×64 | 155×64, cell 1 | 38.8 KiB | 38.8 KiB | 155.0 KiB (factor 2) | 15.4 KiB | **247.9 KiB** | 286.6 KiB |
| 120 (125%) | 194×80 | 194×80, cell 1 | 60.6 KiB | 60.6 KiB | 242.5 KiB (factor 2) | 24.1 KiB | **387.8 KiB** | 448.4 KiB |
| 144 (150%) | 232×96 | 232×96, cell 1 | 87.0 KiB | 87.0 KiB | 348.0 KiB (factor 2) | 34.5 KiB | **556.5 KiB** | 643.5 KiB |
| 192 (200%) | 310×128 | 310×128, cell 1 | 155.0 KiB | 155.0 KiB | 0 (factor 1) | 15.4 KiB | **325.4 KiB** | 480.4 KiB |
| 240 (250%) | 388×160 | 388×160, cell 1 | 242.5 KiB | 242.5 KiB | 0 (factor 1) | 24.1 KiB | **509.1 KiB** | 751.6 KiB |
| 480 (500%) | 775×320 | 775×320, cell 1 | 968.8 KiB | 968.8 KiB | 0 (factor 1) | 96.1 KiB | **2,033.6 KiB** | 3,002.3 KiB |

- `MAX_CELLS` hard cap: map `Vec<[u8;4]>` ≤ **1,048,576 bytes**; during `read_map`
  the temporary `CreateDIBSection` is the same size (≤1 MiB) and the copied `Vec`
  becomes the retained map, so peak during a capture is roughly retained buffers +
  ≤1 MiB. `region()` limits capture rectangles to 8..=2048 × 8..=384 px; a 2048×384
  window DIB is 3 MiB and `grid()` switches to cell 2 (1024×192 → 768 KiB map).
- Scratch buffer is capped at 512 KiB by `sample_factor` (`body_h <= 48 &&
  w*h <= 32768` → factor 2); `hide_now` sets `samples = Vec::new()` and drops the DIB,
  backdrop frame and large glyph buffer.
- v8.1 backdrop map was 7.8–29 KB (coarse 2× downsampled grid). v9's 1:1 physical
  grid adds roughly **+31 KiB at 100% DPI to +214 KiB at 250% DPI** retained while
  the pill is visible, and up to +1 MiB in the cap case. All of it is freed on TTL
  expiry, invalidation, hide, or presenter drop.

### 5.3 v8.1 vs v9 expected memory delta

Baseline from `v81-evidence/RESULTS.md`: isolated private-desktop smoke test used
**4,182,016 private resident bytes** after a widget test (single measurement, not a
sustained session). There is no recorded v8.1 `.exe` size or sustained v9 Windows
measurement in the repository; no Windows number is claimed here.

Expected v9 changes relative to v8.1:

| Component | Expected delta | Caveat |
| --- | --- | --- |
| Embedded language tables | **+1,180,251 B** in `.rdata` (image); legacy 7,374 B v8.1 profiles no longer linked (−7,374 B) | Read-only PE image pages are file-backed; they may appear in `WorkingSet64` as touched pages while contributing little/less to `PrivateMemorySize64`. Must be measured on Windows. |
| Typical backdrop frame (visible pill, 100–250% DPI) | **+39–243 KiB** retained map (cap 1 MiB) | Dropped on TTL expiry/invalidate/hide; live fallback holds none. |
| Window DIB (`w×h×4`) | **+39–243 KiB** at 100–250% DPI (up to 3 MiB at region max) | Allocated lazily on show; freed in `hide_now`. |
| Supersample scratch | 0–348 KiB at 96–150% typical; cap 512 KiB | Only factor 2; freed on hide. Existed in v8.1 as well. |
| Glyph coverage | ~15–35 KiB typical (≤96 KiB at 500%) | Retained while hidden if capacity ≤64 KiB; rebuilt only on layout/font change. |
| Steady rendering buffers while visible | **~0.25–0.56 MiB** at 96–150% DPI, ~0.32–0.51 MiB at 200–250%, ~2.0 MiB at 500% DPI | All freed except small glyph buffer after hide. |
| Event queue / session state | VecDeque bounded at 128 entries; session prior is 4 bytes (`f32`) | No typed text retained. |

Because the 1.18 MB table blob is image data and the backdrop buffers are transient,
the actual `PrivateMemorySize64` delta could be much smaller than the sum; only a
Windows measurement (plan in §9) can quantify it honestly.

---

## 6. Windows-side code audit (static, read-only)

### 6.1 Timers, idle behavior and wakeups

| Timer / wake source | Where | Behavior | Idle cost / verdict |
| --- | --- | --- | --- |
| Tray `TIMER_ANIM` (16 ms) | `tray.rs:48`, `present.rs::sync_anim_timer` (1638), `on_anim_frame` (227) | Armed only when `animate && on_screen && !settled(now)`; `on_anim_frame` calls `redraw` then `sync_timer`, which calls `KillTimer` as soon as `settled()` (hover/press/opacity/rise/capsule/win_x/win_y all arrived) or when hidden. `hide_now` and `Presenter::drop` also stop it. | No wakeups while settled; one final tick recomposes/kills timer. During motion, 60 Hz UI ticks by design. |
| Pill `TIMER_BACKDROP` (one-shot TTL) | `present.rs:78`, `sync_backdrop_timer` (1661), `on_backdrop_tick` (332) | Armed on the pill HWND only when `on_screen && backdrop.next_deadline().is_some()`, delay = 480 ms − age (`backdrop_timer_ms` clamps ≥1). `on_backdrop_tick` calls `kill_backdrop_timer()` first, expires the frame, recomposes live material once, then `sync_backdrop_timer` sees `None` and does not re-arm. `hide_now`, `sync_anim_timer`-stopped hide path, `on_backdrop_dirty` and `Presenter::drop` kill it. | One wakeup per captured frame (≤480 ms after capture), never periodic in live fallback; no timer after expiry. |
| Pill `TIMER_DRAG` (16 ms) | `present.rs:77`, `on_primary_click` (2461), `poll_drag` | Only during an active local drag, capped at `DRAG_CUTOFF_MS = 12_000`; killed in `release_local_capture`. | Zero at rest; 60 Hz only while dragging. |
| Tray `TIMER_HIDE` (one-shot 80 ms) | `focus_track.rs::arm_hide` (738), `on_hide_timer` (279) | One-shot delay; `on_hide_timer` kills it; `kill_hide_timer` on reveal/shutdown. | Transient only. |
| Tray `TIMER_LAYOUT` (24 ms) | `switch_layout.rs::start_watching` (237) | Periodic `SAMPLE_MS = 24` while a text field is authorized (`newly_authorized → start_watching`), stopped via `stop_watching` in `drop_witness`/shutdown. Same design existed in v8.1. | ~42 Hz while a text field has focus (can continue while the pill is hidden until the witness drops); zero when no text focus. Pre-existing, not a v9 regression; measure idle CPU with/without text focus. |
| UIA worker thread | `focus_track.rs::spawn_uia`/`uia_thread` (1313/1346) | Blocking `GetMessageW` loop; work arrives via `PostThreadMessageW(UIA_WAKE / UIA_CORRECT)`. | No polling at rest. `auto_edit::apply` sleeps only when a Space/Pause correction request is processed. |
| WinEvent hooks | `focus_track.rs::install_hooks` (1064) | Out-of-context hooks, 5 hook handles (`foreground`, `invoked`, `destroy..locationchange`, `scrollingstart..end`, `content scrolled`). | Event-driven. v9 adds two scroll-related hook ranges; see §6.3. |

**ULW suppression / draw cadence:** with `TIMER_ANIM` active, `on_anim_frame` does
call `draw_once` every 16 ms. `draw_once` (`present.rs:1428`) recomposes only if
`!steady || last_frame != Some((cap,motion))` or glyph/DIB dimensions changed;
otherwise it reuses the cached DIB. It tracks `self.submitted` with
origin/size/`surface_hash` and hit digest: if `same_submission` holds, it skips
`layered_update` and only updates hit-testing (`publish_hit`) when the hit digest
changed. So animation frames that produce identical pixels/origin are not re-uploaded,
and there are no calls at all once settled because the timer is killed. (This is
code-path verification; actual tick counts/CPU need a Windows run.)

### 6.2 Backdrop grid, handles and per-frame costs

- **`grid` / `MAX_CELLS`** (`backdrop.rs:97`): hard cap 262,144 cells = 1 MiB BGRA;
  cell size grows only for very large windows (e.g. `grid(2048,384)` → 1024×192,
  cell 2). Typical pills at 100–250% DPI use cell 1 and 39–243 KiB (table §5.2).
- **`read_map` handles** (`backdrop.rs:559`): per capture creates one
  `CreateDIBSection` (≤1 MiB) and one `CreateCompatibleDC`, selects the DIB,
  BitBlt (1:1 `SRCCOPY`) or StretchBlt (HALFTONE, cell>1), `GdiFlush`, copies cells
  into a `Vec<[u8;4]>` (the retained `Frame.colors`), computes stats, restores the
  previous object, deletes the DC and DIB. All early-return paths after DIB creation
  delete the DC/DIB; `sample_uncovered` (`backdrop.rs:367`) always `ReleaseDC`s the
  screen DC after `read_map`; `Frame` drop frees the map Vec on expire/invalidate/
  clear/hide. No leak found.
- **`create_dib` / `Dib`** (`present.rs:2166`, `Dib::drop` 984): `Dib` owns its
  `HBITMAP` and deletes it in `Drop` (and explicitly when `bits` is null);
  `hide_now` sets `self.dib = None`; resizing replaces and drops the old DIB.
- **`ensure_glyphs`** (`present.rs:1542`): caches shared D2D/WIC factories and
  `IDWriteTextFormat` on `Presenter`; per rasterization creates a WIC bitmap,
  WIC render target and brush, which are local COM wrappers dropped before return;
  the glyph coverage `Vec<u8>` is reused and only truncated/freed when layout
  changes or (in `hide_now`) when capacity exceeds 65,536 bytes
  (`self.glyphs.capacity() > 65536`). No static handle leak found.
- **`layered_update`** (`present.rs:2195`): per actual submitted frame creates a
  screen DC + compatible memory DC, selects the DIB, calls `UpdateLayeredWindow`
  (full-window upload, `ULW_ALPHA`), restores the old object, deletes the memory DC
  and releases the screen DC; every early return releases the screen DC. No leak
  found. Upload frequency is reduced by the `submitted` gate above.
- **Per-frame compose cost** (`present.rs::compose` 1576, `glass.rs::Lens::draw`
  247): software pixel loop with bilinear backdrop sampling (`Frame::sample`),
  several `exp`/`sqrt`/`powi` calls (`bell`, rim, capsule shine) per pixel, plus
  `hash_bytes` over the full window DIB per compose. With `sample_factor == 2`,
  ≤32,768 window pixels become up to 131,072 sampled pixels per frame; otherwise
  one evaluation per window pixel. v8.1's synthetic 120-DPI render proof reported
  compose median 2.424 ms / p95 2.781 ms over 1,000 frames excluding OS presentation
  (`v81-evidence/RESULTS.md`); v9 adds adaptive/retention terms and a 1:1 map but
  was not measured here. Re-run the render proof and measure capture/compose on
  Windows.
- **`frame_stats`** (`backdrop.rs:116`): two full-grid passes (mean luma, then
  adjacent-cell luma differences) using f32 math. `read_map` computes it for every
  new frame/strip and `Frame::extend` recomputes it over the **entire** map whenever
  a leading strip is captured. At 256k cells this is ~0.5–1.5 ms of UI-thread work
  per extension (estimate; measure on Windows), and it happens during continuous
  pill motion (typing/caret movement). Making stats lazy/incremental or subsampling
  for large maps would remove this from the motion path.
- **`Frame::sample`** (`backdrop.rs:521`): bilinear interpolation + logical-distance
  fade; no allocation, bounded to 4 cells.

### 6.3 `focus_track` scroll invalidation and queue

- v9 adds `EVENT_SYSTEM_SCROLLINGSTART..END` and `EVENT_OBJECT_CONTENTSCROLLED`
  hooks (`is_scroll_invalidation` 1058, `install_hooks` 1064), all unhooked in
  `remove_hooks` (1106). `hook_proc` (1124) checks `STOPPED`, own-window pointers,
  `is_our_window` (pointer compares, no allocation); for scroll events it compares
  against `FOCUS_HWND`/`target_hwnd`/`ancestor_root` (GetAncestor) and sets
  `queue.invalidate_backdrop = true`, `queue.wake = true`, then `post_wake()`.
- **No heap allocation on the hook path**: `EVENTS` is a `Mutex<EventQueue>` with
  `VecDeque<Queued>` capped at `QUEUE_CAP = 128` (pop_front when full);
  `QueueKind`/`Moved` are `Copy`; `WITNESS` is a `Mutex<Option<Witness>>`.
  First enqueue may allocate the deque buffer; steady state reuses it. `moved` is a
  single `Option<Moved>` slot (coalesces location changes).
- **Foreground/scroll invalidation path**: `on_wake` drains the queue and calls
  `present::invalidate_backdrop()` (coalesced through `BACKDROP_DIRTY_POSTED` +
  `WM_APP_BACKDROP_DIRTY`). `on_backdrop_dirty` only calls `redraw` when
  `backdrop.invalidate()` actually dropped a frame (`had`), so after the first
  scroll invalidation transitions to live material, further scroll events cost only
  the flag/message until a new frame exists. While the pill is visible, a new
  stationary frame cannot be captured (`sample_uncovered` rejects any rect
  overlapping the visible pill), so scrolling cannot trigger repeated captures.
- **Minor inefficiency:** `post_wake()` posts `WM_APP_WAKE` for every queued event
  without checking the existing `queue.wake` flag (the field is set but only cleared
  in `on_wake`). A fast scroll/location burst posts N messages where one would do.
  Cheap to coalesce in the hook under the existing mutex/atomic.
- `QUEUE_CAP` bounds memory; oldest events are dropped on overflow.

### 6.4 `auto_edit` hook and UIA work

- **Low-level keyboard hook `on_key`** (`auto_edit.rs:158`): runs for every system
  key event. No heap allocation: `HOOK`, `LENGTH`, `MODS` are thread-local `Cell`s
  and `SERIAL` is an atomic. `bump_serial` uses a CAS loop (v8.1 used
  `fetch_add`); `LENGTH.take()` and the match arm update the run count (1..=33 on
  Space, Pause/Break manual request with no modifiers). `queue()` runs only on
  Space/Pause: `GetForegroundWindow`, `foreground_input`, `GetKeyboardLayout`,
  `PENDING.try_lock` (non-blocking), `Instant::now`, `PostThreadMessageW`.
  Manual Pause additionally reads the AutoCorrect registry preference
  (`glass::preference(AUTO)`, `RegGetValueW`) — once per Pause press only.
- **New v9 per-keydown cost:** every keydown evaluates `current_mods()` →
  `async_mods()` (`auto_edit.rs:99–117`), which performs up to **11
  `GetAsyncKeyState` calls** (Ctrl/L/R, Alt/L/R, Shift/L/R, Win/L/R) to determine
  whether a combination is held, before the match that decides whether to count the
  key. v8.1's `on_key` did not query async key state on each keydown. These are
  cheap user-mode calls, not allocations, but this runs inside the low-level hook
  on every keystroke system-wide. Consider restricting async sampling to Space/
  Pause (and falling back to tracked `MODS` otherwise), or checking only when the
  tracked modifier mask is zero; measure hook callback duration on Windows first.
- **Injected-event filter:** `LNG_INPUT` + `LLKHF_INJECTED` events pass straight
  through (prevents recursion when `SendInput` replaces text).
- **UIA retry sleeps** (`apply` 409, `RETRY_MS = [4, 12, 24]`): `apply` runs on the
  UIA worker thread (message loop `message_loop` 1364). For each request it sleeps
  4 ms, then retries up to two more times (12 ms, 24 ms; total 40 ms worst case) only
  when `attempt` returns `None` (incomplete UIA state). While sleeping, the worker
  cannot service queued `UIA_WAKE` classification jobs; the 80 ms hide timer is
  longer than 40 ms, but this synchronous wait is still a responsiveness risk on
  slow providers (not a CPU bug). A message/one-shot-timer retry state machine or
  `PostMessageW`-scheduled retry would remove the stall. No leak: all UIA/COM
  objects use RAII and `read_at` makes at most two `GetText(200)` reads (one for
  verification) per attempt.
- `observe()` runs after every attempted word (accepted or not), locking
  `SESSION` and re-running `analyze_context` (~15 µs CPU / 46 allocs with 160-char
  context). Accepted replacements also build `batch(out)` (`Vec<INPUT>`, capacity
  `2 + out.len()*4`; over-allocates for Cyrillic since byte length > UTF-16 units,
  minor) and `replace_edit` allocates one UTF-16 `Vec<u16>`. `class()` allocates
  lowercase `String`s per `apply`.

---

## 7. Ranked bottlenecks and risks

| Rank | Finding | Impact | Evidence | Confidence |
| ---: | --- | --- | --- | --- |
| 1 | `translit::is_russian_transliteration` DP deep-clones Strings; 24-char adversarial tokens take 272–379 µs CPU and 3.7k–5.4k allocations (up to 263 KB churn) | Sub-millisecond latency spike and heap churn on the UIA worker for 24-char ToRu tokens; worst relative outlier in the engine | §4.1 probe | High (measured) |
| 2 | Context analysis + duplicate analysis in `Session::observe`: 12.6 + 15.0 µs and ~45+46 allocs per 160-char word; worst context 143 µs | Largest share of typical CPU (combined decision+observe 21.4 µs/row on 88k dev; ~59% of decision at 160 chars) and heap churn; bounded by 160/240-char limits | §3.3, §4.2, §4.3 | High (measured) |
| 3 | Windows render/memory growth not measured on Windows: 1:1 backdrop map (39–243 KiB typical, 1 MiB cap), window DIB, up to 512 KiB scratch, 2.4 ms-class compose baseline, eager `frame_stats` on every strip extension | Possible working-set growth and frame drops during rapid motion/at high DPI; idle timers verified code-side | §5, §6.2, v8.1 baseline | Medium (static/estimate; needs Windows run) |
| 4 | `layout::map_core` rebuilds four `Vec<char>` alphabets per call (15 allocs / 1.56 µs for 10 chars); called per punctuation candidate and context chunk | ~28% of empty-context decision cost; avoidable allocation; easy fix | §3.3, §4.3 | High (measured) |
| 5 | UIA worker blocks in 4/12/24 ms sleeps during retry; `on_key` makes 11 `GetAsyncKeyState` calls per keydown; `post_wake` doesn't coalesce posts | Responsiveness/latency risk on slow providers; extra syscalls on every keystroke in the low-level hook; message burst during scroll | §6.3, §6.4 | Medium (static; measure on Windows) |
| 6 | Pre-existing 24 ms `TIMER_LAYOUT` poll while a text field has focus; `draw_once`/`compose`/hash cost during animations | Background wakeups while editing; CPU during touch typing/motion; not a v9 regression but relevant to idle audit | §6.1, §6.2 | High for code path, Windows CPU unknown |
| 7 | Package/image growth: +1.18 MB tables (≈+1.08 MB compressed zip); legacy `src/correction/*` dead files remain in repo | Larger download and image working set; no runtime parse cost; no shipped tools | §5.1, §10 | High (measured/verified) |

No memory leaks, unbounded queues, or periodic idle timers were found in the v9
code paths audited.

---

## 8. Recommendations (file/function, effort, expected benefit)

| # | Recommendation | Effort | Expected benefit |
| ---: | --- | --- | --- |
| 1 | **`crates/lng-core/src/translit.rs::is_russian_transliteration`**: replace `Vec<Vec<String>>` with allocation-light layered DP. Store candidates as compact parent-index nodes (or fixed `[u8; 48]`/`[char; 24]` inline buffers in reused `Vec`s) instead of deep-cloning Strings; avoid `layers[pos].clone()`; optionally cap/dedupe states more tightly. Keep the same acceptance threshold and all existing tests. | Small–medium (0.5–1 day + tests) | Worst-case 24-char token from 272–379 µs / 5.4k allocs toward tens of µs / tens of allocs; removes the only 100 µs-class engine spike. Typical 2.9 µs words stay the same or improve. |
| 2 | **`crates/lng-core/src/layout.rs::map_core` / `map_char`**: replace per-call `Vec<char>` alphabet collections (`from_lo`, `from_up`, `to_lo`, `to_up`) with static tables/`match`/ASCII lookup. `map_char` can use the same table. | Small (~1 hour) | 15 → ~0 allocations per mapping; 1.56 µs → ~0.05–0.15 µs per 10-char word; ~1–1.5 µs off every empty-context correction (≈20–25%) and less churn for punctuation candidates. |
| 3 | **`crates/lng-core/src/context.rs` + `engine.rs::Session::observe`**: parse context from the tail and only process the last 12 words; avoid `Vec<(usize,char)>` in `last_sentence_boundary` and per-chunk `to_lowercase`/mapped `String` allocations; reuse stack/scratch buffers for words. In `observe`, reuse the `ContextInfo` already computed for the decision plus the new word's evidence rather than re-running `analyze_context` over the whole context (or at least bound reuse when context is unchanged). | Medium (1–2 days + equivalence tests) | 160-char context: 45–85 allocs → ~10–25; `analyze_context` 12.6 µs → ~5–8 µs; combined decision+observe 21.4 µs/row → ~12–15 µs/row; worst "working dots" 143 µs drops sharply. No behavior change if final scoring inputs match. |
| 4 | **Windows frame stats**: `src/backdrop.rs::read_map`/`Frame::extend` — compute `FrameStats` lazily once per compose (mark dirty on extend) or incrementally/subsampled for large grids instead of two full passes on every strip extension. | Small (few hours + unit tests + Windows timing) | Removes O(cells) UI-thread work from each motion/extend frame (potentially 0.1–1 ms at 150–500% DPI); zero idle impact. Measure first with Windows timing. |
| 5 | **UIA retry and wakeup responsiveness**: `src/auto_edit.rs::apply` — replace synchronous 4/12/24 ms sleeps with queued one-shot retries (e.g. timer/posted message carrying serial/attempt) so the UIA worker continues servicing focus classification; `src/focus_track.rs::post_wake` — coalesce `WM_APP_WAKE` using `queue.wake` (or an atomic swap) before `PostMessageW`. | Medium (retry state machine) / Small (coalesce) | Removes up to 40 ms worker stall under slow UIA providers and reduces message burst during scroll; no engine behavior change. |
| 6 | **Keyboard hook micro-cost**: `src/auto_edit.rs::on_key`/`async_mods` — avoid 11 `GetAsyncKeyState` calls on every keydown; sample async modifiers only for Space/Pause or when tracked `MODS` is zero, and rely on hook-tracked modifier state otherwise. Validate modifier edge cases on Windows. | Small (~1 hour + Windows tests) | Lower per-keystroke cost inside the global low-level hook; keeps hook callback short. |
| 7 | **Release/cleanup**: exclude/remove dead `src/correction/{profiles.rs,eng.bin,rus.bin}` (and note unused duplicate baseline tables in docs), keep `lng-eval`/tools out of the archive as today, record Windows exe/zip sizes and table section sizes in `docs/release/v9.0-release-candidate.md`. | Small | Avoids confusion; 7 KB (negligible) repo cleanup; release artifact transparency. |
| 8 | **Windows measurement campaign** (§9): add a small timing script/test plan for private working set, GDI/USER handles, idle CPU with/without text focus, compose/capture time, end-to-end hook→replacement latency across 100–250% DPI. | Small–medium (needs Windows host/CI interactive) | Replaces estimates with facts before v9 release notes; verifies no regressions in memory/handles. |

Optional robustness: add a unit test in `crates/lng-core/src/kazakh.rs` asserting
`KAZAKH_WORDS` is sorted and duplicate-free (the `PROTECTED` list already has one),
protecting the `binary_search` invariant.

---

## 9. What cannot be verified on Linux, and Windows measurement plan

The following require a real Windows x64 host; **none were measured in this audit**:

- Private working set / `PrivateMemorySize64`, total `WorkingSet64`, peak working
  set, paged/non-paged pool, committed/virtual memory, private bytes deltas after a
  warm typing session and after hide/expiry.
- Idle CPU and wakeups with no text focus vs. with a text field focused
  (`TIMER_LAYOUT` 24 ms poll), including kernel/user split per thread.
- GDI/USER handle counts and COM object lifetimes over repeated show/hide, capture,
  DPI changes and corrections (static audit found no leaks, but counts must confirm).
- Screen capture time (`BitBlt`/`StretchBlt` into DIB) at 100–250%+ DPI, per-frame
  `compose`/`hash_bytes` time, actual `UpdateLayeredWindow` call frequency, and
  whether `draw_once`/ULW suppression behaves as expected under real message timing.
- End-to-end correction latency from low-level hook/Space to UI Automation read,
  replacement (`EM_REPLACESEL`/`SendInput`), verification and layout switch; UIA
  provider variance across Edit/RichEdit/Chromium/Electron/Qt/Notepad++.
- Native keyboard-hook callback latency (`on_key` including 11 `GetAsyncKeyState`
  calls) and Windows startup time to tray icon ready.
- Final `lng.exe` / `lng_npp.dll` / ZIP sizes and SHA-256, and final Windows test
  counts (the LTO object sizes in §5.1 are not a final linked PE measurement).

### Proposed Windows measurement commands

Run from PowerShell 7 on Windows x64 after `pwsh -File scripts/build.ps1`.

**1. Warm session and process memory (repeat after 0, 100, 500 corrections and
after hiding the pill / waiting >1 s):**

```powershell
$p = Get-Process lng
$p.Refresh()
[pscustomobject]@{
  WorkingSet64          = $p.WorkingSet64
  PeakWorkingSet64      = $p.PeakWorkingSet64
  PrivateMemorySize64   = $p.PrivateMemorySize64
  PagedMemorySize64     = $p.PagedMemorySize64
  VirtualMemorySize64   = $p.VirtualMemorySize64
  Handles               = $p.HandleCount
  Threads               = $p.Threads.Count
} | Format-List

Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "Name='lng'" |
  Select-Object Name, WorkingSet, WorkingSetPrivate, PrivateBytes, VirtualBytes,
    PageFaultsPersec, PercentProcessorTime, IOReadBytesPersec, IOWriteBytesPersec |
  Format-List

# Perf counter sample loop for private working set / private bytes while typing:
Get-Counter -Counter '\Process(lng)\Working Set - Private','\Process(lng)\Private Bytes','\Process(lng)\% Processor Time' `
  -SampleInterval 1 -MaxSamples 30 |
  ForEach-Object { $_.CounterSamples | Select-Object Path, CookedValue }
```

Warm session suggestion: enable Auto-correct, open Notepad/Edit/RichEdit, type
~100–300 words including wrong-layout corrections (`ghbdtn `, `cgfcb,j `, short
words in RU context), wait for animation settle, capture numbers; hide the pill by
leaving the field and wait >480 ms + fade, capture again. Expect the backdrop map,
window DIB and scratch to be released on hide/expiry (steady visible-buffer estimate
table §5.2); compare with the v8.1 baseline 4,182,016 private resident bytes only as
context, not as a like-for-like target.

**2. GDI / USER handle leak check:**

```powershell
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class GuiRes {
  [DllImport("user32.dll")]
  public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);
}
"@
$p = Get-Process lng
"GDI=$([GuiRes]::GetGuiResources($p.Handle, 0))  USER=$([GuiRes]::GetGuiResources($p.Handle, 1))  Handles=$($p.HandleCount)"
```

Run this before and after a loop (e.g. 50–100 show/hide cycles, 30 corrections,
accent/theme switches, move pill between 100% and 150%/200% monitors, trigger
scroll invalidation in Chromium/Notepad++). GDI/USER counts should stay bounded and
return to baseline after hide; a monotonic climb would indicate a handle leak.

**3. Idle CPU and wakeups:**

```powershell
# No text field focused (tray idle):
Get-Counter '\Process(lng)\% Processor Time' -SampleInterval 1 -MaxSamples 20
# Then focus a text editor and repeat to measure the pre-existing 24 ms layout poll:
Get-Counter '\Process(lng)\% Processor Time' -SampleInterval 1 -MaxSamples 20
# Per-thread CPU (identify UI vs lng-uia worker):
Get-CimInstance Win32_PerfFormattedData_PerfProc_Thread -Filter "Name LIKE 'lng/%'" |
  Select-Object Name, PercentProcessorTime, ThreadState, ThreadWaitReason
```

Expected: near-zero CPU/wakeups with no text focus (only tray idle; backdrop timer
must not be recurring in live fallback); measure, don't assume, the focused-editor
poll cost. For wakeup attribution use `powercfg /energy -duration 60` or WPR/WPA
(`wpr -start CPU -filemode`, reproduce, `wpr -stop lng.etl`).

**4. Startup and end-to-end latency:**

- Startup: measure from `Start-Process lng.exe -PassThru` to tray window ready
  (e.g. via ETW/temporary timestamp log) over 20 cold/warm launches; compare with
  v8.1 if an old exe is available. Tables need no startup parse; expect only image
  page-in differences.
- Correction latency: add temporary `QueryPerformanceCounter` instrumentation (or
  ETW) around the Space hook queue timestamp, UIA `read_at`, `correction_context`,
  replacement, and layout switch; run scripted typing across Edit, RichEdit,
  Chromium/Electron, Qt, Notepad++ at 100/125/150/200/250% DPI. Record median/p95;
  separately measure `auto_edit::apply` retry counts/delays.
- Rendering: run the existing `render_proof` composition benchmark on Windows
  (`cargo test --release --bin lng -- --nocapture` or the specific proof test) and
  add timing around `backdrop::read_map` (capture) and `present::layered_update`
  (ULW) plus hit/miss counters for `same_submission`; test at 100–250% DPI with a
  3-label pill and a wide multi-layout pill to exercise the grid cap.

**5. Package size and hashes:**

```powershell
Get-Item target/release/lng.exe, target/release/examples/lng_npp.dll, target/dist/LNG-v9.0-Windows-x64.zip |
  Select-Object Name, Length
Get-FileHash -Algorithm SHA256 target/release/lng.exe, target/release/examples/lng_npp.dll, target/dist/LNG-v9.0-Windows-x64.zip
```

Expected table-driven size delta: ~+1.18 MB in the exe (≈+1.08 MB in the ZIP from
tables alone); record actual sizes and hashes in the release checklist.

---

## 10. Packaging / release-surface checks (task 4)

- **Version/freeze state:** at commit `b686302`, root `Cargo.toml` and `Cargo.lock`
  are `9.0.0`; `crates/lng-core` is `9.0.0` with no dependencies. Core source and
  table hashes matched the snapshot measured here.
- **Release profile unchanged:** `[profile.release]` is still `opt-level = "s"`,
  `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true` (identical to
  `8988c3a`).
- **No new runtime dependencies:** `Cargo.lock` contains only `lng`, `lng-core`,
  `windows 0.61.3` (plus transitive `windows-*` and `proc-macro2`/`quote`/`syn`/
  `unicode-ident` for build-time macros). No Python/Node runtime is shipped; tools
  under `tools/` are build/evaluation-only Python 3 stdlib scripts.
- **Production subsystem:** `src/main.rs` line 1 is still
  `#![windows_subsystem = "windows"]`.
- **`lng-eval`/tools not shipped:** `scripts/package.ps1` packages exactly
  `lng.exe`, `plugins/LNG/LNG.dll` (from `examples/lng_npp.rs`), `V9.md`,
  `THIRD-PARTY-NOTICES.txt`, and `SHA256SUMS`, with archive verification and a
  separate `.sha256`. `scripts/build.ps1` builds `-p lng --bin lng --example
  lng_npp`; `lng-eval` is built only by the Linux CI job (`cargo build ... --bin
  lng-eval`) and is not copied into `target/dist`. `examples/lng_npp.rs` includes
  `src/correction.rs` and uses `lng_core` (no `v81` baseline tables).
- **Table size impact:** exact table bytes are embedded once each in the production
  LTO `.rdata` (en.lex, ru.lex, en.tri, ru.tri); total 1,180,251 bytes; gzip-9
  1,082,484 bytes; old v8.1 profile blobs are absent from the production object.
  Legacy files `src/correction/profiles.rs`, `eng.bin`, `rus.bin` remain in git but
  are unreferenced by the root crate and not packaged (can be cleaned up later).
- **Not verified here:** Windows build/package output size and hashes, CI run, and
  archive contents on Windows (use the commands in §9 and `scripts/package.ps1`).
