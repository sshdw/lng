# LNG v10 Windows manual verification matrix

Status: **live Windows verification has not been run for v10 in this
environment** (Linux aarch64, no interactive Windows desktop). This document
is the reproducible checklist for closing the remaining live gaps. It does
not claim any live result. Update the Status column with a dated result and
link evidence when a run is completed.

## Safety rules (no-submit / no-command-execution)

- **Never press Enter in a chat/Codex/ChatGPT composer, search box, or
  omnibox during a test.** Use disposable drafts/tabs; a stray `Enter` can
  submit a message or navigate. Do not press `Ctrl+Enter` either.
- **Never test in a shell or terminal input.** Terminals/consoles are expected
  to be default-denied by the capability gate; do not type commands, press
  Enter, run PowerShell/cmd/WSL/bash, or paste into them. If a terminal did
  accept an edit, record it as a failure and do not execute anything.
- **Never use real passwords/secrets, real documents, or production chats.**
  Use local scratch files, disposable drafts, and synthetic words such as
  `ghbdtn` / `руддщ`.
- **Clipboard:** put a harmless sentinel string on the clipboard, run the
  correction path, and verify the sentinel is unchanged. Restore the original
  clipboard afterwards. LNG must not read or write the clipboard.
- **Undo:** after a corrected automatic edit, press `Ctrl+Z` once and verify
  the single replacement is undone without unrelated history loss. Undo does
  not switch the keyboard layout back.
- **No elevation:** run `lng.exe` at medium integrity. Do not test elevated
  windows, anti-cheat/game surfaces, secure desktops, or UAC prompts; LNG
  makes no elevation or bypass attempt.
- Do not leave AutoCorrect enabled on a shared machine after testing; a new
  profile defaults to off. Do not write logs containing typed/corrected text.

## Status legend

| Status | Meaning |
| --- | --- |
| live | Observed interactively on Windows for the listed v10 build and commit |
| fixture | Reproducible scripted/host fixture result (state host, OS, build) |
| simulated | Pure/offline unit or synthetic harness only (not live UI) |
| blocked | Cannot be exercised in the current environment; reason recorded |
| untested | Checklist item not yet run |

Historical v8.1 fixture results in `v81-evidence/RESULTS.md` are **fixture**
evidence for v8.1 only and do not count as v10 live evidence. The v9/v10
synthetic glass previews are **simulated** visuals, not desktop captures.

## Pure / compile evidence already available for v10 auto-edit slice

