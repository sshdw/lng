# LNG v10 External References (R1 Research Snapshot)

Accessed: **2026-12-19** (all sources below). Scope: external research that
informed LNG v10 behavioral requirements and design. This is a research and
attribution-constraint register, not legal advice and not an outbound license
for LNG (outbound licensing is unresolved; see `THIRD-PARTY-NOTICES.txt` and
`docs/PROVENANCE.md`).

**Allowed-use key**

- **Behavioral only** — may be read to understand behavior, risks or public
  API contracts and then expressed as original LNG requirements/code. Do not
  copy, translate or port code, tables, word lists, models/weights, assets or
  tests into LNG, and do not redistribute page text or documentation excerpts
  without checking its terms.
- **Data-compatible (conditional)** — may be used as data only if the stated
  license conditions (attribution, change notice, share-alike, notice text,
  legal review) are met and provenance is recorded in
  `docs/PROVENANCE.md`. **No such external data is currently shipped** in LNG
  10.0.0-rc.1; shipped data is Tatoeba CC BY 2.0 FR / CC0 plus original LNG
  lists (see `docs/PROVENANCE.md`).
- **Prohibited for reuse** — no code/data/model/asset reuse; observe behavior
  at most.

No competitor code, tables, models, assets or tests were copied during R1
research. Plugin/implementation rules are in `docs/research/CLEAN_ROOM.md`.

## 1. Product behavior references

| ID | Source | URL | Accessed | Displayed license | Allowed use | Key constraints / behavioral takeaways |
|---|---|---|---|---|---|---|
| P1 | KeySwitch (v0.84.1, 2026-12-19) | `https://github.com/olegius88/keyswitch`<br>`https://github.com/olegius88/keyswitch/blob/main/docs/user-guide.en.md`<br>`https://github.com/olegius88/keyswitch/releases/tag/v0.84.1`<br>`https://github.com/olegius88/keyswitch/issues/81` | 2026-12-19 | **GPL-3.0-or-later** (repo LICENSE GPL-3.0; README badge GPL-3.0-or-later) | Behavioral only; no code/models/tables | Strong copyleft; KSLM/ortho/context models and Onboard GPL-3+ training data must not be copied. Behavior: triggers at space, unambiguous punctuation, or 0.7 s idle; ambiguous layout keys buffered; short-word minimum configurable, not a blanket ban; early prefix switching 4–12 chars (min 4), abstains when unsure, dropped if field lags (Chromium/Electron); rules (double `Pause`, dialog match/starts/contains, case, convert/keep, saved on OK/Enter) outrank model; auto "keep" rule when converted word erased ≥0.6 s after conversion and retyped unchanged; first word after manual layout switch protected. Risks: ~9 keys/s ≈1% char/space shift; phrase-initial 1–2-letter RU function words skipped; open blank-settings bug #81. |
| P2 | Mahou (`iamkarlson/Mahou`; original `BladeMight/Mahou` returns 404) | `https://github.com/iamkarlson/Mahou`<br>`https://github.com/BladeMight/Mahou` (404) | 2026-12-19 | **GPL-2.0** | Behavioral only; no code/dictionaries (`AS_dict.txt`)/assets | GPL-2.0 copyleft; `iamkarlson/Mahou` is the current replacement repo. Behavior: selected-layout/Cycle switching, CapsLock single-key switch, snippets, `Pause`/`Shift+Pause`/`Scroll` hotkeys; layout switch retried 3×50 ms; Win+Space emulation for Metro/UWP; modifiers released then re-pressed; text-only clipboard backup/restore; reset by deleting `Mahou.ini`. Risks: no hook-install validation/auto-rehook; non-text clipboard data can be lost. |
| P3 | Switcher (Yavasilek) | `https://github.com/yavasilek/Switcher` | 2026-12-19 | **MIT** | Behavioral only (do not copy code/tables without review; its notices credit Mahou GPL-2.0 ideas) | Created 2026-06-28, little external validation. Behavior: caution profiles; short-word map `yf→на`, `yt→не`, `ща→of` (shows slang false-positive risk); releases modifiers before replacement; clipboard fallback + restore; hook auto-recovery after idle; best-effort password guard; exclusions. Risks: new/unvalidated; clipboard races. |
| P4 | Ghbdtn (v0.2.13, 2026-11-30) | `https://github.com/Laex/Ghbdtn` | 2026-12-19 | **MPL-2.0** | Behavioral only; no code/tables/word-frequency tiers/tests | MPL-2.0 file-level copyleft. Behavior: compares typed word vs other-layout reading via letter n-grams/frequent words (cautious/balanced/aggressive); triggers space/Enter/Tab/punctuation/+- (layout-letter punctuation deferred); early mode off by default (3–8 chars, default 4; double Left Shift cancels); converts short function words with next word and mixed tokens (`dev-c,jhrf`→`dev-сборка`); per-app stem learning threshold 3; excludes `cmd.exe`, `powershell.exe`, `wt.exe`, `putty.exe`; caret hint via UIA worker. Limits: ≥9 keys/s ≈1/100 char shift; elevated windows blocked. |
| P5 | Yandex Punto Switcher | `https://yandex.ru/soft/punto/win/index`<br>`https://yandex.ru/support2/punto-win/ru/features/autoswitch`<br>`https://yandex.ru/support2/punto-win/ru/support/troubleshooting`<br>`https://yandex.ru/support2/punto-win/ru/settings/indicator`<br>`https://yandex.ru/support2/punto-win/ru/settings/exception`<br>`https://yandex.ru/legal/desktop_software_agreement/` | 2026-12-19 | **Proprietary** (freeware; Yandex desktop software agreement/EULA) | Behavioral only; no code/assets/branding | Rules: contains/starts/exact, case-sensitive, convert/keep; exceptions; proposes rule after N undos; standard password fields skipped, nonstandard ones may switch if word lacks digits/mixed case/punctuation (arrow cancels); single-key switch on short Ctrl/Shift/CapsLock/Alt/Space (RU/EN only); "single layout" across apps; floating on-top clickable indicator. Risks/constraints: conflicts with other switchers/Office auto-layout; consoles/Telegram/WhatsApp/JetBrains/CAD often need exclusions; elevated apps need equal privilege; conversion uses Ctrl+C/V; games may see high CPU. |
| P6 | AML Maple (v7.38 build 914; archived 2024-10-06) | `https://web.archive.org/web/20241006205622/http://www.amlpages.com/amlmaple.shtml`<br>`https://amlpages.com/amlmaple.shtml` (live page HTTP 500) | 2026-12-19 | **Proprietary** (archived; $29 at the time) | Behavioral only; no code/assets | Archive snapshot only; live page returns HTTP 500 and 2024 compatibility claims are unverified in 2026. Behavior: changes text-caret color and shows language at/below caret (configurable width); optional pointer indicator; CapsLock/NumLock state; claimed most windowed/console apps and 26+ languages. |

