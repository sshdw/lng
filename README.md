<div align="center">

# LNG

**Switch keyboard layouts where you type.**

![LNG switching between EN, RU and KZ on a patterned test background](v81-evidence/LNG-v8.1.gif)

[Download / Releases](https://github.com/sshdw/lng/releases) · [User guide](V9.md) · [Evaluation](docs/benchmarks/evaluation.md) · [Development log](docs/V9-DEVLOG.md) · [Independent review](docs/review/independent-review-round3.md)

</div>

> **Release status:** v9.0.0 is a **release candidate** distributed as the `v9.0.0-rc.1` pre-release (draft PR #2). **v8.1 remains the latest stable release** until the RC is approved; both appear on the Releases page. The Windows x64 archive `LNG-v9.0-Windows-x64.zip` is built and checksum-verified in CI for the tagged candidate commit; exact artifact hashes, CI links and the attached assets are in the `v9.0.0-rc.1` release notes and PR #2. The 8.1 user guide and interactive evidence remain unchanged in [V81.md](V81.md) and [v81-evidence](v81-evidence/RESULTS.md) for rollback reference.

LNG puts a small keyboard layout switcher next to the text caret. Click a language or drag the active lens and release. Your editor keeps focus. The switcher follows Windows layout changes and disappears when you leave the field.

## Get started

1. Open the `v9.0.0-rc.1` pre-release on [Releases](https://github.com/sshdw/lng/releases), download `LNG-v9.0-Windows-x64.zip` and verify its `.sha256` file before extracting. The executable and optional plugin are unsigned; Windows SmartScreen may ask for confirmation.
2. Quit any earlier LNG instance from the notification area. Run `lng.exe` and click a text field. LNG uses the layouts already installed in Windows. Only standard US English and Russian layout pairs are corrected; Kazakh (KZ) and other layouts remain available for manual switching.
3. Right-click the LNG tray icon to pick **Glacier**, **Jade**, **Iris** or **Windows accent**. You can also toggle **Glass refraction**, turn on **Auto-correct EN ↔ RU across apps** (off by default) and choose whether LNG starts with Windows.

## Fix a word typed in the wrong layout

With both US English and Russian installed, turn on **Auto-correct EN ↔ RU across apps** in the tray. Open **Typing test…**, type an example and press **Space**.

| Current layout | You type | LNG replaces it with | Next layout |
| --- | --- | --- | --- |
| EN | `ghbdtn` | привет | RU |
| EN | `cgfcb,j` | спасибо | RU |
| EN | `[jhjij` | хорошо | RU |
| EN | `ghbdtttn` | привееет | RU |
| EN | `lf` (in Russian context) | да | RU |
| RU | `руддщ` | hello | EN |

LNG 9 replaces the 8.1 presence-only detector with the portable `lng-core` engine: frequency-ranked English and Russian lexicons, smoothed character trigram models, physical-layout mapping for punctuation keys, bounded sentence-context estimation, repeated-letter normalization for scoring, and protection for transliterations, identifiers, URLs/domains, code/shell contexts, acronyms and non-Russian Cyrillic. Accepted candidates are a **32-letter word core plus an optional trailing punctuation/Unicode suffix** (outer limit 33 characters; a 33-letter core is rejected).

- **Short words and context.** One-to-three letter words are corrected only when frequency and/or preceding-sentence context provide sufficient evidence; single letters are deliberately conservative and ambiguous short collisions require current-sentence support. The live listener keeps a small decaying numeric session prior (`f32`) in memory only. Because the prior is shared across documents/apps, the benchmark treats **fresh-session results as primary** and sequential results as an ordering-sensitive ablation.
- **Informal and stretched words.** Curated informal/slang lists and frequent vocabulary are recognized; repeated letters are scored without shortening the output (`ghbdtttn` → `привееет` keeps the typed length).
- **Manual check.** With auto-correct enabled and no modifier keys held, press **Pause/Break** with the caret at the end of a word (no trailing Space is needed). LNG checks the word immediately before the caret, replaces it in place without adding a space, and requests the matching layout. The built-in Typing test and Notepad++ plugin use Space only; the Pause key still passes through to the application.
- **Run freshness.** The listener counts at most 33 typed key positions. A typing pause over **1.5 s** starts a new run, a Space more than **2 s** after the last counted key is ignored, and any mouse button or wheel event resets the run via a minimal mouse hook (no mouse coordinates are read or stored). This prevents a click/caret move from leaving a stale count.
- **Guards and honesty.** Within the frozen evaluation suites, tested valid source words, identifiers, URLs/domains, emails, paths, common shell/PowerShell/REPL prompts, all-caps/acronyms, Russian abbreviations, common transliterations, and Kazakh or other non-Russian Cyrillic text are left alone. Two inline Russian-prose shell-argument probes (`ssh` and `cat`) remain a documented safe guard gap (missed protection, not text corruption), and rare edge cases remain outside the benchmarks; see [Known limitations](#known-limitations) and [evaluation.md](docs/benchmarks/evaluation.md).
- **Undo.** Use the editor's Undo immediately if LNG guesses wrong. Undo grouping depends on the application, and Undo does not switch the keyboard layout back.

## Evaluation summary

Full methodology, per-category tables, fresh-session ablation, review-fix verification and limitations are in [docs/benchmarks/evaluation.md](docs/benchmarks/evaluation.md), [docs/benchmarks/methodology.md](docs/benchmarks/methodology.md) and [docs/benchmarks/review-fixes-verification.md](docs/benchmarks/review-fixes-verification.md). Values are **recall / precision / FP rate**. “Fresh” resets the transient session prior for every row and is the primary metric; v8.1 has no session state. The final round-3 sealed run is **non-blind** (performed after independent review inspected earlier aggregates); the blind pre-review outputs are preserved as historical evidence and still contain 8 FPs.

| Suite | v8.1 dev | v9 dev fresh (seq) | v8.1 sealed | v9 sealed round-3 fresh (seq) | Pre-review blind sealed (historical, seq) |
| --- | --- | --- | --- | --- | --- |
| Main Tatoeba (88,000 rows) | 42.69% / 99.36% / 0.000% | **96.71% / 99.93% / 0.000%** (96.71% / 99.93% / 0.000%) | 42.80% / 99.39% / 0.000% | **96.58% / 99.93% / 0.000%** (96.58% / 99.93% / 0.000%) | 99.86% / 99.91% / 0.005% (2 FP) |
| Special authored suite | 48.72% / 99.39% / 0.024% | **97.48% / 99.86% / 0.000%** (97.48% / 99.86% / 0.000%) | 48.74% / 99.48% / 0.000% | **97.09% / 99.86% / 0.000%** (97.09% / 99.86% / 0.000%) | 99.72% / 99.67% / 0.073% (6 FP) |
| Informal/slang authored suite | 53.15% / 99.32% / 0.000% | **95.56% / 99.81% / 0.000%** (95.88% / 99.81% / 0.000%) | 55.81% / 98.96% / 0.088% | **94.93% / 99.81% / 0.000%** (95.46% / 99.81% / 0.000%) | 99.42% / 99.82% / 0.000% |

- **0 FPs** in every final dev suite/mode and every round-3 sealed suite/mode; precision is ≥99.81% everywhere.
- **Known target miss:** sealed informal fresh recall is **94.93%**, 0.07 percentage points below the 95% recall target (sequential 95.46% passes). The drop from earlier rounds reflects deliberate conservative abstentions added after independent review.
- **Review verification:** 387/389 probes pass (152/152 first-round, 70/70 round-2, 165/167 round-3). The 2 residual failures are safe guard gaps for inline Russian prose shell arguments (`Мы запустили ssh` / `Выполни cat`). Review round 3 verdict: “Ready for v9.0 release candidate with documented limitations”; the [round-3 addendum](docs/review/independent-review-round3-addendum.md) independently verified the final R3 micro-fix against the `7f24eae0…` manifest and **60/60 core tests** (389-probe split 387/389), and confirms the verdict stands. The addendum notes one pre-existing minor lowercase/Title `пп`/`Пп` English-context variant (`gg`/`Gg`; uppercase `ПП` safe) and the 2 inline shell-prose gaps.
- **Performance:** portable-core `lng-eval` over the 88,000-row main dev suite measured **25.82 µs/row minimum, ~35 µs/row median** on a shared Linux host; embedded tables total **1,180,251 bytes**. These are portable-core timings, not Windows end-to-end input latency; Linux core measurements/optimization notes are in [docs/benchmarks/performance.md](docs/benchmarks/performance.md) (historical pre-review snapshot with final round-3 figures noted at top).

## Privacy and appearance

Correction is off on a new profile. When enabled, the cross-app listener installs `WH_KEYBOARD_LL` and `WH_MOUSE_LL` hooks. It counts typing positions and passes all input through; the mouse hook only resets the run/serial on button/wheel events without reading or storing coordinates. No global sequence of key codes or typed text is kept. The UI Automation worker checks foreground, layout, editability, password status and a single collapsed selection, reads a bounded range at the caret (up to 200 UTF-16 units, including a bounded ~160-character preceding context window), and re-checks focus and range before replacing. Context is analyzed transiently; only a decaying numeric language prior (`f32`) stays in memory and is cleared when correction is disabled. LNG keeps no typing history, uses no clipboard, makes no network requests and writes no logs; both hooks and the listener are removed when correction is off or LNG exits. The practice window discards its contents on close; the optional Notepad++ plugin reads bounded preceding bytes from Scintilla transiently.

## Glass

**Glass refraction** is on by default with Windows transparency. The renderer bends a small color map behind the pill at the outer rim and again at the moving lens.

- **Per-column lifetime.** Every captured map column carries its own capture timestamp and a **480 ms TTL**. During its final **96 ms** it fades linearly to live translucent material. A stationary pill is driven through the fade by a one-shot timer schedule: a wake at fade start (**~384 ms** after capture) and bounded **~32 ms** fade ticks, stopping at expiry. There is no recurring timer and no idle wakeup when no frame is alive; the animation timer runs only while on-screen and unsettled, and the 24 ms layout poll only while a text field is authorized.
- **Failure handling.** If timer setup fails or the pill window is unavailable, the captured frame is dropped immediately to live fallback (and the pill hides if even that live redraw fails).
- **Capture rules.** Capture fails closed on display affinity: only windows whose `GetWindowDisplayAffinity` query succeeds and reports affinity 0 are sampled. Captures are limited to one monitor and never overlap the visible pill. Window-level move/show/hide events on the active foreground root, scroll/content-scroll events and foreground changes invalidate and recompose the map; caret/child churn does not. Leading strips keep a **4-cell margin** and older columns retain their original timestamps, so a leading-strip refresh never renews old pixels beyond their TTL.
- **Memory.** The map uses physical-pixel cells up to 262,144 cells (about 1 MiB), stays in memory and is discarded on hide. No screenshots are written. High contrast or disabled system transparency takes precedence. The renderer keeps 2×2 coverage sampling on small controls, DirectWrite edge alignment, premultiplied compositing, adaptive tint/shadow/transmission and suppression of redundant layered-window uploads when geometry and pixels are unchanged.

**Visual evidence is synthetic offline previews, not Windows desktop screenshots.** The v9 comparison images below were generated on Linux by `tools/render_preview` executing the real v9 optical/backdrop code (and v8.1 `glass.rs` from git) with synthetic backgrounds and block glyph masking; no GDI capture, DirectWrite, DWM, timers or Windows interactive checks are represented. See [v9-evidence/README.md](v9-evidence/README.md) for generation details, invariants and limitations. Windows desktop/interactive verification for v9 remains pending.

![Synthetic offline preview of v9 Liquid Glass refraction off vs on](v9-evidence/refraction-off-vs-on-v9.png)

<details>
<summary>More synthetic previews and v8.1 interactive references</summary>

![Synthetic offline comparison of v8.1 vs v9 refraction](v9-evidence/refraction-v81-vs-v9-dark.png)

![Synthetic offline TTL fallback preview](v9-evidence/fallback-after-ttl.png)

v8.1 interactive/visual references (not v9 evidence):

![Refraction comparison in light and dark themes (v8.1)](v81-evidence/refraction.png)

[Edge smoothing at several display scales (v8.1)](v81-evidence/edges.png)

</details>

## Compatibility and verification status

| Surface | v8.1 interactive fixtures | v9 verified by algorithms/tests/CI | v9 interactive Windows verification |
| --- | --- | --- | --- |
| Windows Edit / RichEdit | Verified in 8.1 (`v81-evidence/RESULTS.md`) | 60 core tests + Windows bin tests + engine/probe suites | **Not yet re-run for v9; pending** |
| Edge textarea / contenteditable | Verified in 8.1 | Core decision/context/guard tests; UIA paths unchanged | **Pending** |
| Qt 5 text widgets | Verified in 8.1 | Core decision tests; UIA paths unchanged | **Pending** |
| Practice window / Typing test | Verified in 8.1 | `practice.rs` tests in Windows bin suite | **Pending** |
| Notepad++ x64 plugin | Verified in 8.1 | Plugin example tests now run in CI (`cargo test --example lng_npp`) | **Pending** |
| Glass freshness / timers / DPI / multi-monitor | v8.1 visual/static evidence | Unit/synthetic tests (per-column TTL/fade, timer failure, affinity, invalidation, render replay) + synthetic offline previews | **Pending Windows runtime/visual checks** |
| Kazakh / other-Cyrillic, URL/shell/acronym/Russian-abbreviation guards | n/a or partial in 8.1 | Guard suites + 387/389 probes (2 safe gaps) | Not interactive-applicable |

**Windows integration notes.** Standard Windows Edit and RichEdit fields use native range replacement with undo support where available; other UI Automation providers use one Shift+Left and Unicode input batch, which depends on provider selection/input behavior and has an acknowledged focus race. Higher-integrity apps, games, consoles, remote sessions, custom editors and apps that withhold accessibility data may not work; no elevation is requested. For Notepad++ x64, close the editor, copy the included `plugins/LNG` folder into its `plugins` directory and reopen a UTF-8 Normal Text tab. Scintilla uses its dedicated plugin path.

## Build and test

Use stable Rust for x64 Windows MSVC, the Visual Studio C++ build tools and the Windows SDK.

```powershell
pwsh -File scripts/build.ps1
cargo test --locked --release --bin lng
cargo test --locked --release --example lng_npp
cargo test --locked --release -p lng-core
pwsh -File scripts/package.ps1
```

The portable core and evaluator also build and test on Linux or macOS without Windows:

```bash
cargo test --locked --manifest-path crates/lng-core/Cargo.toml --release
cargo build --locked --manifest-path crates/lng-core/Cargo.toml --release --bin lng-eval
```

The application is `target/release/lng.exe`; the plugin is `target/release/examples/lng_npp.dll`. `scripts/package.ps1` writes `target/dist/LNG-v9.0-Windows-x64.zip` (containing `lng.exe`, `plugins/LNG/LNG.dll`, `V9.md`, `THIRD-PARTY-NOTICES.txt` and `SHA256SUMS`) plus its `.sha256`. Language tables and evaluation datasets are regenerated at build/research time with Python 3's standard library (plus Node only for the legacy 8.1 trigram script); the application does not need Python, Qt, Node or a web runtime. CI test groups: **60** core tests, **141** Windows bin tests, and **16** tests in the plugin example run (`cargo test --locked --release --example lng_npp`, covering 4 plugin-specific tests plus 12 shared correction-module tests); review/probe harnesses live outside the repository.

## Known limitations

- **Sealed informal fresh recall is 94.93%**, 0.07 points below the 95% target (sequential 95.46% passes). Recall dropped from earlier rounds because round-2/round-3 hardening deliberately abstains on single-letter/empty-context and ambiguous cases to avoid text corruption.
- **Sealed evaluation is non-blind.** Round-3 fixes were informed by independent review of earlier aggregates/results; the pre-review blind sealed outputs (8 FPs) remain preserved as historical evidence and no sealed data was used for tuning before the blind run. Fresh-session results are primary; sequential results retain cross-row session carry-over and are reported as an ablation.
- **Probe verification is 387/389.** Two inline Russian-prose shell-argument probes (`ssh`, `cat`) remain safe guard gaps (missed correction, not corruption). The round-3 addendum independently verified the final micro-fix (manifest `7f24eae0…` matches; 60 core tests); it also notes a pre-existing minor lowercase/Title `пп`/`Пп` English-context variant (`gg`/`Gg`; uppercase `ПП` safe), not a regression.
- **Residual wrong changes** within the suites are trailing punctuation-key/stretch ambiguity (`.`/`ю`, `,`/`б`, multi-dot); precision/FP targets pass with 0 FPs in final dev and round-3 sealed runs.
- **Windows interactive verification is pending:** v9 Windows CI compiles and runs unit/regression tests, but interactive Pause/context/short-word behavior, glass timers/fade/DPI/multi-monitor rendering, Edge/Notepad++/Qt/practice hosts and undo grouping were not re-run interactively; `v9-evidence/` images are synthetic offline renders.
- **Other limits:** isolated 1–2 letter ambiguity, mixed-language intent/loanwords, unseen slang, rare names/abbreviations, UIA provider coverage, focus races on injected input, only standard US/Russian layout pair, shared numeric session prior across fields, no per-app rules/undo-learning/optional Windows spellchecker/IME guard. No top-level project `LICENSE` file has been decided yet.

See [the v8.1 guide](V81.md), [v8.1 verification and interactive fixtures](v81-evidence/RESULTS.md), [release candidate checklist](docs/release/v9.0-release-candidate.md), [release-fix verification](docs/benchmarks/review-fixes-verification.md), [round-1](docs/review/independent-review.md)/[round-2](docs/review/independent-review-round2.md)/[round-3](docs/review/independent-review-round3.md) reviews, [third-party credits](THIRD-PARTY-NOTICES.txt) and [v9 evidence notes](v9-evidence/README.md).
