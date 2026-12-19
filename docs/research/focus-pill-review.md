# Focus Pill Review: Caret Tracking, Geometry, and Visibility Lifecycle

Scope: `src/focus_track.rs`, `src/present.rs`, `src/pill_geom.rs`, `src/switch_layout.rs`,
`src/tray.rs`, `src/auto_edit.rs`, plus `SPEC.md` invariants. No source/test files were changed.
Method: static read on Linux. The Windows crate cannot be compiled or run here; all Win32/UIA
runtime claims (menu flags, UIA provider behavior, cross-DPI rectangles, tray foreground) are
marked **unverified on Linux** and need Windows tests/manual checks.

## 1. Every path that can paint (and what validates it)

| Path | Anchor source | Validation before paint | Gaps |
| --- | --- | --- | --- |
| `on_focus` early native show (`focus_track.rs:365-368`, `466-472`) | `read_caret(root).rect` | input/thread match, `hwndFocus==hwndCaret==input`, class Edit/RichEdit, `!ES_READONLY` (`613-628`) | No visible/iconic/menu-mode/client-rect bounds check; if `GUI_CARETBLINKING` with `rect=None`, falls through to cursor fallback |
| `on_uia` V_POS (`235-236`, `449-464`) | UIA caret rect, else element rect, else native caret, else cursor | generation + `foreground_input(target)==pod.input` (`211-214`); `text_verdict` (`1158-1166`) | UIA rect unvalidated (can be offscreen/huge); `None` falls back to cursor; no freshness check |
| `on_uia` V_MAYBE (`238-245`, `466-472`) | native caret rect or cursor | generation + input; `classify_native_caret` | Uncertain classification can still reveal via cursor when caret is "positive" but `rect=None` |
| `on_uia` refine (`228-233`) | UIA/scintilla rect | generation + input + `TEXT_KNOWN && has_rect` | Calls `present::show_at` directly: no witness/observation check, no freshness, no `reveal`, no layout refresh; a V_POS refine while hidden is ignored |
| `on_uia` external/layout reveal (`215-226`, `511-539`) | UIA rect (virtual) or native caret rect | witness + current input + `has_rect==1` used as proof of non-password; external `resolve` skips Scintilla | Password proof is inferred from geometry; no rect bounds; Snapshot freshness absent; hidden layout reveal fails for Scintilla because `resolve` skips `scintilla_caret` when `external_focus!=0` (`1059`) and `class_matches` excludes Scintilla |
| `recover_on_caret` (`430-443`) | native caret rect, else layout/UIA revalidation | armed tick + `moved.hwnd==input` + witness + foreground input | No cursor fallback (good); geometry unvalidated |
| `apply_move` / moved after batch (`396-420`, `332-340`) | `read_caret(target).rect` | `TEXT_KNOWN`, `moved.hwnd==focus` **unless `id_object==OBJID_CARET`** | Direct `present::show_at` without `reveal`/witness/owner check; any foreign `OBJID_CARET` event bypasses hwnd filter; no bounds check |
| `present::set_labels` (`129-148`, `990-1034`) | stored `self.anchor` | `on_screen`, `anchor_owner==labels_owner` | Does not verify `anchor_owner==active_owner()` or witness; reuses stored anchor |
| `present::on_display_change` (`231-237`) | stored `self.anchor` | `on_screen && anchor_owner.is_some()` | Repositions stale anchor after monitor/DPI topology change; no focus revalidation |

`present::show_at` (`150-165`) itself requires `switch_layout::active_owner()` (TEXT_KNOWN + TARGET)
but performs **zero** geometry validation, does not cancel drag, and silently returns if labels are
not ready.

## 2. Findings, ranked by severity

### H1 (Critical) — Cursor fallback places the pill at an arbitrary mouse position
`show_classified` (`449-464`), `place_caret_or_cursor` (`466-472`), and `classify_native_caret`
(`613-623`) allow showing with `cursor_fallback=true`:
- `classify_native_caret` returns `positive = rect.is_some() || GUI_CARETBLINKING` (`619-623`).
  A blinking caret whose `rcCaret` is empty/zero-size/`ClientToScreen` failed has `positive=true,
  rect=None`; `place_caret_or_cursor` and the V_MAYBE branch then paint at `GetCursorPos()`
  (`691-702`), even though the correct action is "geometry unreliable -> hide".
