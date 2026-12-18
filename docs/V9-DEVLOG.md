# LNG v9 development log

Last updated: 2026-12-18 (work in progress; update at each milestone and before release).

## Current iteration and status

- Branch: `feature/lng-v9-intelligent-correction`, based on `8988c3a` (`Merge LNG 8.1 for Windows x64 (#1)`).
- Worktree state: shared work on 2026-12-18. Checkpoint `3832b1e` is on `feature/lng-v9-intelligent-correction` with draft PR #2; follow-up commits add the frozen engine/data, version bump to `9.0.0`, final docs and release-candidate verification. Git references are tracked at the end of this file.
- Goal: LNG 9.0 Windows x64 release candidate with a portable EN/RU correction engine (`crates/lng-core`), automatic correction improvements (short words, bounded context, curated informal vocabulary, repeated-letter handling, punctuation keys, preservation guards), a manual Pause/Break check, freshness-bounded glass refraction, focus/positioning hardening, evaluation tooling, Linux core CI and Windows packaging.
- Release-candidate state: engine and tables are frozen; root `Cargo.toml`/`Cargo.lock` are `9.0.0`; frozen dev/sealed evaluation outputs and consolidated `docs/benchmarks/evaluation.md` are committed under `docs/benchmarks/`; Windows and Linux CI are green and the `LNG-v9.0-Windows-x64.zip` artifact/checksums are verified for commit `b686302`; performance audit `docs/benchmarks/performance.md` is committed; interactive Windows verification, independent review, release tag and final release notes remain pending. `V9.md` exists; `scripts/package.ps1` selects `V9.md` for 9.x and keeps `V81.md` for 8.1.

## Baseline measurements (LNG 8.1)

Recorded for the frozen 88,000-row development benchmark (48,000 wrong-layout targets, 40,000 valid words):

| Metric | v8.1 baseline |
| --- | --- |
| Overall recall | 43.13% |
| Precision | 99.36% |
| False-positive rate | 0% |
| Per-length recall, lengths 1 / 2 / 3 / 4 / 5 / 6-10 / 11+ | 0% / 0% / 0% / 46.20% / 81.93% / 84.17% / 86.40% |
| Original development corpus (`tests/corpus.txt`) | 331 / 427 recovered (77.5%), 0 rewrites of correct input |

Additional verified v8.1 baseline from `docs/benchmarks/v81-special-dev.txt` (special dev suite, 12,987 rows: 4,474 targets, 8,513 valid): recall 49.78%, precision 99.15%, FP rate 0.094% (8 false positives, 11 wrong rewrites). v8.1 Windows release evidence: 71 release tests passed, interactive host matrix in `v81-evidence/RESULTS.md`.

## Measurements: v8.1 vs v9.0 candidate

Final v9 dev and sealed numbers below are copied from the frozen-engine evaluation outputs in `docs/benchmarks/` (`v9-dev-*.txt`, `final-sealed-*.txt`); the consolidated report is `docs/benchmarks/evaluation.md` with methodology in `docs/benchmarks/methodology.md`. "Sequential" is the evaluator's shared-session default; "fresh" resets the context session for every row.

