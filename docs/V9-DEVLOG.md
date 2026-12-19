# LNG v9 development log

Last updated: 2026-12-19 (final round-3 release-candidate record).

## Current iteration and status

- Branch: `feature/lng-v9-intelligent-correction`, draft PR #2, base `8988c3a` (`Merge LNG 8.1 for Windows x64 (#1)`).
- State: **engine, Windows code and data are frozen** at the final round-3 hardening fixes on top of `d7646d7`; root package and `Cargo.lock` are **9.0.0** (`crates/lng-core` 9.0.0, no third-party dependencies).
- Release candidate: `v9.0.0-rc.1` pre-release tagged at the exact final commit built by CI, with `LNG-v9.0-Windows-x64.zip` and `.sha256` attached. Exact final commit hash, CI run URL, test counts, artifact sizes/hashes and release URL are recorded in the release notes and PR #2 (no post-tag documentation commits). **v8.1 remains the latest stable release** until/unless the RC is promoted.
- Scope delivered: portable EN/RU correction engine (`crates/lng-core`) with final round-1/2/3 review hardening, Windows automatic correction + manual Pause check + hooks/run freshness, per-column perishable glass, focus/positioning/geometry reliability, plugin tests in CI, synthetic offline glass evidence (`v9-evidence/` + `tools/render_preview/`), independent review reports, final dev/sealed evaluation and release documentation.
- Explicitly not done before RC: Windows interactive verification (desktop replacement, Pause, glass timers/DPI/multi-monitor, Edge/Notepad++/Qt/practice, undo grouping), native Windows runtime memory/latency measurements, top-level project `LICENSE` decision, promoting the pre-release to stable.

## Final metrics (verified against `docs/benchmarks/evaluation.md`)

Format: recall / precision / FP rate. **Fresh-session is primary** (resets the transient numeric session prior per row; v8.1 has no session state); sequential is the sustained-session ablation. Final dev is blind; final round-3 sealed is **non-blind** (performed after review inspected earlier aggregates), with no sealed tuning; historical blind pre-review outputs remain in `final-sealed-*.txt` (8 FPs) and round-1/round-2 outputs in `post-hardening-sealed-*` / `final-hardened2-sealed-*`.

| Suite | v8.1 dev | v9 dev fresh | v9 dev seq | v8.1 sealed | v9 sealed round-3 fresh | v9 sealed round-3 seq | Pre-review blind sealed (historical, seq) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Main Tatoeba (88,000 rows) | 42.69% / 99.36% / 0.000% | **96.71% / 99.93% / 0.000%** | 96.71% / 99.93% / 0.000% | 42.80% / 99.39% / 0.000% | **96.58% / 99.93% / 0.000%** | 96.58% / 99.93% / 0.000% | 99.86% / 99.91% / 0.005% (2 FP) |
| Special authored (12,601 dev / 12,461 sealed) | 48.72% / 99.39% / 0.024% | **97.48% / 99.86% / 0.000%** | 97.48% / 99.86% / 0.000% | 48.74% / 99.48% / 0.000% | **97.09% / 99.86% / 0.000%** | 97.09% / 99.86% / 0.000% | 99.72% / 99.67% / 0.073% (6 FP) |
| Informal/slang (4,425 dev / 4,498 sealed) | 53.15% / 99.32% / 0.000% | **95.56% / 99.81% / 0.000%** | 95.88% / 99.81% / 0.000% | 55.81% / 98.96% / 0.088% | **94.93% / 99.81% / 0.000%** | 95.46% / 99.81% / 0.000% | 99.42% / 99.82% / 0.000% |

