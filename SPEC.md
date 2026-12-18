# LNG 8.1 · Layout at the caret

The current implementation, opt-in cross-app editing, glass refraction and limitations are documented in [V81.md](V81.md). The historical baseline below predates these changes. See [verification results](v81-evidence/RESULTS.md) for coverage.

## Historical v7 specification

Implementation spec, 2026-12-16. Class: Complex Heavy (Win32 hook, UIA, per-window input, two threads). Not a security-critical component. The capsule letter rule is fixed by the owner: white when the contrast of white against the accent is at least 4.5.

This section describes the previous implementation. Win32 constant names, structure names, message names, crate paths, and code identifiers stay in English. Behavior named explicitly below is not chosen again in code.

## 1. Purpose and boundaries

A utility for a personal Windows desktop. While input focus is in a text field, a narrow light pill hangs at the caret with the short codes of the installed layouts. The active layout sits on a capsule in the system accent color. A click on another code changes the layout only for the window that owned the field, and does not take focus. When focus leaves text, the pill disappears.

The pill follows the reference arrangement: one light outer capsule; an inactive code is gray text with no backing; the active code sits on a saturated capsule inside; bold dense uppercase Latin type; a soft shadow; no flags, no full language names, no icons. The reference gray-blue is replaced as follows: gray stays neutral, and the reference blue is replaced by the Windows system accent. The pill's light chrome does not darken in the Windows dark theme.

A text field includes a password field: the pill is shown on a password. The desktop, buttons, and other non-text surfaces stay silent. A fullscreen game that is not a text field stays silent by the same classification rule, with no separate game list.

The system shortcuts Win+Space and Alt+Shift are not intercepted and not replaced. The process does not register them.

Minimum system: Windows 10 version 1809 and Windows 11. Stack: Rust, the official `windows` crate, Direct2D. The process is medium integrity, and the manifest does not ask for administrator. After idle, the working-set target is about 5–10 MB. The response to focus, a click, and a layout change should feel immediate.

## 2. Fixed decisions

- The pill stays visible the whole time a text field has focus. It is not a 1.5 s flash, and it is not shown only at the moment of a switch.
- The capsule follows the target window's actual layout, including after a system shortcut.
- A click on another code switches. A click on the already active code does nothing.
- The anchor is above the caret or above a single-line field. If it is text but there are no coordinates, the pill is placed slightly above the mouse cursor. If it is not text, the pill hides and does not stick to the cursor.
- The layout is read and changed for a window, not globally.
- The owner's machine has Russian, Kazakh, and English: `RU`, `KZ`, `EN`. The list on the pill is taken from the system every time. The three languages are not hard-coded.
- Light pill. The accent comes from the system. Letters on the capsule are white when the contrast of white against the accent is ≥ 4.5, otherwise black. Inactive text is neutral gray `#6B6B70`.
- A personal tool: no telemetry, no network, no updater, no settings window.
- Switching is `PostMessage` with `WM_INPUTLANGCHANGEREQUEST`. `SetForegroundWindow`, `SetFocus`, `AttachThreadInput`, `SendInput`, and `keybd_event` are not called to change the layout or to click the pill.
- DPI awareness: `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` before any `HWND` and any DPI query.
- Exactly two threads: UI and UI Automation. Hook delivery is an OS thread, not a third thread of ours.
- No layout timer runs without a previously proven, still-matching foreground input HWND and thread. A transient loss of classification revokes paint/click authorization but may retain this layout-only witness. The 24 ms layout-only timer backs up TSF without examining keys or running UIA on each tick. A definite non-text focus, changed native input or shutdown clears the witness.

## 3. Behavior

While a text field holds focus, the pill stays on screen. A caret move inside the same field moves the pill; it does not hide it. A confirmed system layout change moves the capsule. If the pill is hidden or hiding, it may reappear only beside a freshly validated caret or text field in the same foreground focus; that change does not newly show it in a password field. Ordinary focus on a password field still shows the pill.

Show happens immediately after a positive classification. Hide happens only if no new positive classification arrives within 80 ms: focus often blinks through the parent. While the 80 ms timer is running and text arrives, the timer is cancelled and the pill stays or is shown immediately.

Click:

The active, installed segment also supports a local press-and-slide. Hold it and move the capsule continuously with the pointer, maintaining the original grab offset and clamping to the horizontal capsule track. Releasing over another installed segment requests that segment once and springs from the last painted position to its stop. Cancellation settles back without requesting a change. Press or motion alone does not switch layouts. During the held gesture, moving past either side latches that end and keeps the capsule clamped even if the pointer then moves up or down. An initial diagonal approach may go up to half a pill height beyond the top or bottom if horizontal displacement is dominant and the pointer is near that side. The approach itself never selects a segment. Once latched, up to a quarter pill height inward is allowed outside the vertical band; an actual re-entry to the painted pill clears the latch and permits choosing another segment. A vertical drag without establishing a side cancels, and transparent in-bounds corners still never select a segment. Only release selects an installed segment, never movement alone. Exact native button-up has priority. Because a background HWND may not get native input outside its visible portion, only during its explicit active capture a 16 ms timer samples the cursor and logical primary mouse button. The initiating physical button is fixed for the gesture; if the primary-button mapping changes, cancel rather than interpreting another button as released. Verify the same input desktop, capture and exact input identity before and after sampling. On that continuous scope, a previously verified held edge followed by observed release on the same edge may complete an otherwise missing button-up; this is an inference, not a substitute for explicit native events when available. The timer stops on finish, vertical escape, timeout, loss of capture/focus/native input, hide or cancellation. No commit on the initial or unknown layout segment, and no system-wide hook or keyboard sampling. The overlay never activates and does not move with the pointer. There is no system-wide mouse/keyboard listener.