## 2. Windows API documentation (Microsoft Learn)

Microsoft Learn pages displayed no open-source license on access; treat them
as **public API documentation, behavioral/API reference only** — do not
redistribute page text or code samples; write original LNG code against the
documented contracts. All URLs returned HTTP 200 on 2026-12-19.

| ID | Topic | URLs | Displayed license | Allowed use | Key constraints / behavioral takeaways |
|---|---|---|---|---|---|
| W1 | UI Automation: TextPattern / TextPattern2 / threading | `https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nn-uiautomationclient-iuiautomationtextpattern`<br>`https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nn-uiautomationclient-iuiautomationtextpattern2`<br>`https://learn.microsoft.com/en-us/windows/win32/api/uiautomationclient/nf-uiautomationclient-iuiautomationtextpattern2-getcaretrange`<br>`https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-threading` | No license displayed | Behavioral/API reference only | TextPattern exposes selection and `RangeFromPoint`; TextPattern2 adds a zero-length caret range only if the provider implements it. `GetCaretRange` sets `isActive=FALSE` when the control lacks keyboard focus, so its caret may differ from the system caret; get bounds from the range. Make UIA calls (including event add/remove) on a windowless MTA thread; never block UI/hook thread; handle stale elements, slow/hung providers and unsupported patterns. |
| W2 | WinEvents / hooks / input injection | `https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwineventhook`<br>`https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc`<br>`https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowshookexw`<br>`https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput` | No license displayed | Behavioral/API reference only | `SetWinEventHook` out-of-context + `WINEVENT_SKIPOWNPROCESS`; caller needs a message loop; events arrive there and may reenter (queue/defer, unhook on exit). Low-level keyboard hook needs a message loop on installing thread, must be fast; exceeding `LowLevelHooksTimeout` (max 1000 ms on Win10 1709+) silently removes it on Win7+ → watchdog/re-hook. `SendInput` is UIPI-filtered (no injection into higher-integrity windows) and failure is not identifiable from return value/`GetLastError`. |
| W3 | TSF / language and layout changes | `https://learn.microsoft.com/en-us/windows/win32/tsf/text-services-framework`<br>`https://learn.microsoft.com/en-us/windows/win32/api/msctf/nn-msctf-itftextlayoutsink`<br>`https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itftextlayoutsink-onlayoutchange`<br>`https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itfcontextview-gettextext`<br>`https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-inputlangchange`<br>`https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-inputlangchangerequest` | No license displayed | Behavioral/API reference only | TSF is COM for TSF-enabled apps only; `OnLayoutChange` gives `TF_LC_CHANGE`; `GetTextExt` may return `TS_E_NOLAYOUT`/`TF_E_NOLOCK`/zero rect (not a universal caret API). `WM_INPUTLANGCHANGE` reaches the topmost affected window (pass to `DefWindowProc`); transient LCIDs `0x2000`/`0x2400` are not durable; IME profile changes may skip it (use `ITfActiveLanguageProfileNotifySink`). `WM_INPUTLANGCHANGEREQUEST` is posted and rejectable; verify actual HKL with bounded retries. |
| W4 | DPI, layered overlay, DirectComposition/Direct2D, materials/accessibility | `https://learn.microsoft.com/en-us/windows/win32/hidpi/high-dpi-desktop-application-development-on-windows`<br>`https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setprocessdpiawarenesscontext`<br>`https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged`<br>`https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features`<br>`https://learn.microsoft.com/en-us/windows/win32/winmsg/extended-window-styles`<br>`https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow`<br>`https://learn.microsoft.com/en-us/windows/win32/directcomp/directcomposition-portal`<br>`https://learn.microsoft.com/en-us/windows/win32/api/dcomp/nf-dcomp-idcompositiondevice-createtargetforhwnd`<br>`https://learn.microsoft.com/en-us/windows/win32/api/dcomp/nf-dcomp-idcompositiondevice-checkdevicestate`<br>`https://learn.microsoft.com/en-us/windows/win32/api/d2d1/nn-d2d1-id2d1hwndrendertarget`<br>`https://learn.microsoft.com/en-us/windows/apps/design/style/mica`<br>`https://learn.microsoft.com/en-us/windows/apps/design/style/acrylic`<br>`https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-systemparametersinfow` | No license displayed | Behavioral/API reference only | PerMonitorV2 via manifest before any HWND (later calls fail `ERROR_ACCESS_DENIED`); handle `WM_DPICHANGED` suggested rect. Layered overlay: `WS_EX_LAYERED` (not with `CS_OWN*`/`CS_CLASSDC`), invisible until `UpdateLayeredWindow`/`SetLayeredWindowAttributes`; add `WS_EX_TRANSPARENT\|WS_EX_NOACTIVATE\|WS_EX_TOOLWINDOW\|WS_EX_TOPMOST`. DComp: Windows.UI.Composition preferred on Win10+; own-process HWND, max two layers/window; DXGI device loss sends `WM_PAINT` → `CheckDeviceState`, recreate. D2D `HwndRenderTarget`: `D2DERR_RECREATE_TARGET` → recreate; resize to pixel size. Honor `SPI_GETCLIENTAREAANIMATION`, `SPI_GETUIEFFECTS`, `SPI_GETHIGHCONTRAST`. |