- A V_POS Edit with no UIA TextPattern rect and no native caret (Chrome password/custom/Electron
  field, or UIA element taller than 80 px so `element_anchor` returns `None`) also paints at the
  mouse. Typing in one app while the pointer is parked over another monitor/window produces a pill
  at the pointer, violating "near actual active text caret" and "never obstruct unrelated UI".
- `show_classified(None)` does not even require the pointer to be inside the foreground root or
  its monitor. There is no recent-mouse gate.
Fix: remove unconditional cursor fallback from `select_anchor`; if geometry is absent, `arm_hide(false)`.
If product keeps SPEC step 4, gate it on: source is a verified native Edit/V_POS, pointer is inside
the foreground root's client rect and same monitor, and pointer has moved recently; otherwise hide.

### H2 (Critical) — Any virtual child `HIDE`/`DESTROY` permanently hides the pill while focus is still in text
`on_gone` (`381-394`) accepts `OBJID_CLIENT` with `child!=0` whenever `same_focus(hwnd)` is true. In
Chromium/Electron all DOM elements share the focused native HWND (`Chrome_RenderWidgetHostHWND`), so
any DOM node hiding/destroying (autocomplete list closing, live region update, DOM rerender, tab
content update) emits `EVENT_OBJECT_HIDE`/`DESTROY` with `idObject=OBJID_CLIENT`, `idChild!=0`,
`hwnd==FOCUS_HWND`. Code increments `GEN`, cancels pending jobs, sets `TEXT_KNOWN=false`, and only
calls `arm_hide(true)` — **no reclassification job is enqueued**. The pill disappears 80 ms later
and stays hidden (recovery only works for `RECOVERY_SINCE`, which `on_gone` zeroes at `389`) until a
new focus/foreground event. This is "pill vanishes while typing" in browsers.
Fix: for an `OBJID_CLIENT` child event under the shared input, treat it as *possibly stale focus*:
increment generation, cancel pending, enqueue a fresh full `Job` (refine=false, current root/target)
for the new generation, and arm the hide timer with witness retained. `V_POS` re-reveals before 80 ms
if focus is still text; `V_NEG`/`V_MAYBE` leaves it hidden. Also timestamp it (H11).

### H3 (High) — No plausibility validation for stale/offscreen/huge geometry; `place` overflow
- `first_positive` (`1247-1259`) accepts any finite double, then `phys` (`1261-1263`) clamps
  `1e300` to `i32::MAX`. `element_anchor` (`1265-1279`) accepts width up to `i32::MAX`, ignores
  offscreen coordinates (`-32000,-32000` from minimized windows/providers), and ignores height/width
  overflow. `screen_caret` (`639-672`) checks only "both dimensions <= 0" initially (`643`, `663`),
  so inverted/zero-height rects and offscreen `ClientToScreen` results pass; it never checks the caret
  against the input client rect or a monitor.
- `monitor_work` (`present.rs:1792-1826`) picks `MonitorFromPoint(...DEFAULTTONEAREST)` and, when
  `GetMonitorInfoW` fails, fabricates `point±(2000,1200)` (`1810-1813`), which can place the pill
  outside every real monitor. If anchor is stale/offscreen, `MonitorFromPoint` returns the nearest
  monitor and `place` clamps the pill to that monitor's edge: a visible pill at an unrelated screen
  edge instead of hiding.
- `pill_geom::place` (`37-67`) uses unchecked `i32` arithmetic (`anchor.x + anchor.w/2`,
  `center_x - body_w/2 - pad`, `anchor.y - gap`, `anchor.y + anchor.h + gap`). Huge anchors panic in
  debug and wrap in release (`pill_geom` tests below show a negative-extreme anchor landing on the
  right edge instead of the left).