1. The segment index is taken from the click coordinates.
2. If there is no index (shadow, bitmap margin), the click passes through the window.
3. If the index equals the active one, the call ends.
4. Otherwise the remembered `target_hwnd` receives `PostMessage(target_hwnd, WM_INPUTLANGCHANGEREQUEST, 0, (LPARAM)hkl)`. `hkl` is a value from the latest `GetKeyboardLayoutList`, not the result of `GetKeyboardLayout(0)`.
5. A successful `PostMessage` immediately starts moving the capsule to the chosen segment.
6. A failed `PostMessage` leaves the capsule where it is. There is no fallback path.

`target_hwnd` is remembered at focus time: the top-level window that owned the text control (`GetAncestor(focus_hwnd, GA_ROOT)`, or `focus_hwnd` itself on failure). After the click, `GetForegroundWindow` is not called.

A system shortcut does not arrive through `SetWinEventHook`. TSF activation is a wake-up signal, with a layout-only timer as a fallback while a text field is focused. Both read `GetKeyboardLayout` for the actual focused window's thread, under the remembered top-level owner. A successful click moves the capsule immediately. A matching read confirms it; an empty read is not a change. After a rapid reversal, a pre-request match and any delayed intermediate layout are ignored within the bounded settlement window. Give the receiving app up to 480 ms before treating the previous layout as a possible rejection. Other or reverted layouts must agree in reads at least 45 ms apart, so a burst of notifications or one stale result does not move the capsule.

On the sign-in screen and immediately after startup there is no pill until the user puts focus in text.

A second copy of the process finds the mutex `Local\LngPill` and exits without a second tray icon.

## 4. Appearance and animation

The numbers below are specified at 96 DPI. `px(logical, dpi) = (logical * dpi + 48) / 96` converts them to physical pixels when `logical` is positive. DPI is the effective DPI of the monitor that contains the anchor point (`GetDpiForMonitor`, `MDT_EFFECTIVE_DPI`, the horizontal value; 96 on failure). One threshold is not scaled: the "single-line field" threshold of 80 physical pixels of height. It is already specified as physical. The anchor-jump threshold of 80 px from this section is scaled: the comparison uses `px(80, dpi)`.

Outer pill: height `px(32)`, radius half the height, fill `#F4F4F5`. No heavy stroke. A hairline of `px(1)` physical pixels is allowed, but not thinner than 1, color black with alpha 0.12, inside the edge.

Font: family `Segoe UI`, size `px(12)` in the drawing target's coordinates, weight `DWRITE_FONT_WEIGHT_SEMI_BOLD`. If the family has no 600 face, `DWRITE_FONT_WEIGHT_BOLD` of the same family is used. Another family is not substituted. If the bold face cannot be created either, the pill frame is not shown and the tray stays. Strings are already uppercase ASCII, and extra tracking is zero.

Active-code capsule: height `px(26)`, vertically centered in the outer pill, radius half its own height, horizontal padding `px(10)` around the label. The gap between the capsule and a neighboring label is `px(6)`. The outer content margin from the pill edge is `px(3)`. An inactive label uses the same font and the same horizontal padding `px(10)`, so the capsule width matches the width of its segment. Inactive color is exactly `#6B6B70`, with no accent mixed in.

Segment width equals the text width, rounded up to a whole physical pixel, plus two paddings. Segment order is the order of `GetKeyboardLayoutList`, left to right. Every installed layout is shown. With three codes the geometry is computed by these same formulas, with no separate branch. With one layout, one code and its capsule are drawn, with no empty neighbor. There is no ceiling of three.

The shadow is drawn into the bitmap, not with the `CS_DROPSHADOW` style. Offset `(0, px(2))`, blur about `px(8)`, black with alpha 0.20. The margin around the pill is `px(16)` on every side. Sixteen, not the lower bound of 12: offset 2, blur radius 8, and the 4-pixel rise on show add up to 14, and 2 more pixels remain as slack, otherwise the shadow is clipped at the start of the animation.

If the full window width or height including the shadow is larger than the monitor work area inset by `px(4)` on every side, the entire pill geometry, except an already drawn hairline no thinner than 1 px, is scaled down uniformly until the window fits in that rectangle. The position is still clamped inside afterward. The pill does not remain halfway off the monitor edge.

Animation is only Direct2D redraws on the UI thread. Easing: for `t` from 0 to 1, the value is `1 - (1 - t)^3`.

- Show: opacity 0 → 1 and a rise of `px(4)` over 165 ms. The window is already at the final point; on the first frame the drawing is shifted down by `px(4)` inside the shadow margin and travels to zero.
- Hide: opacity down to 0 over 115 ms, then `ShowWindow(SW_HIDE)`. An invisible window does not remain a click target. There is no downward travel on hide.
- The capsule settles in one damped arc (135 ms approach, 100 ms return). Center starts at the last painted position and can carry a bounded pointer velocity. There is at most one restrained overshoot inside the pill, with width easing independently. Labels stay in place. Text that intersects the current capsule rectangle is drawn in the contrast color and clipped to the capsule; the rest of the text is gray.
- If the anchor center moved less than `px(80)` by Euclidean distance in physical pixels, the window position travels over 160 ms. Otherwise the position jumps immediately. The first show does not travel from `(0, 0)`; it is placed immediately.
- A new target of the same quantity starts from the current interpolated value, and that quantity's clock is reset.
- A hide in the middle of a show fades from the current value and freezes rise. A show in the middle of a hide reverses from the current opacity without activating. Windows client-area animation preferences are read at startup and on settings change: when animations are off, show, hide, placement, and settling snap immediately. Direct pointer movement remains responsive without any autonomous animation.