## 3. Browser / terminal compatibility references

| ID | Source | URL | Accessed | Displayed license | Allowed use | Key constraints / behavioral takeaways |
|---|---|---|---|---|---|---|
| B1 | Chromium UIA / caret sources | `https://chromium.googlesource.com/chromium/src/+/main/docs/accessibility/browser/uiautomation.md`<br>`https://chromium.googlesource.com/chromium/src/+/main/ui/accessibility/platform/ax_platform_node_textprovider_win.cc`<br>`https://chromium.googlesource.com/chromium/src/+/main/ui/accessibility/platform/ax_system_caret_win.cc` | 2026-12-19 | **BSD-style Chromium licenses** | Behavioral only; no code copied | Chromium exposes selection/`RangeFromPoint`, not `GetCaretRange`; emits `OBJID_CARET` events in physical pixels; omnibox is a leaf text field and single-click auto-selection is not intentional. |
| B2 | Electron docs and issues | `https://www.electronjs.org/docs/latest/api/app` (`accessibilitySupportEnabled`)<br>`https://github.com/electron/electron/pull/55334`<br>`https://github.com/electron/electron/issues/52124` | 2026-12-19 | **MIT** (project/docs) | Behavioral only; no code copied | Electron AX is off by default and enabling it can hurt performance; Chromium/Qt fields may report unsupported until their AX tree is up. PR #55334 (open) reports content-view interception of Windows AX hit-tests; #52124 reports hidden windows stranding foreground/AX focus (closed not planned). |
| B3 | Windows Terminal UIA | `https://github.com/microsoft/terminal/issues/17579`<br>`https://github.com/microsoft/terminal/issues/21028`<br>`https://github.com/microsoft/terminal/blob/main/src/types/UiaTextRangeBase.cpp`<br>`https://github.com/microsoft/terminal/blob/main/src/types/ScreenInfoUiaProviderBase.cpp` | 2026-12-19 | **MIT** | Behavioral only; no code copied | TextPattern `GetSelection` returns cursor position when nothing is selected; bounding rects are empty for degenerate/offscreen ranges; cursor may lag. #17579 (`RangeFromPoint` freeze, 2024, closed); #21028 (Korean IME caret jump under TSF inline composition, open Dec 2026). |