### H4 (High) — `pill_geom::place` / `clamp_axis` are inconsistent when window exceeds work area
`clamp_axis` (`100-110`): `max_origin = work_origin + work_size - size`. If `size > work_size`,
`max_origin < work_origin`; an origin below `work_origin` returns `work_origin` (overflowing right),
while an origin above it returns `max_origin` **outside** the work area on the left/top. With
`work.w=0` (`monitor_work` allows it, `present.rs:1821-1822`) or `fit_scale` returning `1.0` when
`fit_w<=0` (`1528-1530`), the pill is placed at negative coordinates outside the monitor. No
sanitization for negative `pill_body`, negative `shadow_pad`, negative `gap`, or negative anchor
`w/h` (`anchor.w=-10` shifts center left).

### H5 (High) — Stale UIA results and hidden-refine; UIA worker blocked by `auto_edit`
- `UiaPod` (`focus_track.rs:114-126`) carries no timestamps/sequence of when the query started, and
  `on_uia` refine (`228-233`) applies `pod_rect` with `present::show_at` even if the caret moved while
  the provider was answering. `resolve` rechecks element identity and foreground input (`1075-1076`)
  but not caret position; a slow provider or caret move during the call can place the pill at the old
  caret. `job.generation` only covers focus epochs, not caret movements within one field.
- Refine with `V_POS` while `TEXT_KNOWN==false` (e.g., pill hidden by an 80 ms timer after V_MAYBE
  or an external hide, same generation) is dropped (`230-232`); it should re-authorize via `reveal`.
- `resolve` skips `scintilla_caret` for external jobs (`1059-1067`), so `reveal_after_layout` for a
  hidden Scintilla field cannot restore the pill; `class_matches` (`678-689`) also excludes Scintilla.
- `auto_edit::apply` runs synchronously on the UIA message loop (`180-252`, called at
  `focus_track.rs:974-976`), sleeps 10 ms then 32 ms (`233-235`), and `replace_edit`/`msg` can block
  in `SendMessageTimeoutW` for up to 65 ms per call (`316-361`). Typing a space followed by a focus
  change can stall the new field's classification past the 80 ms hide timer (flash/hide/reappear).
  Fix: make correction work stepwise/non-blocking on the UIA thread; timestamp jobs and compare
  `job.started_ms` with last `LOCATIONCHANGE`/caret move and drop stale rects; reclassify instead.

### H6 (High) — Foreign `OBJID_CARET` events and direct `show_at` bypass witness/owner validation
`hook_proc` (`817-830`) accepts any `EVENT_OBJECT_LOCATIONCHANGE` with `id_object==OBJID_CARET`
while `TEXT_KNOWN`, regardless of `hwnd`. `apply_move` (`396-420`) then bypasses the `moved.hwnd !=
focus` check when `caret_object` is true and calls `present::show_at` directly with
`read_caret(target).rect`. Any other process's caret-location event can therefore re-issue a paint
for our target using its current/possibly stale caret coordinates, without `reveal`, witness match,
generation consistency, or layout check. `apply_batch` (`332-340`) has the same direct `show_at`
after `queued_full` (even if the queued focus event was rejected and did not increment `GEN`). Fix:
require `moved.hwnd == foreground_input(root)` (not just caret object), and route through
`reveal(anchor, false, GEN)` / `observation_owner()` so witness, labels, and hide timer stay
consistent; drop if the owner changed.

### H7 (High) — No above/below hysteresis; flip animates across the caret
`place` always prefers above if it fits (`pill_geom.rs:60-64`). With real metrics at 96 DPI
(body 32, pad 16, gap 8, caret 18), above fits at `anchor.y >= 56` and flips below at `y=55`.
Window top jumps from `y=4` to `y=69` (Δ=65 px < `px(80)=80`), so `aim_motion` (`present.rs:1036-1047`,
`1608-1610`) eases the pill across the caret/text over 160 ms; moving back across the threshold
oscillates (jitter + obstruction of typed text). At 144 DPI the jump is ~99 px vs threshold 120, same
problem. Add sticky-side hysteresis (`place_sticky`) and do not ease a side flip.

### H8 (Medium) — Presenter failure/display-change leaves ghost pixels or stale placement
- `place_current` (`present.rs:990-1034`): if `layout_now` fails it frees hit + cancels drag but does
  **not** hide; existing `on_screen` pixels stay visible and inert. If `redraw`/`draw_once`
  (`1237-1241`, `1243-1325`) fails (DIB/compose/`UpdateLayeredWindow` failure during display reset,
  lock, resource pressure), `begin_hide` is not called and `placed_owner` may remain set; old pixels
  stay on screen with no hit snapshot and no timer (if settled) indefinitely. On failure call
  `hide_now()` (or `begin_hide`) and clear `placed_owner`/state; report failure so focus_track can
  revalidate (`needs_reveal`/layout tick).