| Check | Status | Notes |
| --- | --- | --- |
| Surface policy/ownership (#32770 dialogs, expanded process/class deny table, fail-closed unknown process, single-adapter admission), UIA evidence, quarantine, readback, layout worker flight/budget, cue state machine | simulated | 24 pure tests in `src/edit_guard.rs`; run with `rustc --test src/edit_guard.rs` on Linux or Windows bin tests |
| Cue geometry/non-overlap/hit exclusion/state | simulated | `present.rs` unit tests (Windows bin test target); geometry shared with `edit_guard` |
| Windows target typecheck including tests / non-test | simulated (compile only) | `cargo check --locked --target x86_64-pc-windows-msvc [--tests]`; no link/runtime |
| Live UIA/hooks/SendInput/layout/undo/glass/cue behavior | blocked | Requires interactive Windows 10 1809+/11 x64 desktop with EN+RU layouts and AutoCorrect enabled |
| Local standalone fixture probe (`scripts/windows_v10_probe.ps1`) | untested | Compiles a disposable benign fixture EXE and exercises WinForms (UIA/SendInput path) plus raw Win32 Edit/RichEdit (native path); not executed in this Linux environment; visual cue not inspected |

## A. Codex / ChatGPT desktop composers (Electron/Chromium)

Use disposable drafts only; **do not press Enter**. Verify both correction
enabled (tray menu checked) and disabled (unchecked). For each state record
status and exact app version.

| Scenario | Enabled expectation | Disabled expectation | Status |
| --- | --- | --- | --- |
| Initial focus in composer (empty) | pill appears at caret/field; no correction until word+Space | same pill; no text edit | untested |
| Populated draft, type `ghbdtn ` in EN | draft becomes `привет `; `EN → RU` cue inside pill for ~1 s; active capsule follows actual RU layout; no submit | text stays `ghbdtn `; no cue | untested |
| Refocus same composer/window | pill reappears; stale cue from previous edit does not | no cue | untested |
| Switch to another app and back | pill hides/shows cleanly; no stale cue/window | same | untested |
| Idle >2 s then Space | no stale correction of old word | no edit | untested |
| Remount / DOM re-render / new chat | no crash, no stale cue; correction works or safely abstains if UIA not ready | no edit | untested |
| Scroll inside long thread | pill repositions/invalidates backdrop; cue does not duplicate | same | untested |
| Resize window / maximize / restore | pill stays anchored to caret/field; cue slot does not overlap labels | same | untested |
| Blur while cue visible | cue disappears with pill; timer stops; no leak | same | untested |
| Manual Pause/Break check with enabled | word corrected without adding space; **no** `EN → RU` cue | no edit | untested |
| Manual pill click/drag layout switch | layout switches; **no** cue | no cue | untested |
| Password/secret field or unknown UIA state | abstains if not affirmatively editable/non-password | no edit | untested |
| Foreground/focus during cue | pill/cue never takes foreground; composer keeps caret/focus | same | untested |

## B. Browsers, search, and chat apps

Use disposable tabs/drafts; **never press Enter** in an omnibox/search box
(navigation/submission risk). Check clipboard sentinel before/after.

| Surface | Scenarios | Expectation | Status |
| --- | --- | --- | --- |
| Chrome omnibox | focus, populated URL/text, clear/remount, blur, disabled | editable omnibox may be corrected only with UIA writable/selection evidence; no navigation; no cue when disabled | untested |
| Google Search box (Google page) | empty/populated, suggestions open/closed, scroll, resize, blur | editable combobox requires explicit writable value + collapsed range; suggestions-only dropdown must not receive input | untested |
| Edge/Chrome/Firefox textarea, input, contenteditable | EN→RU, RU→EN, short context, punctuation, undo, clipboard | verified readback required; on mismatch no retry, surface quarantined for session (no cue); layout confirmed before cue | untested |
| Telegram / Discord / WhatsApp desktop & web | empty/populated composer, attachment/emoji UI, focus/refocus, blur, menu open | prose composer may correct with cue; non-text/action/password surfaces denied; layout menu/lock/logon denied | untested |
| Slack / Teams / other Electron chat | same | same; Electron accessibility disabled => safe abstain | untested |
| Office (Word, Outlook, Excel) | body document, search/find box, protected/read-only, undo | native/UIA prose allowed with evidence; protected/read-only denied; no cue on failure | untested |

## Process-evidence and default-deny notes

- Global auto-edit requires resolved process image evidence for both root and
  input windows (`QueryFullProcessImageNameW` with limited query rights, no
  elevation). Unknown/None process evidence (elevated/protected/long path)
  fails closed for generic Edit and UIA prose surfaces.
- `#32770` dialog roots and common Office/credential dialog classes are
  default-denied so Open/Save/rename filename fields are never edited by the
  global path.
- The probe script runs its tests inside a compiled standalone benign fixture
  EXE (not `pwsh.exe`, which is correctly terminal-denied). Never run the
  fixture logic inside a terminal/shell process and expect global edits.

## C. Editors, IDEs, and terminals (expected default-deny for global auto-edit)

No commands, no Enter. For each app verify typing `ghbdtn ` is **not**
rewritten and **no cue** appears. Notepad++ editor correction belongs only
to the optional plugin path (separate from global auto-edit).

| Surface | Evidence used | Expectation | Status |
| --- | --- | --- | --- |
| VS Code / Insiders | `code.exe`, `Code - Insiders.exe` | global edit denied; no cue; terminal and editor untouched | untested |
| Cursor / VSCodium / Trae / Windsurf | `cursor.exe`, `VSCodium.exe`, `Trae.exe`/`Trae-CN.exe`, `Windsurf.exe` | global edit denied; no cue | untested |
| JetBrains IDEs (IntelliJ, PyCharm, WebStorm, CLion, GoLand, Rider, PhpStorm, RubyMine, DataSpell, Aqua, Writerside, DataGrip, RustRover, Android Studio, Fleet) | `*64.exe`/`*.exe` stems | global edit denied even with `SunAwtFrame`/`HwndWrapper[...]` classes | untested |
| Windows Terminal / conhost / cmd / PowerShell / pwsh / ISE / WSL / bash/zsh / mintty / PuTTY / cmder / Nushell / Xshell / SecureCRT / MobaXterm / Termius | class + process names/prefixes/stems | global edit denied; no text change; no command executed | untested |
| Notepad++ | `scintilla` class / `notepad++.exe` | global edit denied; plugin path only when AutoCorrect enabled | untested |
| Explorer rename/search/address bar and Open/Save dialogs | `explorer.exe`, `CabinetWClass`, `DirectUIHWND`, root `#32770`, `bosa_sdm_*` | default-denied action/dialog surface; filename fields never edited | untested |
| Other code editors (Zed, Sublime, Atom, Visual Studio, SSMS, Vim/Emacs GUIs) | process names/stems | default-denied | untested |

## D. Raw UI frameworks and host controls

Use disposable local test windows. Check text, caret position, layout, undo
grouping, clipboard sentinel, cue only after verified text + layout.

| Host | Cases | Expectation | Status |
| --- | --- | --- | --- |
| Win32 `Edit` | EN→RU, RU→EN, manual Pause, undo, clipboard, long text >1024 units | single `EM_REPLACESEL`; `EM_STOPGROUPTYPING` sent; bounded `WM_GETTEXT` or UIA tail readback + collapsed caret verified; mismatch => no retry, session quarantine, no cue; undo restores prior text. Basic correction/layout/undo/foreground covered by `windows_v10_probe.ps1` raw EDIT child; failure/quarantine cases remain manual. | untested |
| Win32 `RichEdit` (20W/50W) | same + undo grouping | `EM_STOPGROUPTYPING` before edit separates undo; readback/caret verified; layout confirmed before cue. Basic case covered by probe script raw RichEdit child; long-text/failure cases manual. | untested |
| WinForms `TextBox` / `RichTextBox` | enabled, read-only, password (`UseSystemPasswordChar`), multi-line, long text | Underlying WinForms wrapper classes use the UIA/SendInput path (not native Edit class): enabled verified edit + cue; read-only/password denied; no focus steal; undo grouping checked. Probe script covers basic enabled/password/read-only cases. | untested |
| WPF `TextBox` / `RichTextBox` | UIA path, undo, long text | `Shift+Left`+Unicode single batch; bounded UIA readback retries (4/12/24 ms); mismatch => no retry + quarantine; cue only after confirmed layout | untested |
| WinUI 3 `TextBox` / `RichEditBox` | UIA path, password control | affirmative UIA evidence required; password denied | untested |
| Qt `QLineEdit` / `QTextEdit` | EN→RU/RU→EN, undo, clipboard, blur | UIA readback/layout confirmation; no clipboard use; cue only on verified automatic edit | untested |
| Generic Electron app | accessibility on/off/late | on: verified path + cue; off/unsupported: safe abstain, no cue | untested |
| Password/read-only/custom editor without UIA TextPattern | all | denied or abstain before write; no simulated input | untested |

## E. Transactional failure, layout, and cue-specific checks

| Case | Expected behavior | Status |
| --- | --- | --- |
| App rejects `WM_INPUTLANGCHANGEREQUEST` (stays EN after edit) | text remains corrected (no destructive rollback); bounded single-flight background layout confirmation fails; **no cue**; next word not falsely cued | untested |
| Layout changes manually during/after edit (pill click, Alt+Shift, Win+Space) | manual switch clears cue; no cue on manual action; layout poll/sync follows actual HKL | untested |
| Focus/foreground changes during readback or layout wait | abort checks stop verification; no cue; no retry write; stale request dropped | untested |
| Native or UIA readback mismatch (custom test host that ignores/transforms input) | return false, quarantine surface for enabled session, no destructive retries, no cue | untested |
| AutoCorrect disabled (tray menu) | hooks removed, no read/edit/layout request, active cue cleared, no duplicate toast | untested |
| Repeated verified edits quickly | one cue slot; duplicate verified identity ignored; new verified edit replaces cue with fresh ~1 s TTL | untested |
| Cue expiry (~1000 ms) | one-shot pill timer removes cue and restores normal pill width; no recurring/idle wake after expiry | untested |
| Reduced motion (Settings > Accessibility > Visual effects > Animation effects off) | cue/layout changes snap immediately; no added animation; timer still expires once | untested |
| High contrast theme | palette uses system colors; cue drawn in label coverage plane with readable system idle ink; no glass refraction | untested |
| Transparency off / Glass refraction off | solid palette renders cue via same glyph pipeline; no backdrop capture required | untested |
| DPI 100/125/150/200/300% and monitor edges | cue slot scales via label metrics; pill clamps to work area; labels never overlapped; cue hit area is transparent/non-interactive | untested |
| Multi-monitor drag between DPIs | placement/scale recomputed on DPI change; cue expiry/layout safe | untested |
| Click/drag layout segments while cue visible | codes remain clickable/draggable; manual switch clears cue; active accent/capsule unchanged | untested |
| Window focus after cue appears | foreground window and caret remain in host app; pill never activates | untested |
| Native Edit/RichEdit undo | one `Ctrl+Z` reverts replacement; clipboard sentinel unchanged | untested |

## Suggested run order

1. Build exact commit (`pwsh -File scripts/build.ps1`), record `git rev-parse HEAD`.
2. Confirm Windows has standard US (`0x0409`) and Russian (`0x0419`) layouts
   installed. Close any older `lng.exe`. Ensure AutoCorrect is enabled in the
   tray menu for enabled cases.
3. Run the local safe fixture probe (compiles a benign standalone fixture
   EXE that drives only its own form/controls; never another app or terminal):
   ```powershell
   pwsh -File scripts/windows_v10_probe.ps1 -Bin target\release\lng.exe
   ```
   Record pass/fail and attach the transcript. Visual cue appearance still
   needs manual observation.
4. Execute sections A–E on disposable content. Never press Enter in chats,
   search, or omniboxes; never test terminals with commands.
5. Record each row with status (live/fixture/simulated/blocked/untested), app
   version, Windows build, DPI, theme/transparency/motion settings, and a
   short observation. Separate auto-edit pass/fail from cue visual pass/fail.
6. Disable AutoCorrect or quit LNG; restore clipboard; discard scratch files.

## Known limitations to record honestly

- Linux/CI cannot prove UIA/provider timing, hook delivery, SendInput focus
  races, DirectWrite glyph rendering, layered-window updates, timer behavior,
  DWM/glass, high contrast or real-app accessibility trees.
- The verified-edit cue is implemented in the existing pill renderer and is
  covered by pure state/geometry tests and Windows compile checks only; it has
  **not** been visually verified live.
- Electron accessibility can be disabled or load late; UIA providers can lag
  or withhold text ranges. The safer outcome is abstention, not a forced edit.
- Layout confirmation is decoupled from the UIA worker: after text readback
  and layout posting, at most one bounded background confirmation worker runs
  (88 ms retry sleep max, 100 ms budget, skipped if busy; UIA worker
  synchronous retry/readback sleeps stay <=40+40 ms plus 30 ms native message
  caps). A failure never rolls text back destructively and never cues; the app
  may still reject `WM_INPUTLANGCHANGEREQUEST`.
- `windows_v10_probe.ps1` tests WinForms controls via the UIA/SendInput path
  and raw Win32 EDIT/RichEdit children via the native path; it does not
  inspect cue pixels, reduced-motion/high-contrast visuals, elevated apps,
  long-text fallback, or failure/quarantine cases.
- Quarantine is in-memory for the current enabled session only; restarting
  LNG or toggling AutoCorrect clears it.

## F. Local personalization (host custody, explicit feedback, tray controls)

Status: **untested live**; pure helper tests and Windows-target compile checks
only. Engine scoring is wired to bounded personalization through
`auto_edit::corrected_word` -> `lng_core::correction_context_personal` ->
`personal_host::bias_for` (see limitations for the exact bounded semantics), so
these checks cover custody, persistence, preferences, normalized feedback
recording, and bounded decision influence, while live Windows runtime remains
untested.

Host files and preferences:

- Key: `%LOCALAPPDATA%\LNG\personal.key` — DPAPI user-scope protected 16-byte
  key generated with `BCryptGenRandom` (`BCRYPT_USE_SYSTEM_PREFERRED_RNG`).
  Raw key bytes must never appear on disk or in logs.
- Store: `%LOCALAPPDATA%\LNG\personal.dat` — core schema v3 keyed store via
  `PersonalStore::load_or_recover` / `save_atomic` (keyed identifiers only,
  no raw tokens/context). Written only after an accepted feedback event.
- Preferences under `HKCU\Software\LngPill` (DWORD): `AutoCorrect` (existing)
  and `DisablePersonalization` (missing/0 = learning allowed, 1 = disabled).
  Effective learning requires AutoCorrect=1 **and** DisablePersonalization!=1
  (D7 default: enabled with AutoCorrect, disabled when AutoCorrect is off).
- Tray: checkable **Learn my corrections locally** toggles
  `DisablePersonalization`; it is checked only when learning is effective
  (AutoCorrect=1 **and** DisablePersonalization!=1) and is greyed/unchecked
  while AutoCorrect is off. **Reset learned corrections** clears the store.
  No new settings window or hotkeys; existing menu/focus behavior is kept.
- Field identity: the transient feedback snapshot includes an opaque u64
  fingerprint of the focused UIA element (integer runtime id via
  `GetRuntimeId`/`UIA_RuntimeIdPropertyId`, hashed; no raw element properties
  retained or logged). Missing/malformed identity fails closed (no capture and
  no learning); a different element sharing an HWND revokes/ignores feedback.
- Paste/injection barrier epoch is captured **before** the write/readback and
  passed into snapshot capture, so a paste/injection landing during readback
  invalidates the snapshot instead of being absorbed.

### Pure/compile evidence for this slice

| Check | Status | Notes |
| --- | --- | --- |
| Pure feedback/custody helpers (stamp/day monotonicity, two-stamp atomicity/exhaustion, reversion, correction Keep+Prefer dual-record and skip-Prefer collision flow, unchanged/next-word, changed prefix, sliding bounded context, injected/pasted/stale/disabled, same-HWND different element identity, missing element identity, barrier epoch mismatch, sensitive/forbidden flags, duplicate stamp, injective canonical typed keys for layout punctuation tokens (``to` ``, `ghbdtn;`, `k.,k.`, `cgfcb,j`) and non-layout sentence suffixes (`ghbdtn!`/`?`/`…`/`—`), dotted-hostname rejection, script-validated candidate keys, 32-char bounds, real capture->observe->record->bias->engine flow, rejected internal/code/identifier/mixed-script tokens, full 512-entry mutex-wrapped lookup performance, redacted debug/no raw tokens in encoded store, real bias mapping, effective preference gate) | simulated | 36 tests in `src/personal_host.rs`; run on Linux with `rustc --test src/personal_host.rs --extern lng_core=<liblng_core.rlib>`. This standalone build includes only the pure section; the `#[cfg(windows)]` host section (DPAPI, UIA runtime-id extraction, tray/registry) is excluded and covered by Windows-target compile only. |
| Windows-target typecheck including tests and non-test | simulated (compile only) | `cargo check --locked --target x86_64-pc-windows-msvc [--tests]`; compiles the `cfg(windows)` host/key/UIA code but does not link or run it; no runtime proof of DPAPI/UIA behavior |
| Live DPAPI/key custody, tray toggles, store persistence, feedback capture in real apps | blocked | Requires interactive Windows 10 1809+/11 x64 desktop |

### Manual checklist

Use disposable prose content only; follow the safety rules above. Never test
in terminals, password/secret fields, or real documents. Do not leave learned
data behind on a shared machine: use **Reset learned corrections** and remove
`%LOCALAPPDATA%\LNG\personal.key` / `personal.dat` when finished as needed.

| Case | Steps / expected behavior | Status |
| --- | --- | --- |
| D7 default and first key creation | Fresh profile, AutoCorrect off: verify no-learning state (no events, no key use required, no `personal.dat` writes). Enable AutoCorrect with Learn checked and missing `DisablePersonalization` DWORD (or 0): verify `personal.key` is created once as a DPAPI blob (not 16 raw bytes), `personal.dat` appears only after an accepted feedback event; `DisablePersonalization` missing reads as enabled. | untested |
| Tray enable/disable | Uncheck **Learn my corrections locally**: preference DWORD becomes 1, in-memory store is dropped from lookup immediately, pending feedback is revoked, no new events/saves occur; `personal.dat` remains on disk until reset. Re-check: store reloads from disk and learning resumes. Uncheck **Auto-correct**: learning stops, pending feedback is revoked, and the Learn item appears unchecked/greyed (not togglable) while Auto-correct is off; re-check Auto-correct and learning reloads. Verify Learn is checked only when Auto-correct=1 and `DisablePersonalization`!=1. | untested |
| Tray reset | With learned entries/pending feedback, choose **Reset learned corrections** (tray only; no window). Verify `personal.dat` is replaced by an empty keyed store (key/fingerprint retained), stamp high-water mark and feedback snapshot are cleared, and the next accepted event uses stamp 1. Verify this explicit reset is the only way a WrongKey file is overwritten. | untested |
| Reversion (Keep), two independent edits | AutoCorrect on, Learn on, fresh state. In a disposable prose field type `ghbdtn ` in EN → verified edit to `привет `. Select/delete `привет` (not paste), type `ghbdtn` back, and trigger a later user check on the reverted token (manual Pause on the word, or type the next word + Space). Repeat independently a second time. Verify two distinct explicit Reversion events are recorded (stamp strictly increases; duplicate/replay stamp rejected); after two events host lookup bias is active Keep. Typing the next normal word after untouched `привет` must NOT record a reversion/correction. | untested |
| Correction (Keep + Prefer), two independent edits | Same setup; after verified auto edit, replace the output with a different alphabetic token (e.g. `пока`, `спасибо`, `люблю`, `приветю`) without pasting, then trigger a later user check (on that token or after typing the next word). Repeat independently a second time. Verify each Correction records Keep evidence for the typed token and, when a distinct valid reverse-layout source key exists, Prefer evidence for the corrected candidate: two monotonic stamps and one save for two records (one stamp/save when Prefer is skipped, e.g. collision with the Keep key or out-of-bounds key). One correction stays below threshold; two independent corrections activate Keep bias for the original engine output (suppressing a marginal known-target conversion, never a high-margin one) and Prefer bias for the corrected candidate when later generated; a Reversion records Keep only. Case-only change (`Привет`) is NoChange; canonical typed keys map the full ToRu layout key sequence injectively (so `ghbdtn.` maps the `.`/ю key and differs from `ghbdtn`, ``to` `` differs from `to`, `ghbdtn;` differs from `ghbdtn`, and `k.,k.`/`cgfcb,j` remain learnable), while candidate/output keys strip only outer real sentence punctuation/quotes/brackets and preserve target letters; candidate script must match the direction (ToRu Cyrillic, ToEn Latin). Code/identifier forms with unsupported internal punctuation/underscores/digits, mixed scripts, other scripts, or over-long tokens are rejected and never learn; typing the next normal word is NoChange. | untested |
| No sensitive/code learning | Repeat attempted edits in password/secret fields, terminals/consoles (do not execute commands), and code editors/IDEs that are default-denied. Verify no snapshot capture, no event, no `personal.dat` update, and no raw token/context/password in the store file or any LNG log/output. | untested |
| Two fields sharing one HWND (Chrome/Electron DOM) | AutoCorrect and Learn on. In field A (initially empty, e.g. chat composer) type `ghbdtn ` → verified edit to `привет ` (snapshot captures field A's hashed UIA element identity). Click field B in the same window/HWND (e.g. another empty input/textarea) and type `hello ` so a check runs on field B. Verify **no** Correction/Prefer (ghbdtn→hello) or Reversion event is recorded and field A's snapshot is revoked/ignored (different UIA element identity). Return to field A, revert `привет` to `ghbdtn`, and trigger a check: the old snapshot must not fire. Repeat within the same field: revert/correct on the same field still records once per explicit edit. On a provider without a usable runtime id, verify no snapshot/learning occurs (fail closed). | untested |
| Paste/injected input ignored | Capture the barrier epoch before write/readback, then replace output via `Ctrl+V`, `Shift+Insert`, or synthetic/injected keyboard input (including during the readback window), then trigger a check. Verify the epoch mismatch invalidates the snapshot (no event). Note limitation: clipboard paste invoked only from a mouse/context menu with no keyboard event may be indistinguishable from typing; do not count it as live evidence in either direction. | untested |
| Stale/changed/threshold guards | Leave >120 s, type/change preceding text (different doc prefix), switch field/window, or add enough text that bounded context slides ambiguously before the next check. Verify snapshot is stale/ignored/revoked and no event is recorded. Switching field or window (including same-HWND element change) revokes the snapshot; missing element identity also revokes/ignores. Verify empty-context (document-start) snapshots require the later read to still reach document start plus same element identity and unchanged barrier/serial. | untested |
| Store corruption recovery | Close LNG; append bytes or flip a byte in `personal.dat` (keep `personal.key`). Start LNG: verify it does not crash, original is preserved as a uniquely named `personal.dat.corrupt[.N]` sibling per core contract, host starts from an empty usable store when the original path is gone, and next accepted event writes a fresh valid `personal.dat`. Because core `Recovered` does not report quarantine success, host checks that the original path no longer exists after `Recovered`; if it still exists (quarantine failed/ambiguous), host disables learning and must not overwrite it. For an unknown schema version verify `.unsupported-v{N}[.N]` quarantine; if quarantine fails (`quarantine: None`), host stays disabled rather than overwrite the original. | untested |
| Key loss / wrong key | Close LNG; keep `personal.dat`, remove/replace `personal.key` with a newly generated key. Start LNG: verify `WrongKey` disables host personalization cleanly (no crash, no unkeyed fallback, no overwrite of `personal.dat`, no new saves/events). Restore the original key and restart: verify entries recover. Alternatively use tray **Reset learned corrections** to explicitly replace the unreadable store with an empty keyed store. Corrupt `personal.key` (not missing): verify clean disable without overwriting the corrupt key; remove/repair it manually to regenerate. | untested |
| Key unavailability | Simulate missing/denied `LOCALAPPDATA` or DPAPI failure (e.g. restricted profile/ACL in a disposable VM). Verify personalization disables cleanly with no crash and no unkeyed store or plaintext key fallback. | untested |
| DWORD toggle externally | Close LNG; set `HKCU\Software\LngPill\DisablePersonalization` DWORD to 1, restart: verify Learn unchecked and learning/lookup inactive while AutoCorrect still corrects. Set to 0 (or delete value), restart (or toggle via tray): verify learning reloads from disk. Set `AutoCorrect` to 0 while Learn remains allowed: verify learning is inactive and the Learn item is unchecked/greyed regardless of `DisablePersonalization=0`. | untested |

### Personalization limitations to record honestly

- No live Windows verification has been run for this host slice; DPAPI,
  `BCryptGenRandom`, `MoveFileExW` atomic replacement, tray toggles, UIA
  runtime-id extraction, and real app feedback capture are covered only by
  compile checks (`cfg(windows)` excluded from Linux pure tests) and pure
  tests.
- **Engine wiring is bounded and simulated-tested only**: `auto_edit` checks
  effective learning once, derives the coarse context bucket, and calls the
  core personal API with a closure using `personal_host::bias_for` (cached
  effective gate refreshed on startup/refresh/reset/learning_effective plus a
  brief HOST lock and in-memory canonical-key store lookup; no per-candidate
  registry/disk I/O). Bias deltas are clamped to core caps, run only after all
  hard guards, and are limited to post-guard marginal known-target
  collision/short-exact/typo thresholds. Positive Prefer may rescue a marginal
  generated known-target candidate; negative Keep may veto only a marginal
  accepted candidate whose adjusted margin falls below the acceptance floor
  (high-margin conversions are unchanged legacy decisions); the unknown-target
  trigram/floor branch is closed to bias in both directions. Live Windows
  verification of the end-to-end auto-edit feedback loop remains untested.
- **Canonical host keys and Prefer reverse-key semantics**: host learning
  stores only canonical Cyrillic letters-only keys (a `я`-tagged typed key or
  a target-language candidate key; no raw tokens persisted/logged). ToRu typed
  keys first trim only outer non-layout sentence punctuation/quote/whitespace
  wrappers (`! ? … — –`, curly quotes, etc. — never layout keys such as
  `. , ; '` backtick `[ ] : < >`, which map to letters), then map every physical
  layout key, so `ghbdtn!`/`ghbdtn?`/`ghbdtn…`/`ghbdtn—` share `ghbdtn`'s key
  while punctuation-key words (``to` ``, `k.,k.`, `cgfcb,j`, `ghbdtn;`,
  `ghbdtn.`) remain injective and learnable. Dotted ASCII hostname shapes
  such as `ghbdtn.com` are rejected as host defense-in-depth; other
  identifier/code shapes rely on the canonical key rules and engine guards.
  Prefer evidence derives
  its typed key by reverse physical layout mapping the corrected target
  candidate; if reverse mapping fails, the candidate script does not match the
  direction, the result exceeds the 32-char core limit (including the tag), or
  it equals the Keep key, Prefer is skipped rather than falling back to or
  cancelling Keep. Non-layout corrections may therefore contribute only Keep
  evidence, and `ghbdtn.` is intentionally distinct from `ghbdtn` (the dot is
  a layout key). For typo repairs the corrected candidate may not be the
  literal layout image of the typed token: Prefer is keyed to the candidate's
  reverse-layout source key (applying only if/when the engine proposes that
  candidate from that key), while Keep for the original typed token is still
  recorded separately. Typed keys over 31 layout characters (tag + 32-char
  limit) are rejected for learning/lookup.
- Field identity uses the focused UIA element's hashed integer runtime id.
  If a provider fails/returns a malformed runtime id (direct or via the
  RuntimeId property), capture is skipped and observations revoke/ignore
  feedback: fail closed, so such surfaces do not learn. Parsing is strict:
  if the SAFEARRAY vartype is unavailable, only 4/8-byte integer element
  sizes are accepted (untyped 24-byte VARIANT-shaped payloads are rejected);
  explicit `VT_VARIANT` arrays require the matching element size; the
  property fallback requires a by-value `VT_ARRAY` (`VT_BYREF` rejected).
  Field/window changes revoke the snapshot rather than carrying it across
  focus changes.
- Feedback snapshot (`context_tail` up to 160 chars, typed/output tokens,
  surface hashes, element hash, timestamps, flags) lives only in process
  memory; it is consumed/revoked on the next same-surface check, manual
  verified edit, failed readback, field/window change, disable, reset, or
  exit. It is never written to the store or logs, but process memory is not
  zeroized beyond normal drop.
- Paste/injection detection is hook-based (`Ctrl+V`, `Shift+Insert`, non-LNG
  injected keydowns via a lock-free barrier) and the barrier epoch is captured
  before write/readback. Menu-initiated paste with no keyboard event and other
  apps typing/injecting without key events cannot be distinguished from
  ordinary user typing; matching remains conservative (changed prefix, extra
  tokens, ambiguity, over-long text, and >120 s age are ignored).
- Corruption quarantine limitation: core `LoadStatus::Recovered` does not
  report whether `.corrupt[.N]` quarantine succeeded. The host conservatively
  checks that the original `personal.dat` path is absent after `Recovered`
  and disables learning if it still exists, without changing core. This path
  check cannot eliminate a hypothetical race where another process recreates
  the file between load and check; no core API change is made without review.
- Recovery from `WrongKey` requires restoring the original key and restarting,
  or the explicit tray reset (which overwrites the unreadable store). A corrupt
  key file is intentionally not overwritten: remove/repair it manually.
- Reset keeps the key/fingerprint (no key rotation); it clears entries and the
  global stamp high-water mark and restarts the host stamp at 1. At 32-bit
  stamp exhaustion learning disables cleanly without wrapping until reset.
- Shared Windows profile/session users who can run LNG as the same account
  share the DPAPI-protected key and store; DPAPI protects at rest, not against
  same-user malware. Low-entropy tokens remain dictionary-attackable if both
  file and key are compromised (core threat model).