## 4. Apple Human Interface Guidelines (Liquid Glass and accessibility)

| ID | Source | URL | Accessed | Displayed license | Allowed use | Key constraints / behavioral takeaways |
|---|---|---|---|---|---|---|
| A1 | Apple HIG: Materials, Accessibility, Motion | `https://developer.apple.com/design/human-interface-guidelines/materials`<br>`https://developer.apple.com/design/human-interface-guidelines/accessibility`<br>`https://developer.apple.com/design/human-interface-guidelines/motion` | 2026-12-19 | **Apple copyright** (proprietary documentation) | Behavioral only; no text/code/assets copied | Liquid Glass is a functional layer for controls/navigation, not content; use sparingly. *Regular* blurs/adjusts luminosity for legibility; *clear* is only for rich media and may need ~35% dim over bright content; variants adapt to Reduce Transparency/Increase Contrast. Text/icon contrast 4.5:1 up to 17 pt, 3:1 at 18 pt or bold; never rely on color alone; tint sparingly; motion purposeful/optional, avoid peripheral/gratuitous motion, prefer fades. Liquid Glass is Apple-specific (no official CSS for Windows); do not copy Apple assets. |

## 5. Usage-vocabulary sources (observed 2026-12-19)

These sources informed behavioral vocabulary requirements only. None of their
text was copied into `tools/slang_*.txt`, embedded tables or committed
benchmarks. Reuse as data requires the conditions below.