| Suite / metric | v8.1 baseline | v9.0 candidate (sequential) | v9.0 candidate (fresh session) |
| --- | --- | --- | --- |
| Main dev `eval_dev.tsv` (88,000 rows: 48,000 targets, 40,000 valid) | 42.69% / 99.36% / 0.000% (`docs/benchmarks/methodology.md`) | **99.88% / 99.92% / 0.000%** (22 missed, 38 wrong, 0 FP) | **97.34% / 99.92% / 0.000%** (1,239 missed, 37 wrong, 0 FP) |
| Main sealed `eval_sealed.tsv` (88,000 rows) | not evaluated for v8.1 | **99.86% / 99.91% / 0.005%** (28 missed, 39 wrong, 2 FP) | **97.21% / 99.91% / 0.005%** (1,301 missed, 38 wrong, 2 FP) |
| Special dev `special_dev.tsv` (fixed 12,601 rows: 4,331 targets, 8,270 valid) | 48.72% / 99.39% / 0.024% (`v81-special-dev.txt`) | **99.84% / 99.86% / 0.000%** (1 missed, 6 wrong, 0 FP) | **98.68% / 99.86% / 0.000%** (51 missed, 6 wrong, 0 FP) |
| Special sealed `special_sealed.tsv` (12,461 rows: 4,292 targets, 8,169 valid) | not evaluated for v8.1 | **99.72% / 99.67% / 0.073%** (4 missed, 8 wrong, 6 FP) | **98.37% / 99.67% / 0.073%** (62 missed, 8 wrong, 6 FP) |
| Informal dev `informal_dev.tsv` (4,425 rows: 2,207 targets, 2,218 valid) | 53.15% / 99.32% / 0.000% (`docs/benchmarks/informal.md`) | **99.37% / 99.77% / 0.000%** (9 missed, 5 wrong, 0 FP) | **96.69% / 99.81% / 0.000%** (69 missed, 4 wrong, 0 FP) |
| Informal sealed `informal_sealed.tsv` (4,498 rows: 2,227 targets, 2,271 valid) | not evaluated for v8.1 | **99.42% / 99.82% / 0.000%** (9 missed, 4 wrong, 0 FP) | **97.04% / 99.82% / 0.000%** (62 missed, 4 wrong, 0 FP) |
| Original corpus (`tests/corpus.txt`) | 331 / 427 (77.5%), 0 rewrites | Windows test gate (`total == 427`, `hits >= 420`, 0 rewrites) passed in CI run `50389346930` | n/a |
| 88k-row dev per-length recall (1/2/3/4/5/6-10/11+) | 0 / 0 / 0 / 46.20 / 81.93 / 84.17 / 86.40% (original baseline capture) | 99.97 / 99.96 / 99.93 / 99.70 / 99.95 / 99.85 / 99.73% | 78.10 / 94.24 / 99.78 / 99.64 / 99.92 / 99.85 / 99.73% |
| Windows release tests | 71 passed (v8.1) | 129 passed (CI run `50389346930`) | n/a |
| Linux `lng-core` release tests | n/a (crate did not exist) | 32 passed locally and in Linux CI (run `50389346930`) | n/a |
| Windows package and SHA-256 | archived in GitHub Releases | `LNG-v9.0-Windows-x64.zip`, 2,560,505 bytes, SHA-256 `269a3d4504d823ad424221efbebf317749fbc8d70e3473fa3b47ace954f5851b` (verified from CI artifact) | n/a |

Unit counts, per-category/length/flag breakdowns, error samples and dataset hashes are in the referenced `docs/benchmarks/` files.

## Release-candidate CI and artifact verification (commit `b686302`)

- Workflow run: https://github.com/sshdw/lng/actions/runs/50389346930 (pull_request trigger on draft PR #2).
- Jobs: `linux-core` success (32 core tests passed, `lng-eval` built); `windows-x64` success (129 release tests passed, 32 core tests passed, package verification passed, artifact uploaded).
- Downloaded artifact (verified locally): `LNG-v9.0-Windows-x64.zip`, 2,560,505 bytes, SHA-256 `269a3d4504d823ad424221efbebf317749fbc8d70e3473fa3b47ace954f5851b`; `.sha256` matches.
- Archive contents (5 files, all verified against internal `SHA256SUMS`): `lng.exe` (1,644,544 bytes, `34845cd87031311515e14bab517aaf3b807cfbf27f09d24d7cbc8ecc826dc0ad`), `plugins/LNG/LNG.dll` (1,360,896 bytes, `30b68161898c7443dcfe6b0e211636d82d8b1c919474f0422d125ce23121f412`), `V9.md` (10,334 bytes, `4d404353d476e7530240b228ec5f18a41d07662ef335aeabbb583ee2fdad4187`), `THIRD-PARTY-NOTICES.txt` (6,409 bytes, `6181bc9f8a6424752ac1490f0282dde54735e5ffe9adc5abc2b470c7ac632561`), `SHA256SUMS`.
- Packaged `V9.md` and `THIRD-PARTY-NOTICES.txt` match the repository copies byte-for-byte. GitHub uploaded-artifact zip digest: `fcd01887813c31a5e7f98bb9f9b513b98a83a232c98f9aa7b18e8a027cafbff0`.
- Non-blocking annotation: GitHub warns Node.js 20 is deprecated for the pinned `actions/upload-artifact` v4 action; the job passed. `cargo test --bin lng` does not execute `examples/lng_npp.rs` tests; the plugin is built and packaged.
- `docs/release/v9.0-release-candidate.md` records the full verification values and remaining release gates.