- `show_at` when `!labels_ready()` (`158-160`) stores a new anchor but returns; if the window was
  hidden, the later `set_labels` only places when `on_screen` (`144-145`), so the frame never shows.
- `on_display_change` (`231-237`) repositions using the stored anchor without checking
  `anchor_owner == active_owner()` or witness; after monitor unplug/DPI change a stale anchor is
  clamped onto a different monitor instead of hidden/re-read. Revalidate/re-read caret; if unfocus
  or implausible, hide.
- `present::release`/`shutdown`: no issue found.

### H9 (Medium) — Caret/UIA state and containment checks are missing
- `classify_native_caret` (`613-624`) ignores `GUITHREADINFO.flags` for `GUI_INMENUMODE`,
  `GUI_SYSTEMMENUMODE`, `GUI_POPUPMENUMODE`, `GUI_INMOVESIZE`: while a menu or window move/size
  loop is active on the thread, a stale caret can still paint. It also ignores
  `IsWindowVisible(input/root)`, `IsIconic(root)`, and whether the mapped caret lies inside the input
  client rect. Minimized/hidden windows can return `-32000` coordinates via `ClientToScreen`.
- `classify` (`1143-1156`) does not check `CurrentIsEnabled`, `CurrentHasKeyboardFocus`,
  `CurrentIsOffscreen`, or `GetWindowLongPtrW(input, ES_READONLY)` for a native host. An Edit whose
  provider omits `ValuePattern`/`IsReadOnly` returns `V_POS` even if it is a read-only native Edit
  (native early path rejects it, UIA path re-enables it) or offscreen.
- `element_anchor` (`1265-1279`) accepts any width and any offscreen rect; `first_positive` accepts
  zero- or huge-width/height rectangles and out-of-range coordinates. `screen_caret` accepts
  zero-height or inverted rects (`width<=0 && height<=0` uses `&&` on both checks, `643`, `663`).
- `resolve`/`classify` check focused-element identity before/after, but not that the returned rect
  intersects the host window's screen rect/monitor or is near the current caret.

### H10 (Medium) — Scintilla read-only falls through to UIA
`scintilla_caret` (`1032-1050`) returns `None` when `SCI_GETREADONLY` (`2140`) is nonzero or when
`SendMessageTimeoutW` fails. `resolve` (`1059-1067`) then continues to UIA classification, which
can return `V_POS` for a read-only Scintilla if its provider reports Edit/Document with missing
readonly evidence. Fix: return an explicit `ScintillaRead::ReadOnly` => `V_NEG`, `Unavailable` =>
`V_MAYBE`/retain witness; allow this path for external reveals too (H5). The 12 ms timeout and
client-rect check are otherwise bounded and sensible.

### H11 (Medium) — Event ordering, generation, and duplicate-focus flicker
- Queued events ignore `Queued.time` (`79-85`, `301-342`). A stale `Hide`/`Destroy` delivered after
  a newer `Focus` for the same hwnd in one batch wins and hides the pill (no timestamp guard).
- `on_focus` (`344-379`) does not increment `GEN` when `foreground_input(root)` is `None` or
  `event_can_describe_input` fails (early returns `350-357`), contrary to SPEC §7 "generation
  increments on focus/foreground/hide/destroy events considered".
- Every accepted focus event does `TEXT_KNOWN=false` then `arm_hide` if no native caret (`360-372`).
  Duplicate/late virtual focus events (Chrome emits `EVENT_OBJECT_FOCUS` with the root HWND for
  virtual controls) reset authorization and start the 80 ms timer; if UIA takes >80 ms (e.g.,
  H5 auto_edit stall) the pill fades out and then re-reveals.
- `observation_owner` (`285-295`) has a paint side effect (`present::hide()`). Called from
  `on_focus` after `GEN++` (`364`), a switch between different native input HWNDs triggers an
  immediate fade (115 ms) rather than honoring the 80 ms hide timer, then a quick positive result
  reverses mid-fade; switching between two native edit fields during a fast tab/Alt+Tab sequence
  produces a fade/rewind flash. Keep witness validation side-effect free where possible, or make
  the hide/fade policy explicit.