- **0 FPs** in all final dev suites/modes and all round-3 sealed suites/modes; precision ≥99.81% everywhere.
- **Target miss:** sealed informal fresh recall **94.93%** is 0.07 points below the 95% target (sequential 95.46% passes). Recall dropped from earlier rounds because round-2/R3 fixes deliberately added conservative abstentions (single-letter/empty-context, punctuation wrappers, abbreviations) to prevent text corruption.
- **Wrong changes** in the final suites are trailing punctuation-key/stretch ambiguity (`.`/`ю`, `,`/`б`, multi-dot): DEV main 33 / special 6 / informal 4; SEALED main 32 / special 6 / informal 4. No semantic/capitalization corruption in suite wrong changes.
- **Probe verification:** **387/389 pass** (first-round 152/152, round-2 70/70, round-3 165/167). The 2 failures are documented safe guard gaps (inline Russian-prose shell arguments `"Мы запустили ssh "` and `"Выполни cat "` still correct `ghbdtn`→`привет`; missed protection, not corruption).
- **Tests (final CI):** **60/60 core**, **141/141 Windows bin**, **16/16 plugin-example** (`cargo test --locked --release --example lng_npp`: 4 plugin-specific tests + 12 shared `correction` module tests). Full per-category/length/flag tables, independent metric recount and failure analysis are in `docs/benchmarks/evaluation.md`; methodology/dataset hashes in `methodology.md`; probe table in `review-fixes-verification.md`.

## Review rounds and resolutions

- **Round 1** (`docs/review/independent-review.md`): found C1 sentence-start/session collisions, C2 punctuation-key token corruption, H1 URL/possessive context, H2 shell/domain guards, H3 acronym all-caps rules, H4 unknown fallback overriding source context, H5 stale auto-edit run across mouse/caret, H6 shared-Cyrillic Kazakh/Ukrainian protection, M1 glass TTL/leading-strip/fade/invalidation, M2 benchmark primary-metric/docs, M3 Windows/UIA/plugin CI gaps. Resolutions: deterministic context/session evidence rules, punctuation/wrapper/prompt guards, URL/shell/domain handling, generalized all-caps/acronym and Russian-abbreviation protection, expanded Kazakh/shared-Cyrillic protection, `WH_MOUSE_LL` + idle/Space freshness, per-column glass TTL/fade + invalidation, fresh-session primary reporting, bounded UIA shutdown/detach + layout-poll lifecycle + plugin session update.
- **Round 2** (`docs/review/independent-review-round2.md`): found N1 punctuation-key residual corruption, N2 isolated single-letter ToRu FPs, N3 recall tradeoffs/over-broad guards, N4 acronym variants, N5 proper-name/technical abbreviation residuals, N6 Windows shell prompts, N7 glass/timer static residuals, N8 docs/CI gaps. Resolutions: exact/wrapper/boundary punctuation checks, single-letter conservative rules requiring current-Russian context, narrower collision/unknown floors, protected Russian abbreviation list, expanded Windows/Unix prompt guards, timer failure fallback + all-expired `next_wake` handling, per-column glass integration; recall tradeoff accepted and documented.
- **Round 3** (`docs/review/independent-review-round3.md`): verdict **“Ready for v9.0 release candidate with documented limitations”** (not stable sign-off until docs sync and Windows interactive/runtime verification). Found R3-1 wrapper/partial/normalized bypasses, R3-2 lowercase/Title Russian abbreviations, R3-3 prompt/REPL/inline-shell variants, R3-4 doc precision issues, R3-5 empty-context `Иуде`/`Иуду`. Final micro-fixes implemented for R3-1/R3-2/R3-4/R3-5 and 7 prompt/REPL variants; F's 389-probe harness confirms 387/389 with only the 2 inline shell-prose safe gaps. The round-3 reviewer later issued `docs/review/independent-review-round3-addendum.md`, independently verifying the final R3 micro-fix against manifest `7f24eae0…` and 60/60 core tests (all required probes pass; verdict “Ready for v9.0 release candidate with documented limitations” still stands). The addendum notes one pre-existing minor lowercase/Title `пп`/`Пп` English-context variant (`gg`/`Gg`; uppercase `ПП` safe; not a regression) and confirms the 2 inline shell-prose gaps are the only probe failures.
- **Documentation/release sync**: README/V9/devlog/release checklist updated to final behaviors/metrics; scratch paths removed from research/benchmark/review docs; performance.md labeled historical pre-review snapshot with final round-3 latency note; short-word analysis labeled historical pre-round-1 analysis; synthetic offline previews clearly labeled (not interactive evidence); plugin example tests added to CI; workflow pinned SHAs kept.