## Research summaries

- `docs/research/external-solutions.md` (Agent A): reviewed LNG 8.1 mechanics and 15+ external tools. Key findings: 8.1 skipped all 1-3 letter words, rejected unknown 4-letter words via a frequent-list gate, rejected punctuation-key words and stretched words inconsistently; Switch Please (MIT, already credited) provided the 8.1 baseline plus context/learned-exception ideas; PolterType/UaSwitch/Kright/ruSwitch/Switcher offered useful MIT-algorithm patterns; GPL/AGPL/MPL/proprietary code and models were rejected. Licence-clean data recommendation: Tatoeba exports plus curated tables; Windows APIs reviewed (UIA text ranges, `EM_REPLACESEL`, `SendInput`, layout switching, optional `ISpellChecker`, IME guard); TSF rejected as high-cost for v9. Dataset decision recorded in the notices: v9 tables use Tatoeba full exports (CC BY 2.0 FR) plus original LNG slang lists; `hermitdave/FrequencyWords` was downloaded for exploratory comparison only and is not present in the embedded tables (confirmed by `tools/build_language_tables.py`).
- `docs/research/focus-pill-review.md` (Agent H): static review of caret tracking, geometry and visibility lifecycle (findings H1-H14). Highest-risk items: mouse-cursor fallback painting at arbitrary pointer positions, virtual child hide/destroy permanently hiding the pill in Chromium/Electron, implausible/stale/offscreen geometry, unchecked arithmetic in placement, stale UIA results, foreign caret events, flapping above/below without hysteresis, ghost pixels after presenter failures, Scintilla read-only fall-through, event timestamp ordering, tray menu overlap, hit-testing coordinate truncation, and browser tab-switch gaps. Pure geometry/evidence tests and validation rules were proposed.
- `docs/research/liquid-glass.md` (Agent G): diagnosis of the v8.1 backdrop cache (failure modes F1-F13: stationary freeze, no retry, self-overlap, hide reversal, coarse 2x-downsampled grid, faded seams, frozen foreign overlays, black/protected pixels, redundant uploads, premultiplied inconsistencies). Recommended "perishable capture" (Plan A): TTL-bound frames, live fallback, scene-epoch invalidation, legal capture rectangles, 1:1 physical-pixel grid up to 1 MiB, premultiplied `over()`, ULW suppression, optical refinements; Plan B rim-only glass deferred; Windows.Graphics.Capture/DWM acrylic/PrintWindow/undocumented blur rejected.
- `docs/benchmarks/v81-special-dev.txt` (Agent F): v8.1 baseline on the independently authored special suite (short/isolated, short/context, punctuation keys, technical preservation, Kazakh, transliteration, unknown recovery, runs, mixed language, rapid typing, capitalization) with per-category and per-length breakdowns.
- `docs/benchmarks/evaluation.md` (Agent F) and `docs/benchmarks/short-word-context-analysis.md` (Agent C): final dev/sealed metrics, per-category/length/flag breakdowns, fresh-session ablation, failure analysis, safe-bundle analysis, limitations and reproducibility; `docs/benchmarks/informal.md` documents the informal suites and baseline.

## Workstreams and responsibilities