An animation frame is a 16 ms timer, only while at least one quantity has not arrived. The deadline is measured from `GetTickCount64` at the start of the quantity, not by summing frames. When nothing is left to travel, the timer is killed. At rest there is no animation redraw. The process sleeps in `GetMessage` between notifications and, only during classified text focus, layout samples.

Text on the layer is drawn with `D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE`. ClearType is not used on premultiplied alpha. The Direct2D target has DPI 96×96, and font sizes and shape sizes are already in physical pixels. Geometry is not multiplied by the monitor DPI a second time.

Show opacity multiplies the alpha of the already composed frame. `SourceConstantAlpha` stays 255.

## 5. Architecture and threads

One binary, `lng`, `#![windows_subsystem = "windows"]`. One dependency: the `windows` crate version 0.61. Two threads of our own, both STA (`CoInitializeEx` with `COINIT_APARTMENTTHREADED`). No pool, no `async`, and no layout timer when text focus is lost.

The UI thread owns the message loop, the hook, the tray, the layered window, Direct2D, DirectWrite, WIC, and the TSF subscription. The UIA thread only answers classification and rectangle requests. It creates no windows, draws nothing, and does not send `WM_INPUTLANGCHANGEREQUEST`.

`main` startup order:

1. `SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)`. A failure caused by the manifest does not abort startup.
2. Single-instance mutex. If an instance already exists, the process exits with code 0 before COM and before the icon.
3. `CoInitializeEx` on the UI thread.
4. The tray window, then the pill window, both stored in atomics before the hook is installed.
5. Direct2D, DirectWrite, and WIC factories.
6. The UIA thread, and a barrier for its message-queue readiness.
7. `SetWinEventHook`.
8. The TSF subscription and the accent subscription.
9. `GetMessage`.

Shutdown from the "Quit" menu item: remove the hook, stop the UIA thread and wait for it, unadvise the TSF sink, `NIM_DELETE`, destroy the windows, `CloseHandle` the mutex, `PostQuitMessage`. On the way out of `main`: `CoUninitialize`.

The hook with flags `WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS` is installed with two calls, because the identifiers do not form one tight range:

- `EVENT_SYSTEM_FOREGROUND` … `EVENT_SYSTEM_FOREGROUND`
- `EVENT_OBJECT_DESTROY` … `EVENT_OBJECT_LOCATIONCHANGE`

The callback keeps only `EVENT_OBJECT_FOCUS`, `EVENT_OBJECT_LOCATIONCHANGE`, `EVENT_SYSTEM_FOREGROUND`, `EVENT_OBJECT_HIDE`, and `EVENT_OBJECT_DESTROY`. Anything else is dropped before the queue. An event for our own `HWND` (pill or tray) is dropped. `LOCATIONCHANGE` is written into one "last move" cell, not a growing list, and only if `hwnd` matches the current-focus atomic or `idObject == OBJID_CARET` while a text focus is already known. The other four types are queued. The callback wakes the UI with `PostMessage` to the tray window (`WM_APP_WAKE`) and returns immediately. The callback does not call UI Automation, Direct2D, `GetKeyboardLayout`, or `GetKeyboardLayoutList`.

So that an event is not lost between the "already woke" flag and queue draining, the `WM_APP_WAKE` handler repeats the drain until, after the flag is cleared, the queue and the move cell are empty. A poisoned queue mutex in the callback does not kill the process: the event is skipped.

The UIA thread creates its queue (`PeekMessage`), signals the barrier, and then blocks in `GetMessage`. Its work depth is one request: a newer `Resolve` replaces one that has not started. While a UIA call is in progress, the UI only sets a "one more pass needed" flag with the latest generation. The result is a POD sent to the UI as `WM_APP_UIA`. UIA interfaces are not passed across the thread boundary.

UI messages, all on the tray window, except the pill's mouse input and `WM_NCHITTEST`:

| Message | Value | Who sends it |
| --- | --- | --- |
| `WM_APP_WAKE` | `WM_APP + 1` | hook callback |
| `WM_APP_UIA` | `WM_APP + 2` | UIA thread |
| `WM_APP_LAYOUT` | `WM_APP + 3` | TSF sink |
| `WM_APP_ACCENT` | `WM_APP + 4` | `ColorValuesChanged` handler |
| `WM_TRAYICON` | `WM_APP + 5` | `Shell_NotifyIcon` |

The UIA thread queue has its own `WM_APP + 1` (`UIA_WAKE`). It does not overlap the tray window. Tray-window timers: `TIMER_HIDE = 1` for 80 ms, `TIMER_ANIM = 2` for 16 ms.

Binary modules:

| Module | Role | `windows` crate |
| --- | --- | --- |
| `layout_codes` | codes, collision suffix, click decision | no |
| `pill_geom` | scale, segment layout, clamp, hit test, ease-out | no |
| `accent` | luminance, black or white choice, parsing `0xAABBGGRR` | no |
| `present` | Direct2D, shadow, `UpdateLayeredWindow`, animation | yes |
| `focus_track` | hook, UIA thread, classification, position pipeline | yes |
| `switch_layout` | `HKL` list, locales, `PostMessage`, TSF advise | yes |
| `tray` | mutex, icon, menu, run at startup | yes |

`main.rs` only wires them together. Reading the accent from WinRT and the registry lives in `present`: the `accent` module stays pure, and `present` calls its functions on bytes it has already obtained.