## Final code behaviors documented for release

### Automatic correction (`src/auto_edit.rs`, `src/correction.rs`, `crates/lng-core`)

- Enabling auto-correct installs both `WH_KEYBOARD_LL` and `WH_MOUSE_LL`; disabling/exit removes both hooks and clears the session prior. Callbacks never translate keys, store characters, read mouse coordinates or swallow input.
- Keyboard hook counts up to **33 typed positions** with a **1,500 ms** idle gap reset; a Space more than **2,000 ms** after the last counted key is ignored as stale; mouse button/wheel events reset run+serial atomically. Non-key events, arrows/Enter/Tab/Esc/Delete, IME keys, and modifier combos reset the run.
- Engine eligibility is a **32-letter word core plus optional trailing punctuation/Unicode suffix** (33-character outer limit); a 33-letter core is rejected. Candidates must contain at least one alphabetic character; pure punctuation/bracket/quote/digit tokens are rejected at extraction.
- Manual **Pause/Break** (`VK_PAUSE`, no modifiers, auto-correct enabled) queues a check of the word immediately before the caret without requiring/adding a trailing space, preserves width and requests the layout; the cross-app listener supports it (Typing test/plugin use Space only).
- Context: automatic reads span at most **200 UTF-16 units**, including a **~160-character preceding context** window; manual reads need no trailing space. Retries after Space/Pause are `[4, 12, 24] ms` (40 ms total) and native Edit/RichEdit cross-thread messages are capped at **30 ms**. Replacement preserves UTF-16 width, verifies selection/focus/editability/password/state, then replaces via `EM_REPLACESEL` (native Edit/RichEdit) or a Shift+Left+Unicode `SendInput` batch and posts `WM_INPUTLANGCHANGEREQUEST`.
- Session prior: a global decaying numeric `f32` prior is kept in memory only (no text), updated via transient context analysis, cleared on disable; collisions require current-sentence evidence. Because the prior is shared, the benchmark uses fresh-session as primary and sequential as an ablation.
- Guards: punctuation-key/wrapper/boundary rules, URL/domain/extension/path/email guards, shell/PowerShell/REPL/code-context guards, all-caps/acronym and Russian-abbreviation protection, Kazakh and other non-Russian Cyrillic (shared-Cyrillic words + sentence context), protected identifiers/brands and transliteration protection. Two inline Russian shell-prose gaps (`ssh`/`cat`) remain safe false negatives; no known silent corruption remains in the 389-probe set.

### Glass freshness (`src/backdrop.rs`, `src/present.rs`, `src/glass.rs`)

- **Per-column TTL/fade:** each captured map column carries its own timestamp; **480 ms TTL**, **96 ms linear fade** to live material. Leading strips use a **4-cell margin** and old columns keep their original timestamps (never renewed). A frame stays alive while any column is live; expired columns fall back individually. Rendering uses per-sample retention for transmission and adaptive tint/shadow/rim, so expired/neutral fallback matches `backdrop = None`.
- **Stationary schedule:** one-shot wake at fade start (**~384 ms** after capture), bounded **~32 ms** fade ticks, final expiry; stops at expiry. No backend timer/idle wake when no frame is alive; animation timer only while on-screen/unsettled; 24 ms layout poll only while a text field is authorized.
- **Failure handling:** if `SetTimer` fails or the pill HWND is unavailable, the frame is dropped immediately to live fallback and the pill hides if even that live redraw fails.
- **Capture rules:** fail closed on display affinity (query must succeed and report affinity 0); one monitor only; never overlaps visible pill; full/multi-monitor/legal-rect checks. Window-level move/show/hide on the active foreground root, scroll/content-scroll WinEvents and foreground changes invalidate/recompose once; caret/child churn does not.
- **Resources:** 1:1 physical-pixel grid up to 262,144 cells (~1 MiB), 8..=2048 × 8..=384 capture bounds, ≤512 KiB supersampling scratch, no screenshots written, in-memory map discarded on hide/expiry; high contrast/transparency-off still solid. Cosmetic partial-column shadow/adaptive stats use frame-level retention until all columns expire (non-blocking).