| Agent | Responsibility | Status on 2026-12-18 |
| --- | --- | --- |
| A | External solutions, licences, datasets and Windows API research | Complete; report in `docs/research/external-solutions.md` |
| B | Portable `lng-core` engine, scoring/context/transliteration/tables, `lng-eval` | Frozen for RC evaluation; 32 core tests in current worktree; final docs landing in `docs/benchmarks/` |
| C | Short-word/context/punctuation/stretch analysis and future extensions | Findings folded into `lng-core`; deferred ideas listed below |
| D | Curated English/Russian informal vocabulary lists | Complete; `tools/slang_en.txt` and `tools/slang_ru.txt` compiled into lexicons |
| E | Windows integration: `auto_edit`, Pause trigger, practice/plugin, packaging compatibility | In progress; Windows re-verification pending |
| F | Tatoeba splits, evaluation datasets, special/informal benchmarks, baseline capture | Datasets, dev/sealed outputs and consolidated `docs/benchmarks/evaluation.md` complete |
| G | Glass/backdrop research and perishable-frame rendering changes | Implemented in worktree; Windows visual/perf verification pending |
| H | Focus/positioning review and hardening | Most review items implemented; residual items listed below |
| I | Performance and resource measurements | `docs/benchmarks/performance.md` complete for portable core + static Windows audit; native Windows runtime measurement plan pending |
| J | Cross-cutting review, verification integration, PR/release preparation | Independent review `docs/review/independent-review.md` pending; PR #2 draft updated |

Session identifiers are not recorded in this shared worktree; all workstreams operated on the same branch and worktree.

## Changes implemented so far (verify against final commit)

### Portable core and correction engine
- Added workspace member `crates/lng-core` (`9.0.0`, no third-party dependencies) with `layout`, `score`, `tables`, `translit`, `context`, `engine`, `v81` baseline, binary `lng-eval`, and research examples `probe`/`analyze_suffix`. Root package now depends on `lng-core`; `src/correction.rs` re-exports it and keeps Windows physical-layout validation (`0x409`/`0x419` standard layouts only).
- Embedded tables in `crates/lng-core/src/data/`: English 46,041 lexicon entries (45,000 corpus + 1,041 slang), 19,683-byte trigram table; Russian 78,541 entries (75,000 corpus + 3,541 slang), 39,304-byte trigram table. Built from Tatoeba full per-language exports using sentence IDs `% 10 < 8` for training (dev `% 10 == 8`, sealed `% 10 == 9` excluded), with source hashes in `build_stats.txt` and notices.
- Engine features: physical US/RU mapping with punctuation-key candidates and trailing punctuation/case preservation; 64-bit FNV-1a hashed frequency lexicons; smoothed quantized trigram conditional log-probability models; conservative known/unknown decision thresholds including context-dependent 1-3 character words; repeated-letter normalization for scoring that preserves output letters/length (`ghbdtttn` -> `привееет`); bounded context-language estimation over the preceding sentence fragment; a decaying numeric session prior (no text stored); Russian transliteration protection (`privet`, `kak`, `spasibo`, ...); protected identifiers/brands, domain/TLD guard, mixed-case/mixed-script/Kazakh/digit rejection; lexicon + trigram unknown-word fallback. 22 Linux `lng-core` unit tests pass in the current worktree snapshot.
- Preserved 8.1 detector in `crates/lng-core/src/v81.rs` with `profiles_v81.rs`, `eng.bin`, `rus.bin` for baseline evaluation only.

### Automatic correction and Windows integration
- `auto_edit.rs`: automatic Space check now accepts 1-33 typed key positions; manual **Pause/Break** check (`VK_PAUSE`, no modifiers, auto-correct enabled) inspects the word immediately before the caret and replaces it in place without appending a space. Reads bounded preceding context (160 characters; at most 200 UTF-16 units), retries at 10/30/50 ms, preserves UTF-16 length, verifies selection/focus/password/editable state before replacement, and keeps the existing native Edit/RichEdit `EM_REPLACESEL` and UIA `SendInput` replacement paths. Tests cover short/context/manual parsing and width equality.
- `correction.rs` tests updated for v9 examples, guards, punctuation keys, stretches, session prior and corpus recovery gate (`>= 400/427`).
- `practice.rs` and `examples/lng_npp.rs` use the v9 context engine with bounded preceding text (practice reads up to 120 UTF-16 units; plugin reads up to 240 bytes from Scintilla) and preserve token width. Plugin about box still documents Space-triggered correction.
- Tray menu now cancels interaction and hides the pill before opening the context menu; `auto_edit` hooks are unchanged in privacy behavior (position counting only, passes input through).