Dependency sketch, which the implementation copies into `Cargo.toml` and does not extend:

```toml
[package]
name = "lng"
edition = "2021"

[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
panic = "abort"
strip = true

[dependencies.windows]
version = "0.61"
features = [
  "Foundation",
  "UI_ViewManagement",
  "Win32_Foundation",
  "Win32_Globalization",
  "Win32_Graphics_Direct2D",
  "Win32_Graphics_Direct2D_Common",
  "Win32_Graphics_DirectWrite",
  "Win32_Graphics_Dxgi_Common",
  "Win32_Graphics_Gdi",
  "Win32_Graphics_Imaging",
  "Win32_System_Com",
  "Win32_System_LibraryLoader",
  "Win32_System_Registry",
  "Win32_System_Threading",
  "Win32_UI_Accessibility",
  "Win32_UI_HiDpi",
  "Win32_UI_Input_KeyboardAndMouse",
  "Win32_UI_Shell",
  "Win32_UI_TextServices",
  "Win32_UI_WindowsAndMessaging",
]
```

The `Win32` mega feature is not enabled. Feature names match the namespace path. There is no separate fallback API for these paths.

Manifest embedded in the binary:

```xml
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="1.0.0.0" name="Lng.Pill"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
```

The `SetProcessDpiAwarenessContext` call in `main` is required even with this manifest.

## 6. Window

Pill class `LngPill`, tray class `LngTray`. The pill has no `CS_DROPSHADOW`. The class cursor is `IDC_ARROW`. The background brush is null.

The pill extended style is exactly `WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW`. The ordinary style is `WS_POPUP`. `WS_EX_TRANSPARENT`, `WS_EX_APPWINDOW`, and a title are not set. The window is not in Alt+Tab and gets no taskbar button. The owner is `NULL`.

`WM_MOUSEACTIVATE` returns `MA_NOACTIVATE`. Showing is `ShowWindow(SW_SHOWNOACTIVATE)`. `SetForegroundWindow` is never called on the pill `HWND`.

Showing a frame: Direct2D draws into an offscreen premultiplied BGRA (a WIC bitmap `GUID_WICPixelFormat32bppPBGRA`, or a buffer that the same format fills). Then `UpdateLayeredWindow` with `ULW_ALPHA`, with no color key. `BLENDFUNCTION`: `BlendOp = AC_SRC_OVER`, `BlendFlags = 0`, `SourceConstantAlpha = 255`, `AlphaFormat = AC_SRC_ALPHA`. `pptDst` coordinates and the size are physical screen pixels. The source DC is a 32 bpp top-down DIB, selected into a DC compatible with `GetDC(NULL)`. After the call, the DC and the screen DC are released. The DIB cache is recreated when the size changes.

Only `UpdateLayeredWindow` sets the on-screen position and size. A parallel `SetWindowPos` is not sent every frame. `WM_DPICHANGED` does not accept the rectangle the system suggests: geometry is recomputed from the anchor and the DPI of its monitor. `WM_DISPLAYCHANGE` does the same.

The hit test does not include `WS_EX_TRANSPARENT`. In `WM_NCHITTEST` the point is converted to a bitmap pixel. Then `pill_geom::hit_segment` decides, not a shadow-alpha threshold:

- a point outside the rounded pill body, including zero alpha in the margins and nonzero alpha of the blurred shadow, yields `HTTRANSPARENT`;
- a point inside the body yields `HTCLIENT`, even if it landed in a gap between labels: gaps are divided between segments in advance.

The shadow does not take a click away from the text field. `WM_SETCURSOR` over the client sets `IDC_ARROW` and returns `TRUE`.

The click is handled on `WM_LBUTTONDOWN`. `WM_LBUTTONDBLCLK` is ignored, so the second strike does not send a second message. The right button on the pill does not open a menu. An ordinary press on an inactive segment still switches at press time. A press on an installed active segment captures only this window and previews movement; it selects a different installed segment only on valid release.

Frame assembly:

1. An analytical mask of the outer pill (pixel center inside the capsule is 255, otherwise 0).
2. The mask is shifted by `(0, px(2))` and blurred with three passes of a separable box blur of radius `px(8)`.
3. A premultiplied black shadow with alpha 0.20 is built from the mask.
4. Direct2D, over a transparent buffer, draws the fill, the hairline, the capsule, and the text.
5. The pill frame is placed over the shadow (`C over S`).
6. The buffer is shifted down by the current show animation rise and multiplied by the show or hide opacity.

`WM_SETTINGCHANGE` with the string `ImmersiveColorSet` is handled only by the tray window, so the two windows do not paint the accent twice.

## 7. Focus, caret, position

On every significant event the UI increments the focus generation. A UIA answer with a foreign generation is discarded.

Classify actual input focus, not readable text on arbitrary controls. Buttons (including split buttons, radio buttons and checkboxes), links, sliders, thumbs, menu items, tabs, list/tree items, toolbar/pane chrome and the desktop are negative even if their labels expose TextPattern. Explicit read-only controls are not editors.

Ordinary Edit focus includes password Edit even without ValuePattern. ComboBox requires an explicitly writable field. Documents and custom providers require an active insertion range plus affirmative writable evidence. A whole browser document is not proof of text entry. Native early display requires a writable Edit/RichEdit caret whose HWND is the exact foreground input, never a sibling in the same top-level window.

An accessibility default-action invocation in the current window dismisses the displayed frame, including toolbars that keep keyboard focus in the editor. Only a later caret movement event from the same native input, past the short hide interval and with a freshly checked active caret, may restore it when keyboard focus has not moved. An unrelated control position change does not restore it. This does not install a mouse or keyboard hook; silent controls that emit no observable event are not inferred from input.