- `arm_hide` (`545-561`) leaves pixels visible for 80 ms timer + 115 ms fade after explicit V_NEG
  on buttons/toolbars; because `Pane` is also V_NEG (transient parent focus), shortening blindly
  would flicker; consider distinct delays/action classification (V_NEG for action controls hide
  faster than V_MAYBE/pane).

### H12 (Medium) — Tray menu and own-window focus transitions
`open_menu` (`tray.rs:274-327`) calls `SetForegroundWindow(tray)` without `present::hide()` or
`present::cancel_interaction()`; `hook_proc` drops events from our tray/pill (`focus_track.rs:796`,
`859-864`). The pill (topmost, layered) can remain visible over the menu until the 24 ms layout timer
calls `observation_owner()` and notices the witness mismatch (`focus_track.rs:285-295`), and the
modal `TrackPopupMenu` loop can still dispatch `WM_APP_UIA`/`WM_APP_WAKE` from the pre-menu focus.
Explicitly hide the pill and cancel drag/click state before opening the menu; also cancel on
`WM_TRAYICON` NIN_SELECT/keys/context paths and verify behavior if `SetForegroundWindow` fails.

### H13 (Medium, Windows-only) — Multi-monitor hit testing and synthetic work area
`WM_NCHITTEST` (`present.rs:2108-2111`, `2034-2055`) decodes screen coordinates with 16-bit
`signed_point`. On virtual desktops with monitors beyond ±32767 (large/4K multi-monitor layouts),
mouse-message coordinates are truncated, so the pill on a far monitor becomes click-through or
selects the wrong segment/corner. Use `GetCursorPos()` for `WM_NCHITTEST` (32-bit coordinates) and
unit-test `signed_point` truncation. Also remove the synthetic `monitor_work` fallback (H3) and
consider `GetDpiForMonitor` failure fallback to the DPI of the pill window/primary monitor rather
than always 96 (correctness on scaled displays during topology changes).

### H14 (Medium, unverified on Linux) — Browser tab switches / Alt+Tab without a WinEvent
Hook only subscribes to foreground, invoked, destroy..locationchange (`focus_track.rs:741-752`).
If a browser tab switch or Alt+Tab overlay change leaves the native focused HWND and caret
unchanged and emits no hooked event, `TEXT_KNOWN` stays true, the layout timer still validates only
the native witness/input (`switch_layout.rs:255-295`), and the pill remains at stale coordinates over
the new tab/system UI. Chrome tab close/child destroy usually triggers H2 (hides, but that's the
wrong reason); tab switch needs Windows verification. Consider revalidation on
`EVENT_OBJECT_NAMECHANGE`/`SELECTION`/focus-from-UIA or manual verification before adding events.

## 3. `pill_geom::place` boundary math and exact test expectations

Test fixture: `pill_body=(120,32)`, `shadow_pad=12`, window `144×56`, `gap=8` (12 cursor).
Current work `(4,4,1912,1072)` => `max_x=1772`, `max_y=1020`.

| Case | Input anchor / work | Current result | Required result |
| --- | --- | --- | --- |
| Extreme negative cursor x | anchor `(i32::MIN,400,0,0)`, cursor, gap 12, standard work | debug panic; release x wraps to `1772` (right edge) | `(4,344)` (left edge) |
| Extreme positive y | anchor `(500,i32::MAX,2,18)` | debug panic; release `(429,4)` (top edge) | `(429,1020)` (bottom edge) |
| Extreme x | anchor `(i32::MAX,400,2,18)` | debug panic; release `(1772,348)` | `(1772,348)` without overflow |
| Negative monitor | anchor `(-1900,400,2,18)`, work `(-1916,4,1912,1072)` | `(-1916,348)` | `(-1916,348)` (regression) |
| Oversized window vs work | anchor `(0,0,2,18)`, work `(-500,-300,80,40)` | `(-564,-316)` (outside work) | `(-500,-300)` (align work origin) |
| Empty work | anchor `(500,400,2,18)`, work `(4,4,0,0)` | `(-140,-52)` | caller rejects/hides; raw sanitize returns `(4,4)` |
| Negative anchor size | anchor `(500,400,-10,-4)`, cursor=false | `(423,348)` (center 495) | sanitize w/h to 0 => `(428,348)` (center 500) |
| Cap flip boundary | anchor `(500,55,2,18)` fresh | `(429,69)` below | `(429,69)` fresh; with sticky Above keeps clamped above `(429,4)` (body bottom 48, clearance 7≥4) |
| Sticky clearance failure | anchor `(500,50,2,18)`, prev=Above | below `(429,58)` | below `(429,58)` (clearance 50-48=2 < 4) |
| Sticky Below | anchor `(500,60,2,18)`, prev=Below | above `(429,8)` | keep below `(429,74)` |

