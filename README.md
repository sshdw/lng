<div align="center">

# LNG

**Switch keyboard layouts where you type.**

![LNG switching between EN, RU and KZ on a patterned test background](v81-evidence/LNG-v8.1.gif)

[Download for Windows x64](https://github.com/sshdw/lng/releases/latest) · [User guide](V9.md) · [Development log](docs/V9-DEVLOG.md) · [v8.1 test results](v81-evidence/RESULTS.md)

</div>

> **Release status:** v9.0.0 is the Windows x64 release candidate on `feature/lng-v9-intelligent-correction` (draft PR #2). Final dev/sealed evaluation results are published in [docs/benchmarks/evaluation.md](docs/benchmarks/evaluation.md) with methodology in [docs/benchmarks/methodology.md](docs/benchmarks/methodology.md); the verified `LNG-v9.0-Windows-x64.zip` archive and SHA-256 checksum are recorded in [docs/release/v9.0-release-candidate.md](docs/release/v9.0-release-candidate.md) and will be attached to the release after approval. The download link above remains `releases/latest` until v9.0 is published. The 8.1 user guide and evidence remain unchanged in [V81.md](V81.md) and [v81-evidence](v81-evidence/RESULTS.md) for rollback reference.

LNG puts a small keyboard layout switcher next to the text caret. Click a language or drag the active lens and release. Your editor keeps focus. The switcher follows Windows layout changes and disappears when you leave the field.

## Get started

1. Download `LNG-v9.0-Windows-x64.zip` from [Releases](https://github.com/sshdw/lng/releases) and extract it. The executable and optional plugin are unsigned. (The v9.0 archive is published after final evaluation, CI packaging and checksum verification; `releases/latest` remains the 8.1 build until then.)
2. Quit any earlier LNG instance from the notification area. Run `lng.exe` and click a text field. LNG uses the layouts already installed in Windows.
3. Right-click the LNG tray icon to pick **Glacier**, **Jade**, **Iris** or **Windows accent**. You can also toggle refraction, turn on automatic correction and choose whether LNG starts with Windows.

## Fix a word typed in the wrong layout

With both US English and Russian installed, turn on **Auto-correct EN ↔ RU across apps** in the tray. Open **Typing test…**, type an example and press **Space**.

| Current layout | You type | LNG replaces it with | Next layout |
| --- | --- | --- | --- |
| EN | `ghbdtn` | привет | RU |
| EN | `cgfcb,j` | спасибо | RU |
| EN | `[jhjij` | хорошо | RU |
| EN | `ghbdtttn` | привееет | RU |
| RU | `руддщ` | hello | EN |

LNG 9 replaces the 8.1 presence-only detector with a portable `lng-core` engine: frequency-ranked English and Russian lexicons, smoothed character trigram models, physical-layout mapping for punctuation keys, bounded sentence-context estimation, repeated-letter normalization for scoring and common-transliteration protection. Eligible words are 1–33 characters. Short words can be corrected when the surrounding sentence supports them (`z` → `я`, `lf` → `да`, `yt` → `не`, `ytn` → `нет` in Russian context), and informal/slang vocabulary from LNG's curated lists and the frequency model is recognized without rewriting ordinary valid words or stretched spellings (the output keeps the typed length, so `ghbdtttn` becomes `привееет`). Correction pairs only standard US English and Russian layouts; Kazakh and all other layouts remain manual-switching only, and Kazakh or other non-Russian Cyrillic text is protected from correction.

**Manual check.** With auto-correct enabled and no modifier keys held, press **Pause/Break** with the caret at the end of a word. LNG checks the word immediately before the caret and replaces it in place without adding a space. The cross-app listener supports this manual trigger; the Typing test and Notepad++ plugin use Space only.

Use the editor's Undo if LNG guesses wrong. Undo grouping depends on the app. The test window discards its contents when closed. Other layouts, including KZ, remain available for manual switching. Valid source words, mixed-case or mixed-script identifiers, digits, URLs, domains, emails, paths, protected technical terms, Kazakh text and common Russian transliterations (`privet`, `kak`, `spasibo`, …) are left alone. Unusual names and unseen informal words can still be missed or misclassified.

**Compatibility.** Verified in 8.1 with Windows Edit and RichEdit controls, Edge text areas and editable HTML, and Qt 5 text widgets; 9.0 keeps the same Windows replacement paths and adds bounded context reads, with interactive re-verification tracked in the development log. For Notepad++ x64, close the editor, copy the included `plugins/LNG` folder into its `plugins` directory and reopen a UTF-8 Normal Text tab. Some custom, elevated and remote editors cannot expose a reliable text range. LNG skips the correction in those cases.

## Privacy, appearance and glass

Correction is off on a new profile. When enabled, a Windows keyboard callback counts consecutive typing positions (up to 33) and detects Space, or a manual Pause/Break request. LNG checks a short range around the caret in supported editable controls (up to 200 UTF-16 units, including up to 160 characters of preceding context). Context is analyzed transiently; only a small decaying numeric language prior stays in memory. LNG skips password and read-only fields, uses no clipboard, stores no typing history and needs no network access. The optional plugin reads bounded preceding bytes from Scintilla transiently for the same engine.

Glass refraction uses a small in-memory color sample from behind the switcher. Captured backdrop pixels are perishable in v9: a frame is used for at most 480 ms, fades during the final 96 ms and is replaced by live translucent material through a one-shot timer. Foreground changes, window move/hide/show and scroll/content-scroll events invalidate the frame earlier; captures never overlap the visible pill and are limited to one monitor. The color map uses physical-pixel cells up to 262,144 cells (about 1 MiB), stays in memory and is discarded on hide. No screenshots are written. A stationary pill no longer keeps stale pixels beyond the frame lifetime; video, canvas and other content without scene events are bounded by that lifetime. Disable **Glass refraction** in the tray to stop background sampling. Windows transparency and high-contrast settings take precedence.

The renderer keeps 2×2 coverage sampling on small controls, DirectWrite edge alignment, premultiplied glass compositing and adaptive tint on busy backgrounds. Redundant layered-window uploads are suppressed when geometry and pixels are unchanged. The 8.1 visual references below remain the baseline until v9 Windows evidence is produced:

<details>
<summary>Compare refraction and edge smoothing</summary>

The native renderer draws the same synthetic stripe with refraction off and on.

![Refraction comparison in light and dark themes](v81-evidence/refraction.png)

[Edge smoothing at several display scales](v81-evidence/edges.png)

</details>

## Build and test

Use stable Rust for x64 Windows MSVC, the Visual Studio C++ build tools and the Windows SDK.

```powershell
pwsh -File scripts/build.ps1
cargo test --locked --release --bin lng
cargo test --locked --release -p lng-core
pwsh -File scripts/package.ps1
```

The portable core and evaluator also build and test on Linux or macOS without Windows:

```bash
cargo test --locked --manifest-path crates/lng-core/Cargo.toml --release
cargo build --locked --manifest-path crates/lng-core/Cargo.toml --release --bin lng-eval
```

The application is `target/release/lng.exe`. The packaging script includes the optional plugin, `V9.md`, notices and SHA-256 checksums in `target/dist`. Language tables and evaluation datasets are regenerated at build/research time with Python 3's standard library (plus Node only for the legacy 8.1 trigram script); the application does not need Python, Qt, Node or a web runtime.

See the [v9 user guide](V9.md), [development log](docs/V9-DEVLOG.md), [evaluation results](docs/benchmarks/evaluation.md), [evaluation methodology](docs/benchmarks/methodology.md), [performance audit](docs/benchmarks/performance.md), [release candidate checklist](docs/release/v9.0-release-candidate.md), [v8.1 guide](V81.md), [v8.1 verification and interactive fixtures](v81-evidence/RESULTS.md) and [third-party credits](THIRD-PARTY-NOTICES.txt).