The position pipeline runs only after a positive classification, strictly in this order:

1. If TextPattern2 is present: `IUIAutomationTextPattern2::GetCaretRange`, then `GetBoundingRectangles`. Use the first finite rectangle with positive height, including a zero-width insertion caret, only when GetCaretRange reports it is active. UIA rectangles are physical screen pixels, because the process is declared per-monitor DPI v2, and they are not multiplied by DPI a second time.
2. Otherwise, if the element bounding rectangle height is ≤ 80 physical pixels, that rectangle is the anchor. The threshold of 80 is not scaled.
3. Otherwise `GetGUIThreadInfo` for the top-level window's thread. `rcCaret` is in `hwndCaret` client coordinates; both points are converted to screen, `ClientToScreen` of the top-left and bottom-right corners. A nonempty rectangle is used.
4. Otherwise the pill is placed above `GetCursorPos`: the bottom of the pill body (without the shadow) is `px(12)` above the cursor point.
5. If there is no text classification, the pill hides. The cursor by itself is not an anchor.

A nonempty caret rectangle has width or height greater than zero. A caret one physical pixel wide is valid.

While UIA has not answered yet, the UI may show the pill early only from a positive caret in `GetGUIThreadInfo` (steps 3–4). For Chrome and other fields where the Win32 caret is empty, showing waits for a positive UIA answer. A foreground change with an empty Win32 caret immediately starts the 80 ms hide timer and does not wait for UIA: a stuck game provider does not leave the pill on screen. If a late UIA answer of the same generation is still positive, the pill is shown immediately.

The UIA worker queries `GetFocusedElement`. Its nearest native host must match the current input HWND or be on its ancestor/descendant chain within the exact foreground root. This supports controls that report native focus on a container and accessibility focus on the nested host, but sibling notifications do not supersede current focus or authorize a frame. The focused HWND from the foreground queue owns input even when its active caption HWND is absent or different. There is no arbitrary ElementFromHandle fallback. Recheck focused element identity after provider calls and current native input before applying the result. On `LOCATIONCHANGE` of text that is already classified, at most one pending caret refinement is queued to UIA; intermediate events collapse. A Win32 rectangle, if there is one, is applied by the UI immediately, without waiting for UIA.

`EVENT_OBJECT_HIDE` and `EVENT_OBJECT_DESTROY` of the current focus start the hide timer. `EVENT_OBJECT_LOCATIONCHANGE` does not start a hide. Events are filtered by the current element or its `hwnd`. The position is applied once per queue drain, even if many moves arrived in that time.

The generation increments on focus, foreground, hide, and destroy events that the UI considers at all.

Placement, with every quantity already in physical pixels:

- Horizontally, the center of the pill body matches the center of the anchor rectangle. For the cursor, the center is the point itself.
- The gap between the bottom of the pill body, without the shadow, and the top of the anchor is `px(8)`. For the cursor it is `px(12)` above the point, as in step 4.
- The whole window rectangle, including the shadow, is clamped into `rcWork` of the monitor from `MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST)` with a margin of `px(4)`.
- If the window does not fit above the anchor in `rcWork`, it flips below the anchor: top of the body = bottom of the anchor + `px(8)`. For the cursor, top of the body = `y + px(12)`.
- If it still does not fit, the window is pressed against the nearest edge of the already inset work area.
- The horizontal axis is clamped the same way. After the uniform shrink in section 4 the window must fit; the clamp is the last safety net.

The integer center is computed by floor; a one-pixel asymmetry is acceptable. The monitor is chosen from the anchor point before clamping, and the pill is not stretched across two monitors.

The UIA element rectangle is read through `get_CurrentBoundingRectangle`. A UIA cache request is not used.

The hide timer is `SetTimer` for 80 ms. The handler kills it immediately. It is one shot, not a polling period. A positive classification kills it before it fires.

## 8. Layouts and switching

On every applied focus, accepted change, or click validation, the UI calls `GetKeyboardLayoutList`: the first call learns the count, the second fills the buffer. Three `HKL` values are not hard-coded. An unavailable list at initial focus hides the pill; an unavailable list never authorizes an outgoing switch.

Validate that the active and focused windows returned by `GetGUIThreadInfo(0)` belong to the remembered top-level owner. Read the layout of the actual focused window's thread via `GetWindowThreadProcessId` and `GetKeyboardLayout` (never `GetKeyboardLayout(0)`: that is the pill's thread). Compare the low 32 bits of `HKL`. If the active value is not in the installed list, append it for display only; it is never a switch destination. Use index 0 only when there is no authoritative layout yet at initial focus.

A pure function computes the short code. Next to it, the system adapter in `switch_layout` does the following: `LANGID = LOWORD` of the low 32 bits of `HKL`, then `GetLocaleInfoW(langId, LOCALE_SISO639LANGNAME)`. An empty two-letter string is replaced by a read of `LOCALE_SISO639LANGNAME2`. The country for the suffix is `LOCALE_SISO3166CTRYNAME`. Already obtained strings go into the pure function, with no Win32 types.

Code rule:

1. ASCII is uppercased. Non-ASCII is discarded.
2. Replacement table: `KK` → `KZ`. There are no other replacements.
3. An empty string becomes four hexadecimal digits of `LANGID` in uppercase.
4. If two or more items then share one code, each of them gets a hyphen and the ISO 3166 country in uppercase.
5. If there is no country, the low 32 bits of `HKL` are used instead, eight hexadecimal digits.
6. If the code with the country still collided, a hyphen and the same eight digits are appended.
7. If that still collided, `-2`, `-3`, and so on are appended in list order. Every segment has a unique label.