Fix `place` with `i64`/saturating arithmetic, sanitize `body_w=max(0,..)`, `body_h`, `pad=max(0,..)`,
`gap=max(0,..)`, `anchor.w/h=max(0,..)`; clamp into `[work_origin, work_origin + max(0, work_size-size)]`
so oversized axes anchor at work origin; return early `(work.x, work.y)` for `work.w<=0||work.h<=0`
(caller should hide). Add `place_sticky(input, prev: Option<Side>, min_clearance)`; keep `place` as
`place_sticky(.., None, ..)` for existing numeric table. `layout_now` should reject zero/invalid work
(`monitor_work -> Option<(u32, Rect)>`) and hide instead of relying on `place`.

## 4. Caret/UIA reading: validation and confidence proposal

Add a pure evidence type (no Win32 types) usable from `focus_track`:

```rust
enum AnchorSource { NativeCaret, Scintilla, UiaCaret, UiaElement, Cursor }
struct AnchorEvidence {
    rect: Rect, source: AnchorSource,
    job_started_ms: u64, last_caret_move_ms: u64, now_ms: u64,
    element_identity_checked: bool, non_password: Option<bool>,
}
struct AnchorBounds { host: Rect, monitor: Rect } // screen coordinates, physical px
fn validate_anchor(ev: &AnchorEvidence, b: &AnchorBounds) -> Option<u8 /*confidence*/>
fn select_anchor(native: &CaretRead, uia: Option<Rect>, cursor: Option<Rect>, policy: &Policy) -> Decision
```

Validation rules:
1. Integer safety: reject `x/y` outside virtual-screen range (accept negative coordinates on left/top
   monitors, reject `-32000`/±1e9 artifacts), reject `w<0||h<0`, reject `x+w`/`y+h` overflow;
   require `w>0 || (w==0 && h>0)` (insertion caret), `h>0` for UIA/Scintilla/element, `w<=64`,
   `h<=256` for carets (Scintilla 1×1 allowed; element anchor keeps `0<h<=80` plus `w<=host.w`).
2. Containment/state: host/root visible, not `IsIconic`, `rcCaret` mapped into input's client
   screen rect (tolerance 2 px), rect intersects `host` and `monitor` rectangles; UIA:
   `CurrentIsEnabled && CurrentHasKeyboardFocus && !CurrentIsOffscreen`; reject native
   `ES_READONLY` even on the UIA path when input is Edit/RichEdit.
3. Freshness: `job_started_ms >= last_caret_move_ms` for UIA caret/element rects; reject if
   `now_ms - job_started_ms > 250` and a newer caret move occurred; always reject if
   `generation != GEN` or witness/foreground input mismatch (currently some direct paths skip).
4. Confidence: NativeCaret verified+fresh = 100; Scintilla = 90; UiaCaret identity+fresh+contained
   = 85; UiaElement (single-line box, contained) = 60; Cursor = 20 (reject unless policy explicitly
   allows and pointer is inside host/monitor and recently active). Show only `>=60`; otherwise
   `arm_hide(false)`/reclassify. `non_password` should be an explicit `Option<bool>` on `UiaPod`
   (unknown = deny for external reveal), never inferred from `has_rect==1`.
5. Native caret checks: reject `GUI_INMENUMODE | GUI_SYSTEMMENUMODE | GUI_POPUPMENUMODE |
   GUI_INMOVESIZE` in `info.flags`; fix `screen_caret` to reject `width<0||height<0` and
   `height<=0` for a vertical caret unless both-axes positive rule is explicitly desired; keep
   `positive=rect.is_some()`, never `blinking` alone for placement.