### Focus, positioning, tray, plugin (`src/focus_track.rs`, `src/pill_geom.rs`, `src/present.rs`, `src/tray.rs`)

- Cursor fallback removed for unreliable caret geometry; anchor evidence validated for plausibility, host/monitor containment, freshness, element identity and non-password state. Sticky above/below hysteresis wired with clearance and flip motion suppression; i64/saturating geometry math; empty/oversized/negative work handling; 32-bit `GetCursorPos` hit-testing with signed fallback; display-change owner/liveness validation.
- Virtual-child hide/destroy reclassifies instead of permanently hiding; wrapping WinEvent timestamp ordering uses `0` as startup sentinel; Scintilla read-only/unavailable/absent distinct; UIA enabled/focus/offscreen checks; menu/move-size GS flags block classification; tray menu hides pill before opening; bounded **1 s** UIA shutdown/join with detach on timeout; layout polling only while authorized.
- Notepad++ plugin reads bounded 240-byte preceding context, preserves token width, and observes the session prior only after successful apply; its tests now run in CI via `cargo test --locked --release --example lng_npp` (16 tests total: 4 plugin-specific + 12 shared correction-module tests). Practice uses 120 UTF-16 units of bounded context and discards text on close.

## Workstreams and responsibilities

| Agent | Responsibility | Final status |
| --- | --- | --- |
| A | External solutions, licences, datasets, Windows API research | Complete (`docs/research/external-solutions.md`) |
| B | Portable `lng-core` engine/scoring/context/tables/transliteration/kazakh/lng-eval | Frozen; 60 core tests; final round-3 verified by F |
| C | Short-word/context/punctuation/stretch analysis | Historical analysis committed (`docs/benchmarks/short-word-context-analysis.md`), superseded by final evaluation |
| D | Curated EN/RU informal vocabulary | Complete; compiled into lexicons |
| E | Windows integration: auto_edit hooks, correction, plugin, practice, tray follow-ups | Frozen; Windows-target checks/CI; interactive verification pending |
| F | Datasets, final evaluation, probe verification | Complete: final dev/round-3 sealed outputs, evaluation.md, methodology.md, review-fixes-verification.md, 387/389 |
| G | Glass per-column TTL/fade/timers/affinity/invalidation + synthetic offline preview harness | Frozen; static/unit verified in CI; Windows runtime/interactive pending |
| H | Focus/positioning/geometry hardening + independent reviews | Frozen; unit/synthetic verified; browser tab-switch revalidation remains future work |
| I | Performance and memory audit | `performance.md` committed as historical pre-review snapshot with final round-3 latency note; Windows runtime measurements remain planned |
| J | Independent review rounds 1-3 | Complete reports in `docs/review/`; round 3 + addendum verify final micro-fix; verdict ready for RC with documented limitations |

## Changes implemented (final candidate)