On the owner's machine `0x0419` → `ru` → `RU`, `0x043F` → `kk` → `KZ`, `0x0409` → `en` → `EN`. This trio has no country suffix. The form `EN-US` appears only on a real collision, for example `0x0409` and `0x0809`.

A click calls `switch_layout::request(target_hwnd, hkl)`. The function checks `IsWindow`. The message goes to the top-level window, not to the control and not to our `HWND`:

```text
PostMessage(target_hwnd, WM_INPUTLANGCHANGEREQUEST, 0, (LPARAM)hkl)
```

`ActivateKeyboardLayout` is not called. Success is a nonzero `PostMessage` result. Failure does not move the capsule and does not raise the process integrity.

TSF subscription on the UI thread uses `ITfSource` from `ITfThreadMgr` and advises `ITfInputProcessorProfileActivationSink`. The sink only posts `WM_APP_LAYOUT` for active notifications. It neither applies the callback's `HKL` nor reads UIA or draws. TSF and the 24 ms layout-only timer use the same focus-scoped read and reconciliation in section 3, on the UI thread. With regular timer delivery and no TSF wake, a layout Windows has already applied can pass the unchanged 45 ms validation by the third tick (up to 72 ms nominal); Windows switcher/queue delays and the animation duration are separate. The last-good root/input HWND/thread may survive a transient unknown classification only as a layout observation witness. On a confirmed external change, re-show requires a fresh matching caret. Virtual fields require an explicitly non-password boolean (defaults disabled) and an active insertion rectangle; no element-box or cursor fallback. Definite non-text focus, a changed native input, or shutdown stops observation.

## 9. Accent color

Source, in order:

1. `Windows.UI.ViewManagement.UISettings::GetColorValue(UIColorType::Accent)`. The R, G, and B channels are taken. The system color's alpha is discarded.
2. If the call fails: the registry value `HKCU\Software\Microsoft\Windows\DWM\AccentColor`, a `DWORD` in `0xAABBGGRR` order. The low byte is R, the next is G, then B. The high byte is not used.
3. If the registry value is missing too: the fallback color `RGB(0x00, 0x78, 0xD4)`, so the capsule is still filled. This is the only fallback color.

The `UISettings` instance lives until exit. The `ColorValuesChanged` subscription only sends `WM_APP_ACCENT` from its handler. Removal is `RemoveColorValuesChanged` on exit. In parallel the tray window listens for `WM_SETTINGCHANGE`: if `lParam` is the string `ImmersiveColorSet`, the color is read again. There is no accent poll. A color change repaints the current frame with no separate animation and rebuilds the tray icon.

Capsule letter color is computed in `accent` on `f64`. An sRGB channel `c` in the range 0..1: when `c ≤ 0.04045` the linear value is `c / 12.92`, otherwise `((c + 0.055) / 1.055)^2.4`. Relative luminance `L = 0.2126 R + 0.7152 G + 0.0722 B`. The contrast of two luminances is `(Llighter + 0.05) / (Ldarker + 0.05)`. Letters are white when the contrast of white (`L = 1`) against the accent is greater than or equal to 4.5. Otherwise the letters are black. The 4.5 threshold is a contrast ratio, not a luminance cutoff. Choosing whichever of white or black has the higher contrast is not allowed: that choice would paint `#0078D4` black.

A concrete edge follows: system blue `#0078D4` has `L ≈ 0.182` and a white contrast of about 4.53, so the letters are white, even though the contrast of black is slightly higher (about 4.64). Dark accent `#004E8C` also gets white letters. Yellow `#FFB900` gets black letters: the contrast of white is about 1.72. A black accent gives white letters, and a white accent gives black letters. Inactive labels do not go through this calculation and stay `#6B6B70`.

## 10. Tray and startup

The mutex `Local\LngPill` is created with `CreateMutexW` for the life of the process. `ERROR_ALREADY_EXISTS` means an immediate exit with no icon and no window.

The tray window is a hidden `WS_POPUP` with `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`, zero size, not shown. It receives the icon callback and the menu. Class `LngTray`.

The icon is added with `Shell_NotifyIconW`: `NIM_ADD`, `uID = 1`, flags `NIF_MESSAGE | NIF_ICON | NIF_TIP`, callback `WM_TRAYICON`, then `NIM_SETVERSION` to `NOTIFYICON_VERSION_4`. The tooltip is "Layout at the caret".

The 16×16 and 32×32 icon is built at runtime: a light rounded silhouette `#F4F4F5` and a smaller capsule of the current accent, with no letters, through a DIB and `CreateIconIndirect`. On an accent change the icon is replaced (`NIM_MODIFY`, the old `HICON` is destroyed). If the icon cannot be built, `LoadIconW(NULL, IDI_APPLICATION)` is used, so the quit item still exists.

If `NIM_ADD` fails, the process does not exit: the pill works, and the icon is added again on the broadcast `RegisterWindowMessageW("TaskbarCreated")` and once more on the first `EVENT_SYSTEM_FOREGROUND` if the icon is still missing. There is no periodic retry. The same `TaskbarCreated` restores the icon after Explorer restarts.

A menu of three entries, with no other items and no settings window:

- "Run at startup" — checkable;
- a separator;
- "Quit".

`NIN_SELECT`, `NIN_KEYSELECT`, and `WM_CONTEXTMENU` open the menu. Coordinates come from the callback `lParam`. If the point is in the lower half of `rcWork`, the menu uses `TPM_BOTTOMALIGN`, otherwise `TPM_TOPALIGN`. If the point is in the right half, `TPM_RIGHTALIGN`, otherwise `TPM_LEFTALIGN`. Immediately before `TrackPopupMenu` the only allowed `SetForegroundWindow` is permitted, and only on the tray window; immediately after, `PostMessage(WM_NULL)`. That call stays forbidden on the pill and for a layout change.