Deterministic pure tests: `first_positive` with `[1e12,20,1,18]` -> `None`, with offscreen
`[-32000,-32000,1,18]` -> `None`, with `[8,20,0.1,8]` -> `(8,20,1,8)`; `validate_anchor` cases:
`(-1900,500,1,18)` inside negative monitor -> `Some(100)`, `(500,400,0,18)` insertion -> `Some`,
`(500,400,10,0)` -> `None`, `(500,400,1,400)` -> `None`, offscreen -> `None`; `select_anchor`
blinking-without-rect -> `Hide`, cursor outside host -> `Hide`, policy-off cursor -> `Hide`,
cursor inside host policy-on -> `Show(Cursor)`; `GoneAction` tests (`OBJID_CLIENT,child=7` =>
`Reclassify`, `OBJID_WINDOW` => `Hide`); stale event timestamp tests using `recovery_event` wrap
pattern. Windows-only tests (`#[cfg(windows)]`): Edit fixture with `SetCaretPos` outside client /
hidden / minimized root (reuse existing desktop fixture in `focus_track.rs:1311-1379`), verify
`classify_native_caret` rejects; `signed_point(pack(40000,100)) == (-25536,100)` documents H13;
manual/UIA integration checks for Chrome/Electron/Scintilla/tray menu/Alt+Tab/tab switch and DPI
150% mixed-monitor coordinates.

## 5. Prioritized changes

P0:
1. `focus_track.rs`: add `AnchorSource`/`validate_anchor`/`select_anchor`; remove cursor fallback
   from `place_caret_or_cursor`/V_MAYBE; require validated source in `reveal`; make `UiaPod` carry
   `non_password: Option<bool>`, `started_ms`, `source`, and `job_gen`; check bounds in `on_uia`,
   `reveal_after_layout`, `apply_move`, `recover_on_caret`; `show_at` returns/rejects invalid rects.
2. `focus_track.rs:on_gone`: replace terminal hide for `OBJID_CLIENT, child!=0` with reclassification
   job + `arm_hide(true)`; add timestamps (`LAST_FOCUS_TIME`) so older Hide/Destroy cannot override
   newer Focus; increment `GEN` on all accepted focus paths (including early returns where a real
   focus loss is observed).
3. `pill_geom.rs:place`/`clamp_axis`: i64/saturating arithmetic, sanitize inputs, oversized-axis
   alignment, empty-work handling, `place_sticky` hysteresis. `present.rs:monitor_work` return
   `Option`; `layout_now` hide/reject invalid work.
4. `focus_track.rs:scintilla_caret`: distinguish read-only/unavailable (`V_NEG`/`V_MAYBE`), allow
   external reveal via Scintilla; `resolve` should not truncate old predicate.
5. `focus_track.rs:classify_native_caret` / `classify`: visible/iconic/menu/movesize flags,
   client/monitor containment, UIA `IsOffscreen/IsEnabled/HasKeyboardFocus`, native
   `ES_READONLY` cross-check.

P1:
6. Route every paint through `reveal`/`observation_owner` (including refine and `apply_move`);
   require `moved.hwnd == input` for LOCATIONCHANGE; verify target/owner consistency in `reveal`.
7. `present.rs`: on `layout_now`/`redraw`/`draw_once` failure call `hide_now`, clear
   `placed_owner`/state; on display change revalidate `anchor_owner == active_owner()` and re-read
   geometry (or hide); fail-safe `show_at` when labels not ready.
8. `tray.rs:open_menu` hide/cancel pill before menu and handle `SetForegroundWindow` failure;
   `auto_edit::apply` restructure to yield between steps, not block UIA worker for 80+ ms.
9. `present.rs:WM_NCHITTEST` use `GetCursorPos`; remove synthetic monitor fallback; consider hiding
   on repeated redraw failure.

P2: Spec updates (cursor fallback policy, hysteresis, virtual-child reclassify), add pure tests
above, Windows manual scripts for multi-monitor negative/DPI/Alt+Tab/Chrome DOM hide and
read-only/Scintilla/Electron cases.
