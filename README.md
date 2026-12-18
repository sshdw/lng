<div align="center">

# LNG

**Switch keyboard layouts where you type.**

![LNG switching between EN, RU and KZ on a patterned test background](v81-evidence/LNG-v8.1.gif)

[Download for Windows x64](https://github.com/sshdw/lng/releases/latest) · [User guide](V81.md) · [Test results](v81-evidence/RESULTS.md)

</div>

LNG puts a small keyboard layout switcher next to the text caret. Click a language or drag the active lens and release. Your editor keeps focus. The switcher follows Windows layout changes and disappears when you leave the field.

## Get started

1. Download `LNG-v8.1-Windows-x64.zip` from [Releases](https://github.com/sshdw/lng/releases) and extract it. The executable and optional plugin are unsigned.
2. Quit any earlier LNG instance from the notification area. Run `lng.exe` and click a text field. LNG uses the layouts already installed in Windows.
3. Right-click the LNG tray icon to pick **Glacier**, **Jade**, **Iris** or **Windows accent**. You can also toggle refraction and choose whether LNG starts with Windows.

## Fix a word typed in the wrong layout

With both US English and Russian installed, turn on **Auto-correct EN ↔ RU across apps** in the tray. Open **Typing test…**, type an example and press **Space**.

| Current layout | You type | LNG replaces it with | Next layout |
| --- | --- | --- | --- |
| EN | `ghbdtn` | привет | RU |
| EN | `cgfcb,j` | спасибо | RU |
| RU | `руддщ` | hello | EN |

Use the editor’s Undo if LNG guesses wrong. Undo grouping depends on the app. The test window discards its contents when closed. Other layouts, including KZ, remain available for manual switching.

**Compatibility.** Verified with Windows Edit and RichEdit controls, Edge text areas and editable HTML, and Qt 5 text widgets. For Notepad++ x64, close the editor, copy the included `plugins/LNG` folder into its `plugins` directory and reopen a UTF-8 Normal Text tab. Some custom, elevated and remote editors cannot expose a reliable text range. LNG skips the correction in those cases.

## Privacy and appearance

Correction is off on a new profile. When enabled, a Windows keyboard callback counts consecutive typing positions and detects Space. LNG checks a short range around the caret in supported editable controls. It skips password and read-only fields, uses no clipboard, stores no typing history and needs no network access.

Glass refraction uses a small in-memory color sample from behind the switcher. It updates as the switcher appears and moves. A stationary lens does not track every frame of a video. Disable **Glass refraction** in the tray to stop background sampling. Windows transparency and high-contrast settings take precedence.

<details>
<summary>Compare refraction and edge smoothing</summary>

The native renderer draws the same synthetic stripe with refraction off and on.

![Refraction comparison in light and dark themes](v81-evidence/refraction.png)

[Edge smoothing at several display scales](v81-evidence/edges.png)

</details>

## Build and test

Use stable Rust for x64 Windows MSVC, the Visual Studio C++ build tools and the Windows SDK.

```powershell
cargo build --locked --release --bin lng --example lng_npp
cargo test --locked --release --bin lng
pwsh -File scripts/package.ps1
```

The application is `target/release/lng.exe`. The packaging script includes the optional plugin, guide, notices and SHA-256 checksums in `target/dist`.

See [implementation notes](V81.md), [verification and interactive fixtures](v81-evidence/RESULTS.md) and [third-party credits](THIRD-PARTY-NOTICES.txt).