- **Core (`crates/lng-core`)**: final 60-test engine with frequency lexicons (45k EN + 1,041 slang; 75k RU + 3,541 slang), smoothed quantized trigram tables (total 1,180,251 bytes), 32-letter-core+optional-suffix mapping, repeated-letter normalization preserving output width, bounded context estimator, global numeric session prior, transliteration protection, generalized acronym/all-caps + Russian abbreviation lists, URL/shell/prompt/domain guards, punctuation wrapper/boundary rules, Kazakh/other-Cyrillic protection, `lng-eval` with fresh-session mode.
- **Windows**: `WH_KEYBOARD_LL`/`WH_MOUSE_LL` hooks + idle/Space freshness; Pause manual check; bounded context/width checks; punctuation-token extraction; plugin/practice updates; per-column glass with timer-failure/affinity/invalidation; focus/positioning/tray/UIA shutdown/layout-poll hardening; plugin example tests enabled in CI.
- **Evidence/tooling**: `tools/render_preview/` (stdlib Python + stub Windows APIs compiling real `glass.rs`/`backdrop.rs`, extracts `main:src/glass.rs` via git) and `v9-evidence/` PNGs/README (synthetic offline previews only; no Windows capture/DirectWrite).
- **Docs**: final `docs/benchmarks/evaluation.md`, `methodology.md`, `review-fixes-verification.md`, historical `post-hardening-sealed-*` / `final-hardened2-sealed-*` / `final-round3-sealed-*` / blind `final-sealed-*`, `docs/review/independent-review*.md`, updated README/V9/devlog/release checklist/notices, scratch paths removed from tracked docs.
- **CI**: `.github/workflows/windows.yml` `linux-core` (core tests + lng-eval build) and `windows-x64` (`build.ps1`, bin tests, core tests, **plugin example tests**, `package.ps1`, pinned upload-artifact v4).

## Decisions and rejected approaches

- **Data/licensing:** Tatoeba full exports (CC BY 2.0 FR, pinned hashes/attribution/modification notes) + original LNG slang lists; v8.1 baseline CC0 tables preserved. `hermitdave/FrequencyWords`, wordfreq, SCOWL/Hunspell, dwyl, Wiktionary, OpenCorpora and Urban Dictionary data are not embedded; no GPL/AGPL/MPL/proprietary code or models reused; Switch Please MIT notice retained for 8.1 baseline only; `tools/render_preview` uses only repository code and Python stdlib.
- **Safety/conservatism:** fresh-session primary benchmarking; collisions require current-sentence evidence; single-letter/empty-context abstention preferred over corruption; width-preserving replacement; opt-in auto-correct; no retained typed text (numeric prior only), no clipboard, no network/logs; only standard US/RU pairs; hook mouse reset uses no coordinates.
- **Review tradeoff accepted:** round-2/round-3 fixes reduce recall vs pre-review (96.71% vs 97.34% main dev fresh; 94.93% sealed informal fresh misses 95% by 0.07) to remove critical corruption/FPs and honor protection probes; documented as RC limitations, not hidden.
- **Glass:** perishable per-column capture with live fallback and fail-closed affinity; rejected unbounded stationary cache, Windows.Graphics.Capture, PrintWindow, DWM acrylic, undocumented blur, and deferred rim-only live-glass Plan B + hide/capture/show refresh.
- **Deferred features:** TSF COM service, ONNX/LSTM, `ISpellChecker`, undo-learning, IME guard, per-app rules, browser tab-switch revalidation, inline shell-arg guard extension (post-RC hardening candidates).

## Performance and memory

- Final round-3 portable core (`docs/benchmarks/evaluation.md` §13): clear locked build; `lng-eval` on 88,000 main dev rows (5 runs, shared Linux aarch64 host) min **25.82 µs/row**, median **35.02 µs/row**, mean 38.81 µs/row; evaluator binary 1,643,240 bytes, SHA-256 `dc7be40dac573c006e49c291c47ebf55c8c22437a5e487156749f5bcbdc5fc2c`; tables 1,180,251 bytes (`en.lex` 414,377 / 46,041 entries, `ru.lex` 706,877 / 78,541, `en.tri` 19,688, `ru.tri` 39,309).
- `docs/benchmarks/performance.md` is a historical pre-review snapshot (commit `b686302`, 32 core tests): Linux portable-core latency/allocation/memory measurements, static Windows idle/timer/memory audit and optimization recommendations (allocation-light transliteration, remove map_core Vec rebuilding, coalesce context analysis, async retry queue, lazy frame stats) remain future work. Native Windows private working set/handle/CPU/capture/compose/end-to-end latency were not measured on Linux and remain a measurement plan.