Run at startup: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value name `Lng`, type `REG_SZ`. The data is the exe path from `GetModuleFileNameW` in quotes. Until the user checks the item, the value is not created, including on the first launch. The check mark is present only if the value exists and, after one pair of quotes is removed, the path matches the current exe case-insensitively. Turning it on overwrites the value with the current path. Turning it off deletes the value with `RegDeleteValueW`.

"Quit" runs the shutdown order from section 5.

At sign-in the process stays silent until focus is in text.

## 11. Pure logic and tests

`layout_codes`, `pill_geom`, and `accent` do not import `windows` and are checked with `cargo test`. The signatures below are ones the implementation must cover. The expected values are part of the contract.

`layout_codes`:

```rust
pub struct LayoutIn {
    pub hkl_low: u32,
    pub lang: u16,
    pub iso639: Option<String>,
    pub iso3166: Option<String>,
}

pub struct LayoutLabel {
    pub hkl_low: u32,
    pub text: String,
}

pub fn assign_labels(items: &[LayoutIn]) -> Vec<LayoutLabel>;
pub fn click_target(clicked: usize, active: usize) -> Option<usize>;
```

`click_target` returns `None` when the indices are equal, otherwise `Some(clicked)`.

`assign_labels` tests:

| Input | Expected |
| --- | --- |
| one `0x0419`, `iso639 = ru` | `RU` |
| one `0x043F`, `iso639 = kk` | `KZ` |
| one `0x0409`, `iso639 = en` | `EN` |
| the owner's trio in order `0x0419`, `0x043F`, `0x0409` | `RU`, `KZ`, `EN` with no suffixes |
| `0x0409` / `US` and `0x0809` / `GB`, both `en` | `EN-US`, `EN-GB` |
| one `en` with no pair | `EN`, the country is not added |
| empty `iso639`, `lang = 0x043F` | `043F` |
| two identical `en` / `US` with different `hkl_low` `0x00000409` and `0x00010409` | `EN-US-00000409` and `EN-US-00010409` |
| empty `iso3166` on an `en` collision | a suffix of eight `HKL` digits, with no invented country |

Input case `kk` and `KK` both yield `KZ`. The result order equals the input order.

`accent`:

```rust
pub struct Rgb { pub r: u8, pub g: u8, pub b: u8 }

pub fn rgb_from_aabbggrr(dword: u32) -> Rgb;
pub fn relative_luminance(rgb: Rgb) -> f64;
pub fn capsule_text_is_black(rgb: Rgb) -> bool;
```

`DWORD` parsing tests: `0x000000FF` → `(255, 0, 0)`; `0x0000FF00` → `(0, 255, 0)`; `0x00FF0000` → `(0, 0, 255)`; `0xA1B2C3D4` → `(0xD4, 0xC3, 0xB2)`, and the high byte `0xA1` goes nowhere.

Letter tests: `(0, 78, 140)` → white (`capsule_text_is_black` is false); `(255, 185, 0)` → black; `(0, 120, 212)` → white, because the contrast of white is about 4.53 and the threshold is met, even though the contrast of black is slightly higher; `(0, 0, 0)` → white; `(255, 255, 255)` → black. The threshold is the contrast of white ≥ 4.5. The luminance literal `0.179` and a "whose contrast is greater" comparison do not belong in this function.

`pill_geom`:

```rust
pub fn px(logical: i32, dpi: u32) -> i32;
pub fn ease_out_cubic(t: f64) -> f64;

pub struct Rect { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }

pub struct PlaceInput {
    pub anchor: Rect,
    pub cursor_fallback: bool,
    pub pill_body: (i32, i32),
    pub shadow_pad: i32,
    pub work: Rect,
    pub gap: i32,
}

pub struct HitSeg { pub index: usize, pub x0: i32, pub x1: i32 }

pub fn place(input: &PlaceInput) -> (i32, i32);
pub fn hit_segment(x: i32, y: i32, pill: Rect, segs: &[HitSeg]) -> Option<usize>;
```

`ease_out_cubic(0) = 0`, `ease_out_cubic(1) = 1`, `ease_out_cubic(0.5) = 0.875`. `px(32, 96) = 32`, `px(32, 144) = 48`, `px(1, 144) = 2`.

`place` on a work area `(0, 0, 1920, 1080)`, with the clamp field already passed as the inset rectangle `(4, 4, 1912, 1072)`, body `120×32`, shadow 12, window `144×56`:

| Anchor | gap | Cursor | Window top-left |
| --- | --- | --- | --- |
| `(500, 400, 2, 18)` | 8 | no | `(429, 348)` |
| `(500, 10, 2, 18)` | 8 | no | `(429, 24)` — it did not fit above, flip under the anchor |
| `(100, 30, 0, 0)` | 12 | yes | `(28, 30)` — it did not fit above the point, flip under the cursor |
| anchor center x = 1900, anchor `(1899, 400, 2, 18)` | 8 | no | x pressed to `1916 - 144 = 1772`, y as in the free placement above |

The capsule boundary counts as a hit. For a body `(12, 12, 92, 32)` and segments with the boundary `x = 58` (the middle of the gap between boxes of 40 and 40 with an outer margin of 3): point `(0, 20)` → `None`; `(20, 28)` → `Some(0)`; `(70, 28)` → `Some(1)`; the bounding-rectangle corner `(12, 12)` lies outside the radius and yields `None`; the top of the left cap at a distance of exactly the radius is inside segment 0.