### Glass freshness and rendering
- `backdrop.rs`: perishable frames with `FRAME_TTL_MS = 480`, `FRAME_FADE_MS = 96`, linear retention fade to live material, `next_deadline`/`expire`, legal capture rectangles (inside one monitor, not intersecting visible pill), 1:1 physical-pixel grid capped at `MAX_CELLS = 262_144` (~1 MiB) with `SRCCOPY` when cell size is 1, frame stats (mean luma/busy), leading-strip extension, per-frame timestamps and invalidation/generation tracking. Unit tests cover grid caps, frame sampling/fade, expiry state machine, capture legality, strips/extend, and stats.
- `present.rs`: one-shot `TIMER_BACKDROP` expiry wake, coalesced backdrop invalidation message (`WM_APP_BACKDROP_DIRTY`), hidden/expired frames recomposed as live material, failure paths hide instead of leaving stale pixels, submitted-frame signature + hit-digest suppression of redundant `UpdateLayeredWindow` calls, backdrop timer cleanup on hide/stop, display change invalidates backdrop. `render_proof.rs` adds deterministic expiry-to-live fallback test across 96/144/240 DPI.
- `glass.rs`: premultiplied `over()` helper replacing separate alpha/color updates; glint now adds premultiplied white; DPI-floored highlight widths; adaptive tint/shadow/transmission from frame stats with retention fade; inner top crescent; rim rolloff by luminance; text coverage averaging; all adaptive effects fade to identical live fallback at expiry. Tests in `render_proof.rs` assert channel <= alpha invariant.
- `focus_track.rs` adds WinEvent hooks for scrolling/content-scrolled events and marks the backdrop dirty on foreground/location/scroll events (coalesced on the UI thread).

### Focus, geometry and positioning
- `pill_geom.rs`: saturating i64 placement math, sanitized zero/negative sizes, empty-work handling, work-origin alignment for oversized windows, `place_sticky` above/below hysteresis with minimum clearance (wired into `present.rs` with side-flip motion suppression), pure `AnchorEvidence`/`AnchorBounds` validation (`validate_anchor`, `select_anchor`, `result_is_fresh`, confidence thresholds) and extensive boundary tests.
- `focus_track.rs`: anchor validation before every reveal (host/monitor containment, plausibility, freshness, identity where required); removed unconditional mouse-cursor fallback (blinking caret without geometry hides); `UiaPod` carries `started_ms`, `source`, `non_password`; UIA state checks (enabled/keyboard focus/offscreen); native read-only cross-check; Scintilla read-only/unavailable/absent states handled explicitly; virtual child hide/destroy reclassifies instead of permanently hiding; event timestamps reject stale notifications; foreign caret/location events require current input witness; menu/move-size GUI flags block caret classification; root/input visibility checks; tray foreground event hides pill; `LABELS` refresh logic retained.
- Presenter failure paths (`layout_now`/redraw/backdrop expiry) hide rather than leaving frozen pixels; `place_current` validates owner/labels; side flip avoids animated traverse.

### Tooling, CI, docs, packaging
- `.github/workflows/windows.yml`: added `linux-core` job (`ubuntu-latest`, `cargo test --locked --manifest-path crates/lng-core/Cargo.toml --release`, build `lng-eval`) and extended `windows-x64` with `-p lng-core` tests and pinned `actions/upload-artifact` upload of `target/dist/*.zip` and `*.sha256`.
- `scripts/build.ps1` builds `-p lng` explicitly; `scripts/package.ps1` selects `V9.md` for 9.x (keeps `V81.md` for 8.1), includes the guide dynamically, validates the version pattern and archive contents.
- Python 3 stdlib tooling under `tools/`: `build_language_tables.py` (embedded tables), `build_eval_datasets.py` (dev/sealed Tatoeba splits), `build_special_datasets.py` (authored special suites), `build_informal_benchmark.py` (authored conversational/informal suites). `tests/make-trigrams.mjs` remains the legacy v8.1 CC0 table generator.
- Rewrote `THIRD-PARTY-NOTICES.txt` with Tatoeba CC BY 2.0 FR v9 attribution/source hashes/modifications, CC0 v8.1 baseline provenance, Switch Please MIT notice, original slang authorship, Rust crate notices and Python stdlib tooling note.
- Drafted `V9.md` user guide, updated `README.md`, added `docs/release/v9.0-release-candidate.md`; kept `V81.md` and `v81-evidence/**` intact.