## Remaining failures, limitations and open items

- Sealed informal fresh recall **94.93%** (<95% by 0.07); sequential 95.46%. Round-3 sealed is non-blind; pre-review blind outputs preserved (8 FPs).
- 2 safe probe gaps (`ssh`/`cat` inline Russian shell prose), one pre-existing minor lowercase/Title `пп`/`Пп` English-context variant (`gg`/`Gg`; uppercase safe), and residual trailing punctuation-key/stretch ambiguity within suites (not corruption on other words in suites).
- v9 Windows interactive verification pending (Pause/context/short words, glass rendering/fade/timers/DPI/multi-monitor, Edge/Notepad++/Qt/practice hosts, undo grouping); `v9-evidence/` is synthetic offline previews only.
- Native Windows runtime performance/memory measurements pending; browser tab-switch revalidation not implemented; no top-level project `LICENSE` file decision; legacy `src/correction/` files still tracked/unreferenced.
- Round-3 addendum independently verified the final R3 micro-fix (manifest match, 60 core tests, 387/389 probe split); verdict remains ready for RC with documented limitations.

## Reproduction commands

```bash
# Portable core (Linux/macOS/Windows; 60 tests)
cargo test --locked --manifest-path crates/lng-core/Cargo.toml --release
cargo build --locked --manifest-path crates/lng-core/Cargo.toml --release --bin lng-eval

# Windows app, bin tests, plugin tests, core tests, archive check
pwsh -File scripts/build.ps1
cargo test --locked --release --bin lng
cargo test --locked --release --example lng_npp
cargo test --locked --release -p lng-core
pwsh -File scripts/package.ps1

# Offline glass previews (synthetic; requires git + cargo + Python 3 stdlib)
python3 tools/render_preview/render_preview.py --out v9-evidence --before-ref main
# optional: --keep-work ./preview-work
```

Evaluation dataset/table regeneration commands and source hashes are in `docs/benchmarks/methodology.md` and `THIRD-PARTY-NOTICES.txt`.

## Git, PR, CI and release references

Base commit: `8988c3a` (`Merge LNG 8.1 for Windows x64 (#1)`). Branch: `feature/lng-v9-intelligent-correction`.

| Commit | Scope |
| --- | --- |
| `3832b1e` | Initial integrated v9 checkpoint (core, Windows integration, glass, focus, CI, docs) |
| `b686302` | Frozen engine, version/Cargo.lock bump to `9.0.0`, pre-review dev/sealed outputs, Kazakh protection, Windows follow-ups, tools/docs cleanup |
| `b1086cc` | Consolidated pre-review evaluation report and CI/artifact verification records |
| `d7646d7` | Performance audit, updated evaluation/methodology, release-candidate docs |
| Final round-3 commit | Round-1/2/3 core + Windows hardening, plugin tests in CI, final dev/round-3 sealed outputs and review reports, synthetic offline evidence, final synced docs, version `9.0.0`. Exact hash is the branch head tagged `v9.0.0-rc.1` and is recorded in PR #2/release notes. |

- PR: https://github.com/sshdw/lng/pull/2 (draft during development; marked ready after final green CI, kept unmerged).
- CI: GitHub Actions workflow `.github/workflows/windows.yml` on the final commit (jobs `linux-core` and `windows-x64` with build, bin tests, plugin tests, core tests, package verification and artifact upload). Exact final run URL, conclusions, test counts, artifact hashes and pre-release URL are recorded in the release notes for `v9.0.0-rc.1` and PR #2 (avoiding post-tag commits).
- Release: `v9.0.0-rc.1` GitHub **pre-release** with `LNG-v9.0-Windows-x64.zip` and `.sha256` attached; v8.1 remains the latest stable release.