`present`, `focus_track`, `switch_layout`, and `tray` are not substituted by these tests. Their check is manual acceptance.

## 12. Budget

The working-set target after idle is about 5–10 MB. This is not a limiter: the process has no memory watchdog, no restart on a threshold, and no custom allocator. The check is one: a release build with the profile from section 5, Task Manager, private working set, about 10 s after start, when focus is not in text and the animation timer has been killed.

To land in the target, the binary does not pull in the `Win32` mega feature, does not draw through WebView, and does not keep a frame cache. One pill bitmap of the current size and the tray icon are alive at the same time. Outside text focus and transitions both threads sit in `GetMessage` and the process's CPU time is about zero. During text focus the inexpensive timer reads the focused thread's layout; an unchanged value does not redraw the pill.

A stuck UIA call does not spin the loop on the UI thread. It can delay only the next classification request. That is described in the risks, and a third thread is not added for it.

## 13. Acceptance

The owner checks the release build by hand. Each item either passes or matches an explicitly accepted limitation in section 14.

- Notepad: focus in text shows the pill above the caret. The pill stays while focus is in the field; it does not flash and go out.
- The Chrome address bar and a page input field show the pill. A click on another code changes the layout of that Chrome window.
- One Electron app, VS Code, or Telegram: the pill is at the text field, a click changes that window's layout and does not change the layout of a neighboring Notepad window.
- The next typed character arrives already in the new layout. The caret stays in the same field, and focus does not move to the pill.
- A click on the already active code changes nothing.
- Win+Space and Alt+Shift change the field's layout and the capsule without a restart. A hidden pill may reappear at that same currently valid caret; it never reappears from a stale, invalid, or password focus.
- A click on the desktop and on a button hides the pill. On a button and on the empty desktop it does not appear at the cursor.
- A password field shows the pill.
- At the left, right, top, and bottom edges of the monitor, and at the taskbar, the whole pill is visible together with its shadow, with no half clipping.
- Changing the Windows accent recolors the capsule without a restart.
- A light accent, for example yellow `#FFB900`, gives black letters on the capsule. Blue `#0078D4` gives white letters: the contrast of white is about 4.53. Dark accent `#004E8C` also gives white letters.
- Inactive codes are gray, with no capsule of their own. There are no flags, full names, or icons.
- Alt+Tab and the taskbar do not contain the pill.
- A second launch does not add a second tray icon.
- The Kazakh layout is labeled `KZ`. Russian is `RU`, English is `EN`.
- Win+Space and Alt+Shift keep working as system shortcuts and are not redefined by the utility.
- After idle, the release process in Task Manager sits around 5–10 MB.

If Chrome or another Chromium window did not change layout, that is checked against the first risk, and it is not fixed by injecting input.

## 14. Risks

Chromium windows and some Electron windows accept `WM_INPUTLANGCHANGEREQUEST` and do nothing. A window at higher integrity silently drops `PostMessage` from our medium process because of UIPI. If `PostMessage` returned an error, the capsule stays on the old segment. If the message was delivered but the thread layout did not change, two agreeing `GetKeyboardLayout` reads after the request grace period restore the actual segment. `SendInput`, a focus change, and an administrator manifest are not used to work around this.

For some controls of our own, UIA does not give a caret rectangle. Then, and only if the element is already recognized as text, the anchor is taken from the single-line rectangle, then from `rcCaret`, and only then from the cursor point `px(12)` above. A negative classification does not stick to the cursor: the desktop, a button, and a game stay without a pill. A stuck UIA provider does not block the UI thread; with an empty Win32 caret the pill hides on the 80 ms timer, and a late answer is applied only to the same focus generation.

`EVENT_OBJECT_LOCATIONCHANGE` arrives often and not only from our field. The callback skips foreign `hwnd` values and keeps at most one pending point plus an `OBJID_CARET` flag. The UI applies the latest position once per queue drain, and the UIA thread does not accumulate intermediate requests. There is no caret polling loop or permanent timer because of this event.

The 5–10 MB budget is an acceptance target, not runtime behavior. One look at the release build in Task Manager after idle is enough. The code does not exit the process, disable the pill, or drop a cache on a memory threshold. If the number is above the target, dependencies and the number of live bitmaps are cut, not the user scenario.

## 15. Out of scope

- Do not embed WebView, Electron, WPF, WinUI, or Tauri.
- Do not change the layout globally and do not call `ActivateKeyboardLayout` on our thread.
- Do not call `SendInput`, `keybd_event`, `AttachThreadInput`, `SetFocus`, or `SetForegroundWindow` to switch the layout or to click the pill. The only `SetForegroundWindow` is on the tray window immediately before its menu.
- Do not register or cancel Win+Space and Alt+Shift.
- Do not draw flags, full language names, or language icons on the pill.
- Do not paint the pill chrome in the Windows dark theme.
- Do not make a settings window, other than the one run-at-startup item and the "Quit" item.
- Do not write the `Run` value on first launch without an explicit check.
- Do not send telemetry, do not open the network, and do not update ourselves.
- Do not require administrator and do not raise integrity for someone else's window.
- Do not use a color key, `WS_EX_TRANSPARENT`, or `CS_DROPSHADOW`.
- Do not show a console.
- Do not hide the pill on a password field.
- Do not hard-code a list of three `HKL` values and do not trim the list to three.
- Do not poll in a loop with sleep or watch layouts outside a classified text focus.
- Do not keep a blocklist of games and fullscreen applications.
- Do not install a custom panic hook.