| ID | Source | URL | Accessed | Displayed license | Allowed use | Key constraints / behavioral takeaways |
|---|---|---|---|---|---|---|
| V1 | Wiktionary (Russian and English entries) | `https://ru.wiktionary.org/wiki/<term>`<br>`https://en.wiktionary.org/wiki/<term>`<br>Representative checked pages on 2026-12-19: `.../wiki/кринж`, `.../wiki/хз`, `https://en.wiktionary.org/wiki/lol` | 2026-12-19 | **CC BY-SA 4.0** | Behavioral only unless attribution + share-alike + change notice and legal review; not used in shipped data | Entries revised 2025–2026. RU coverage is uneven: has хз, спс, пж, ок, ща, бля, plus кринж, вайб, краш, имба, фидить, тильт, абуз, буст; no RU entry for мб; чд only "94"; сап not "привет". Never convert/expand slang unconditionally (`ща→of`, `рш↔hi`, `пп↔gg`, `ок↔jr` are layout traps). Keep English chat slang (`hi`, `lol`, `wtf`, `idk`, `ngl`, `fr`, `bruh`, `gg`, `afk`) as typed; do not map Russian-layout `рш/дод/цет/швл/тпд/ак/икгр/пп/фал` to slang without strong context. |
| V2 | Kaikki (Wiktionary-derived dictionary extracts) | `https://kaikki.org/dictionary/Russian/index.html`<br>`https://kaikki.org/dictionary/English/index.html` | 2026-12-19 | **Wiktionary-derived; treat as CC BY-SA 4.0** (verify notices/derivative terms) | Behavioral only unless attribution + share-alike + change notice and legal review; not used in shipped data | Site states no separate license; derivative/attribution terms must be verified before any ingestion. Share-alike data must be isolated from LNG's outbound-license decision. |
| V3 | Unicode CLDR `kk` (Kazakh) | `https://www.unicode.org/cldr/charts/latest/summary/kk.html` | 2026-12-19 | **Unicode License v3** | Data-compatible with copyright/permission notice and Unicode terms; not used in shipped data | `kk` main alphabet includes ә ғ қ ң ө ұ ү һ і. Behavioral rule: back off if locale/layout is `kk-KZ`, token has Kazakh letters, Kazakh context cues exist, or code-switching occurs (e.g. сәлем, қалай, рақмет, жақсы, маған); protect Kazakh Latin too. |
| V4 | GitHub Docs glossary | `https://docs.github.com/en/get-started/learning-about-github/github-glossary` | 2026-12-19 | **CC BY 4.0** | Data-compatible with attribution/change notice; behavioral only unless attributed; not used in shipped data | Attests commit, pull request, issue, merge conflict, GitHub Actions. Borrowed Russian forms to protect/recognize contextually: коммит, пуш, ишью, мердж, ребейз, форк, билд, деплой, баг, фича, релиз, API, LLM, RAG, промпт, токен, агент. |
| V5 | Wikipedia: Glossary of video game terms; Internet slang | `https://en.wikipedia.org/wiki/Glossary_of_video_game_terms`<br>`https://en.wikipedia.org/wiki/Internet_slang` | 2026-12-19 | **CC BY-SA 4.0** | Behavioral only unless attribution + share-alike + change notice and legal review; not used in shipped data | Attests AFK, GG, clutch, ace, smurf, feed, tilt, frag, ban; Russian adaptations (саппорт, фидить, etc.) and context-only forms (мид, ростер, клатч, пик/банить, спрей, хедшот, керри/карри). Polysemy guards: карри (food only), клатч (handbag only). |
| V6 | Gramota "Слово года 2026" | `https://slovogoda.gramota.ru/` | 2026-12-19 | **All rights reserved** | Behavioral only; no copying | 2026 shortlist: ИИ-агент, иишка, дата-центр, вайбкодинг, генерить, воздухан, прайм-эра, тревожник (2025 зумер; 2024 вайб). |
| V7 | American Dialect Society, "2025 Word of the Year Is Slop" (2026-01-09) | `https://americandialect.org/2025-word-of-the-year-is-slop/` | 2026-12-19 | **All rights reserved** | Behavioral only; no copying | 2025 word "slop" (AI slop), announced 2026-01-09. |

**Behavioral vocabulary constraints carried into LNG v10 requirements:**
keep as typed — code/CLI (`const`, `return`, `foo_bar`, `camelCase`,
`main()`, `git commit -m`, `sudo apt`, `--help`, `-rf`), URLs/emails/domains,
paths, hashtags/handles, acronyms/units/products (`API`, `LLM`, `CS2`, `10GB`,
`GitHub`, `macOS`, `OpenAI`), lone letters `a/i/k/d/e`, emoji/kaomoji,
mixed-script/Kazakh tokens, all listed chat slang/profanity, original casing.
Precision-first; abstain by default; no unconditional slang or short-word
mapping; risky tokens suggest-only unless manually invoked.

## 6. Local trusted skills inspected (2026-12-19)

These are local design-skill definitions available in the authoring
environment (no external URL; not third-party code imported into LNG). They
were consulted for visual principles only; web layout/scroll/CTA rules were
discarded; no code or assets were copied.

| Skill | Principle extracted | Translation to the Windows caret pill |
|---|---|---|
| `high-end-visual-design` | One restrained accent; subtle inner highlight/hairline; GPU-safe opacity/transform only; avoid heavy glass everywhere | One accent and one palette for the pill; subtle inner top highlight/hairline and border; no glass-on-glass; animate opacity/transform only |
| `ui-styling` | Design tokens, contrast, focus, dark/high-contrast parity | Near-opaque tokenized pill surface; ≥4.5:1 text/icon contrast (≥3:1 large/bold); visible focus/keyboard path; dark and High Contrast parity |
| `design-taste-frontend` | Accessibility overrides aesthetics; solid fallback for reduced transparency; Liquid Glass is Apple-only with no official CSS; avoid default glass | Opaque fallback on High Contrast, transparency off, Battery Saver, low-end GPU, or inactive; do not port Apple Liquid Glass or apply web glass defaults |
| `brandkit` | Sparse text, one palette, simple mark | Minimal label/mark; no extra ornament; state shown by label/shape, not color alone |