### Still in progress / residual items observed in the worktree
- Focus review residual: the `auto_edit::apply` retry window was reduced to 40 ms total (4 + 12 + 24 ms) with a 30 ms native-message timeout, and the earlier synthetic monitor fallback, display-change anchor validation and `WM_NCHITTEST` coordinate truncation items are addressed in `present.rs`; browser tab-switch revalidation was not added. Re-check the remaining list against the final commit before marking the review complete.
- Windows interactive verification of v9 (Pause trigger, short words/context, punctuation keys, glass expiry/invalidation across video/scroll/DPI changes, Edge/Notepad++/Qt/practice fixtures, multi-monitor) has not been run in this worktree; automated Windows tests run in CI.
- Performance/memory audit is recorded in `docs/benchmarks/performance.md`: portable-core Linux measurements (lng-eval dev median 21.17 µs/row CPU, 23.29 µs/row wall; decision-only 12.58 µs/row; 160-char context 17.5–21.2 µs; adversarial translit up to ~379 µs) and static Windows timer/memory analysis. Native Windows private working set/capture/compose/end-to-end latency measurements remain planned, not measured.
- Engine and tables are frozen; final dev/sealed outputs, `docs/benchmarks/evaluation.md` and `docs/benchmarks/performance.md` are committed under `docs/benchmarks/`. Interactive Windows evidence and independent review remain pending.

## Rejected approaches and decisions

- **No GPL/AGPL/MPL-locked or proprietary code/models**: rejected Mahou, XNeur, FluentSwitcher, KeySwitch (plus Onboard GPL data), Ghbdtn code, Punto/Caramba as reuse sources; GPL/AGPL/proprietary projects informed requirements/QA only. MIT projects (Switch Please, PolterType, UaSwitch, Kright, ruSwitch, Switcher) informed algorithm structure, with only Switch Please code/notice carried for the preserved 8.1 baseline.
- **No share-alike or unlicensed data in embedded tables**: `hermitdave/FrequencyWords` and wordfreq were reviewed/downloaded only for exploratory comparison and are not used by `build_language_tables.py` or embedded; SCOWL/Hunspell/dwyl/Wiktionary/OpenCorpora tables were not integrated in v9; Urban Dictionary scrapes/Hspell rejected. Chosen data: Tatoeba full exports under CC BY 2.0 FR (with attribution, pinned hashes and modification notes) plus original LNG slang lists.
- **No automatic transliteration rewriting**: common Latin transliterations of Russian words are detected only to protect them from correction.
- **No TSF COM text service, ONNX/LSTM model or heavy runtime**: TSF judged high-cost for v9; existing UIA + native edit/SendInput stack retained. `ISpellChecker`, IME composition guard, undo-learning and per-app rules were considered but are not implemented in v9.
- **No retained typed text**: context is read transiently and reduced to one decaying numeric prior; no clipboard use, no network, no logs.
- **No cursor fallback when caret geometry is unreliable**: replaced by hiding/reclassification; cursor anchors require an explicit policy and host/monitor containment.
- **No infinite stale glass**: captured frames are TTL-bound (480 ms) and scene-invalidated; live DWM transparency is the fallback. Apple-style rim-only glass (Plan B) and hide-capture-show refresh are deferred pending risk measurement. Windows.Graphics.Capture/DWM acrylic/PrintWindow/undocumented blur rejected.
- **Conservative correction posture**: missed corrections preferred over wrong rewrites; thresholds, context limits and mixed-script/case/identifier/Kazakh guards encode this. Output width equals typed width for replacement safety.
- **Release design**: keep v8.1 baseline and evidence intact; package version remains x.y.0 pattern; guide chosen by version (`V9.md` for 9.x, `V81.md` for 8.1); Linux core CI added before Windows package path.

