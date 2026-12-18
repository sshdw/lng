# LNG 8.1 verification

The interactive tests below used the local 8.1 build. For distribution the same application code was rebuilt with versioned package metadata and local paths removed from Rust diagnostics. The release ZIP has a separate SHA-256 file. The SHA256SUMS file inside the ZIP covers the executable, optional plugin, guide and notices.

## Observations

- 71 release tests passed. The detector recovered 331 of 427 reversed words on the existing development set, up from 271. No changes to correct inputs were observed on that set. This is a calibration result, not a guarantee for unseen words.
- Real foreground fixtures received synthetic keystrokes in separate processes. Standard single-line and rich text fields corrected and switched layout. The single-line field also passed RU to EN. Undo restored the original in all three cases. Read-only, password, ordinary text, midword, immediate subsequent typing and KZ guard tests passed. See final-apps.txt.
- A disposable Microsoft Edge profile opened local fixtures. Both a textarea and a contenteditable element corrected the EN example and switched to Russian. The password field remained unchanged on EN. The Qt 5.15.2 QTextEdit and QLineEdit controls both corrected and switched layout. This does not establish compatibility with all sites or customized Qt and Electron applications. No personal chat was tested.
- The separate native practice window and Notepad++ plugin passed both directions, undo, disabled preference, KZ, mixed case and protected token tests via synthetic WM_CHAR. See final-hosts.txt and qt.txt.
- The private-desktop smoke test verified launch, duplicate suppression and shutdown. That unswitched desktop did not show a synthetic edit. The foreground host tests separately verified actual pill visibility. The isolated process used 4,182,016 private resident bytes after the widget test. This single measurement is not a sustained usage benchmark.
- At 125% scaling, the sum of squared channel errors for a glass-only test against an 8× reference fell from 2,162,871 to 24,816. See edges.png for native size and magnified comparison. Composition with the synthetic map at 120 DPI over 1,000 frames took 2.424 ms median, 2.781 ms p95, excluding OS presentation, background sampling and UI Automation. The small-size 2×2 pass costs more CPU during animation. It releases its scratch buffer on hide.
- refraction.png compares two renders of the same artificial stripe. The GIF is a scripted animation by the native renderer. Neither is a desktop recording. The memory-DC tests also verify displacement, disjoint map updates and the transparent fallback.

## Reproduction

Build using V81.md. For image output create v81-evidence/frames and set LNG_PROOF to its absolute path before running the test binary with --nocapture. Run motion.ps1 to encode the resulting animation.

Close LNG before interactive fixtures, turn on the preference first and leave the desktop free during synthetic input. Use PowerShell 7 in STA mode and pass -Bin pointing to your unpacked executable to check-global.ps1. Add -Edge for an isolated local browser test. The -QtOnly variant uses uv, Python 3.12 and PyQt5 5.15.11 installed under target/qt-fixture. check-hosts.ps1 -WithNpp expects an unpacked release and a clean portable Notepad++ x64 at target/npp-clean. It copies the plugin into that disposable host and restores the previous preference on exit.