**Resulting Windows pill requirements:** near-opaque "regular" surface (not
clear); **≥4.5:1 text/icon contrast** (≥3:1 large/bold); one restrained accent
and one palette; **no Acrylic on the small overlay** (GPU/power/contrast);
opaque fallback on High Contrast / transparency off / Battery Saver / low-end
GPU / inactive; **120–180 ms opacity-only fade**, static when client-area
animations/UI effects are off, no continuous shimmer; non-activating and **no
focus theft**, never obscuring caret/text; if clickable, ≥24×24 logical-px
target and keyboard path.

## 7. Clean-room and data constraints (summary)

- **Code firewall:** implementers work only from LNG source, public API
  documentation (e.g. Microsoft Learn contracts) and behavioral requirements.
  GPL-3.0-or-later (KeySwitch), GPL-2.0 (Mahou), MPL-2.0 (Ghbdtn) and
  proprietary (Punto, AML Maple) code/tables/models/assets/tests are never
  copied, translated or ported. Even MIT sources (Switcher, Chromium/Electron/
  Terminal, Rust crates) are only reused with review, attribution and required
  notices. See `docs/research/CLEAN_ROOM.md`.
- **Data constraints:** ship only original LNG lists or license-compatible
  data with recorded provenance and notices. Wiktionary/Kaikki/Wikipedia
  (CC BY-SA 4.0) require attribution, share-alike and change notice plus legal
  review; isolate such data and never ingest it by default. CLDR (Unicode
  License v3) and GitHub Docs (CC BY 4.0) are conditionally data-compatible
  with notice/attribution. Gramota, ADS, Punto, AML Maple, Apple and Microsoft
  Learn pages are behavioral/reference only. Tatoeba CC BY 2.0 FR and CC0 data
  currently used are documented in `THIRD-PARTY-NOTICES.txt` and
  `docs/PROVENANCE.md`.
- **Runtime/release constraints:** versioned releases only; no background
  fetching/network/updater; local-only, no raw logs, no telemetry, no clipboard;
  watchdogs/re-hook and layout verification; no blind retries; default-exclude
  password fields/managers/terminals/elevated apps; undo + auto-pause; never
  steal focus.
- **Outbound license:** unresolved owner decision (D5); this register does not
  choose or imply an outbound license.

## 8. URL verification status (2026-12-19)

All reference URLs above were requested read-only on 2026-12-19 (HTTP GET with
redirects followed). Results:

- **HTTP 200:** all KeySwitch (repo, user guide, v0.84.1 release, issue #81),
  `iamkarlson/Mahou`, Switcher, Ghbdtn, all Punto pages/EULA, all Microsoft
  Learn URLs, all Chromium/Electron/Windows Terminal URLs, all Apple HIG URLs,
  Kaikki Russian/English indexes, Gramota, ADS, both Wikipedia pages, GitHub
  Docs glossary, Unicode CLDR kk, and the web-archive AML Maple snapshot.
- **Expected non-200 (as recorded in R1):**
  - `https://github.com/BladeMight/Mahou` → **404** (original Mahou repo;
    replacement is `iamkarlson/Mahou`, 200).
  - `https://amlpages.com/amlmaple.shtml` → **500** (live AML Maple page;
    archive snapshot is 200).
  - `https://github.com/microsoft/terminal/blob/main/src/types/UiaTextRangeBase.cpp`
    returned **429** (rate limit) on first check and **200** on retry.
- **License cross-checks:** GitHub license metadata API reported KeySwitch
  GPL-3.0 (README badge GPL-3.0-or-later), Mahou GPL-2.0, Switcher MIT, Ghbdtn
  MPL-2.0, Electron MIT, Windows Terminal MIT on 2026-12-19. Other license
  labels are as recorded from R1 display on 2026-12-19.
- **Not individually verified / caveats:** Wiktionary `<term>` pages were
  spot-checked with representative terms (`кринж`, `хз`, `lol`), not every term;
  page revisions are 2025–2026 per R1. Kaikki's exact dump/extract dates and
  derivative terms were not independently confirmed. Microsoft Learn pages
  displayed no license string in fetched HTML; Apple copyright is recorded from
  R1 (static HTML footer did not expose it). Local skills have no URLs. If any
  claim here is used for a new data contribution, re-open the source and record
  fresh access date, license and snapshot hash.