## Remaining failures, risks and open questions

- No final v9 recall/precision/FP numbers yet; thresholds may still trade recall against false positives on unseen prose, slang, short words and punctuation-key tokens.
- Known engine limits: unusual names/brands, unseen slang, deliberately distorted words, ambiguous short forms without context, same-script collisions, dictionary-free unknown words, and layouts other than standard US/Russian are skipped or may be misclassified.
- Windows-only behavior cannot be exercised on Linux: root `cargo test --bin lng`, `cargo test -p lng-core` (Windows targets), PowerShell build/package scripts (no `pwsh` available in this environment), CI workflow execution, interactive host checks and archive checksums are pending on Windows.
- Repository has no top-level `LICENSE` file (research noted this); project licence decision is outside this stewardship scope and should be resolved before redistribution/PR.
- v8.1 `RESULTS.md` remains the only recorded interactive host evidence; new v9 evidence directory/record is not created yet.

## Next planned improvements

1. Freeze engine and data, rerun all dev suites, then run sealed suites once; record final metrics and threshold/category breakdowns with exact commands. (Outputs and consolidated `evaluation.md` committed.)
2. Complete remaining focus/interactive verification (browser tab-switch revalidation, Windows interactive host matrix, glass freshness checks) and add Windows-only manual evidence.
3. Run full Windows build/test/package via CI, verify zip + `SHA256SUMS` + `.sha256`, and record hashes/artifact sizes in release notes. (Verified for `b686302`; re-verify if head advances.)
4. Produce v9 interactive evidence (Pause, context, short words, glass freshness across scroll/video/DPI, host fixtures) and link it from README/release notes.
5. Complete release-candidate packaging: version is now `9.0.0`; record CI run/test counts and verified zip/checksum in `docs/release/v9.0-release-candidate.md`, finalize PR #2 body and keep it draft until the orchestrator approves, then tag/publish.
6. Deferred/future: undo-based learned exceptions, optional Windows spellchecker evidence, IME composition guard, per-app controls, Plan B rim-only live glass, performance/capture telemetry and benchmark publication.

## Reproduction commands

Linux/core (verified in this worktree snapshot):

```bash
cargo test --locked --manifest-path crates/lng-core/Cargo.toml --release
cargo build --locked --manifest-path crates/lng-core/Cargo.toml --release --bin lng-eval
```

Language tables and datasets (build/research time only; inputs are pinned Tatoeba exports, not committed):

```bash
python3 tools/build_language_tables.py --eng eng_full.tsv --rus rus_full.tsv --out crates/lng-core/src/data
python3 tools/build_eval_datasets.py --eng eng_full.tsv --rus rus_full.tsv --out <eval-dir>
python3 tools/build_special_datasets.py --out <eval-dir>
python3 tools/build_informal_benchmark.py --out <eval-dir>
target/release/lng-eval --engine v81 --split dev <eval-dir>/eval_dev.tsv
target/release/lng-eval --engine v9 --split dev <eval-dir>/eval_dev.tsv
```

Windows (not run in this environment):

```powershell
pwsh -File scripts/build.ps1
cargo test --locked --release --bin lng
cargo test --locked --release -p lng-core
pwsh -File scripts/package.ps1
```

## Git references

Base commit: `8988c3a` — Merge LNG 8.1 for Windows x64 (#1). Branch: `feature/lng-v9-intelligent-correction`.

| Commit | Scope | Notes |
| --- | --- | --- |
| `3832b1e` | Initial integrated v9 checkpoint | Portable core, Windows integration, glass, focus/positioning, tooling, CI, docs, notices, V9 guide. |
| `b686302` | Frozen engine, version `9.0.0`, final dev/sealed outputs | Core hardening/Kazakh protection, Windows follow-ups, root version/Cargo.lock bump, final dev/sealed benchmark files, cleaned tool defaults, docs updates. CI green (run `50389346930`), artifact verified. |
| PENDING | Final docs/review consolidation | `docs/benchmarks/evaluation.md` and `docs/benchmarks/performance.md` committed; independent review and any final release-note updates pending. |
