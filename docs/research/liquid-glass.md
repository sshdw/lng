# Liquid Glass & Rendering — eliminating frozen backdrop pixels

Agent G research note for branch `feature/lng-v9-intelligent-correction`. Scope: diagnosis of the current software-lens backdrop cache, Windows/Apple research, and a concrete change plan. **No source or test files were modified. No Windows build or visual test was run for this note; no visual result below is claimed as measured.** API statements come from the Microsoft Learn pages and the Apple WWDC25 session fetched on 2026-12-18 (links at the end).

## 1. How the backdrop cache works today

1. `Present side` — `Presenter::draw_once` (`src/present.rs:1243-1325`) computes the rounded window origin/size, calls `self.backdrop.prepare(pill_hwnd(), origin_x, origin_y + rise_px, w, h, now, enabled)` (`src/present.rs:1308-1313`) where `enabled = refract && !solid && !hiding`, then reuses the cached DIB only if `steady && last_frame == Some((cap, motion))` and the DIB size matches (`1314-1319`). Every `draw_once` ends in `UpdateLayeredWindow` (`1320-1324`, `1872-1915`), even when the bitmap and origin did not change.
2. `Capture` — `Backdrop::prepare` (`src/backdrop.rs:52-94`) requires `region()` bounds, `active_owner()`, `GetForegroundWindow() == owner`, non-null pill HWND. Owner change calls `clear()` (`69-72`). With a frame present, `Frame::reposition(area)` (`181-195`) returns `None` when the pill left the map or changed size, `Some(false)` when stationary, `Some(true)` when moved inside the map. Stationary returns `false` without touching the frame. Moved tries `leading_strip` + `extend`. Otherwise there is a global 160 ms cooldown (`88-90`; `self.last = Some(now)` is written **before** sampling at `91`) and `sample_uncovered(pill, owner, area)` (`97-130`).
3. `Sampling` — `sample_uncovered` rejects the read if the pill is visible and `area` overlaps `GetWindowRect(pill)` (`99-103`), rejects non-zero `GetWindowDisplayAffinity` on the owner top-level window (`105-108`), rejects areas outside one monitor (`109-121`), then `read_map` (`239-295`) uses a `CreateDIBSection` of `cols × rows` and `StretchBlt(HALFTONE, SRCCOPY)` straight from `GetDC(None)`; the frame is kept only if foreground/active owner still match (`128`). Cells are BGRX `[u8;4]`, alpha unused.
4. `Grid` — `grid()` (`230-236`): `rows = min(h/2, 28)`, `cols = clamp(round(w·rows/h), 4, 256)`. The map is coarse: for a 3-code pill at 100% DPI (≈161×64 window) it is ≈70×28 cells (≈2.3 px/cell, 7.8 KB); at 200% DPI (≈322×128) it is still ≈70×28 (≈4.6 px/cell). Bytes never exceed ≈29 KB today.
5. `Leading strips` — `leading_strip` (`135-153`) fires only when `|dy| ≤ 0.16`, `dx·(dx−before) > 0`, `cols ≥ 16`; it samples `ceil(|dx|·cols)+4` cells starting at the **map's** edge (`self.area.right` or `left`), not the viewport edge. `extend` (`155-179`) shifts every row by `n = strip.cols` cells, shifts `area` by `strip` width, then calls `reposition(viewport)`.
6. `Lookup` — `Frame::sample(u,v)` (`199-227`) converts normalized window coordinates plus `offset` into map coordinates, does bilinear interpolation, and fades coverage linearly over 3 cells (`226`); `None` outside the grid or when `distance ≤ 0`.
7. `Lifetime` — the only implicit invalidation is: owner change/disabled/foreground change (`63-68`), size change or leaving the map (`85`, `184-187`), `hide_now` (`src/present.rs:1103`). There is no age, no scene-change input, and no timer for the backdrop; `sync_timer` (`1418-1437`) runs the 16 ms `TIMER_ANIM` only while `!settled()` (`1439-1445`), so at rest there are zero wakeups.
8. `Shader use` — `glass.rs:258-276`: `tint = 0.27 + 0.55·unit(edge/6)`, `transmitted = (1−tint)·0.86·coverage`, `alpha += transmitted`, `c = mix(shell, light, transmitted/alpha)`. With a frame, interior alpha is ≈0.975 (captured-light weight ≈16%); at the outer rim tint is 0.27 and captured-light weight is ≈70%. With `backdrop = None` the same pixel keeps alpha 0.82 (live desktop share 18%). So a stale frame is not a faint ghost at the rim, and the fallback state is visibly more transparent.

## 2. Failure modes (stale, frozen, dirty, pixelated)

| # | Mechanism (code) | Trigger → symptom |
|---|---|---|
| F1 | **Stationary freeze.** `reposition` returns `Some(false)` → `prepare` returns `false`; `last_frame` matches; no timer. Frame age is never checked (`backdrop.rs:73-86,192-194`; `present.rs:1314-1319,1418-1445`). | Video, smooth scroll, terminal output, typing that inserts text under the pill while the caret/pill is still → the captured text/colour stays baked into the glass (up to ~70% of rim colour, ~16% inside) for the whole stationary period. This is the reported bug. |
| F2 | **No retry after cooldown / drop.** Jumps, size changes or failed reads drop `frame`, set `last = now` even on failure, and after 160 ms nothing schedules another `draw_once` (`backdrop.rs:85-93`). | Any drop while no animation timer is running → refraction disappears until an unrelated event (hover, caret move, accent message). |
| F3 | **Sampling own visible pill.** `sample_uncovered` rejects any area overlapping the pill's current `GetWindowRect` (`99-103`). `prepare` runs before `layered_update`, so the on-screen rect is the previously submitted frame. | Full-area re-capture is impossible whenever the pill is visible (stationary, reversal, resize, DPI change: area == or overlaps the visible rect). During motion only `leading_strip` strips (disjoint from the old rect) can refresh; the full-area path is blocked, and each failed full attempt has already burned the 160 ms window (`91`). |
| F4 | **Hide reversal / DPI / owner churn.** `begin_hide` keeps the frame, but the hide-frame `redraw` passes `enabled = false` because of `!hiding` (`present.rs:1310`) → `prepare` clears it. Reversing sets `hiding = false` (`1020`) but the pill is still visible at the same area → overlap block (F3). DPI/display change changes `w/h` → `reposition` returns `None` (`184-187`), same block. `FocusOwner` includes `epoch` (`switch_layout.rs:41-47`); a same-window epoch bump clears the frame (`backdrop.rs:69-72`). | Show-during-hide-fade, `WM_DPICHANGED`/`WM_DISPLAYCHANGE` (`present.rs:231-237,2164-2168`), or a same-field focus epoch → glass silently becomes live material and never re-enters refraction until the pill moves or is re-shown. |
| F5 | **Cooldown is global and blind.** One `last` for all sizes/areas, written before the attempt, reset only by `clear()`; strips bypass it. | A failed probe (protected owner, monitor edge, overlap) blocks the next legitimate capture for 160 ms; no backoff logic differentiates transient from permanent failures. |
| F6 | **Leading-strip assumptions.** Strip starts at the map edge (`147-151`); valid only while the map area stays ahead of the composited pill and strips are sampled before ULW. `region()` rejects widths < 8 px (`32`). `extend` shifts by the full strip width (`160-163`) even when only ≈`dx` cells were needed (only +4 cells headroom); failed strips leave the viewport sliding into the 3-cell fade. | Skipped/failed ULW, drag via other paths, sub-8-px strips at 100% DPI, rapid reversals (`137`), or vertical drift > 0.16 (`137`) → uncovered bands, fade seams, or refraction vanishing mid-move. |
| F7 | **Fade/offset math is in cells.** Coverage ramp is `distance/3` cells (`226`) → 6.9 px wide at 100% DPI, 13.7 px at 200%. Each strip is a fresh `StretchBlt` with a new sub-cell grid phase; old cells keep the old phase. | DPI-inconsistent soft edge at the map boundary; visible seams/crawl at strip boundaries, especially at 150–250% DPI. |
| F8 | **Coarse quantized map.** `rows = min(h/2, 28)` (`233`), `cols ≤ 256`; HALFTONE downscale is driver-dependent (acknowledged at `backdrop.rs:494`); test only tolerates R 75–135 at a 50% edge (`495-498`). Bilinear lookup of 2.3–4.6 px cells then sub-pixel refraction sampling. | Pixelated/soft/dithered refraction over text; quality drops when DPI doubles because cell size doubles while the map stays 70×28; moiré/shimmer while the capsule travels. ≈29 KB ceiling is far below the 4 MiB budget. |
| F9 | **Captured foreign overlays / self pixels.** BitBlt from the screen DC captures whatever DWM composited in the rect: tooltips, IME candidate windows, notifications, menus, other layered overlays; only our own overlap is checked, race-prone (`99-103`). `CAPTUREBLT` is not used (good). | Moving a tooltip or menu across the sample area bakes it into the frozen glass; a race between `GetWindowRect(pill)` and `StretchBlt` can capture the pill's own edge. |
| F10 | **Protected / HDR / overlay content.** Only the owner top-level affinity is checked (`105-108`). Overlapping protected windows, DRM/MPO video planes, HDR surfaces can yield black, stale or washed pixels through `GetDC(NULL)`. | Black or grey frozen patches behind the pill. |
| F11 | **Redundant full-window uploads.** `draw_once` always calls `layered_update` (`1320-1324`); each call creates a screen DC + memory DC and uploads the whole window; `UpdateLayeredWindow` always updates the entire window (Microsoft docs). | `WM_PREVIEW`/hover settle frames, repeated `place_current`, accent re-apply → wasted GDI/surface bandwidth even when pixels and origin are identical. |
| F12 | **Premultiplied/alpha inconsistencies.** (a) Rim alpha and colour are grown separately: `c = mix(c, WHITE, rim)` but `alpha += …·unit(rim + 0.15·glint)` (`glass.rs:295-296`) → the glint adds alpha without adding white, darkening/veiling instead of brightening. (b) Backdrop mode interior alpha 0.975 vs live fallback 0.82 → visible opacity/contrast jump on every drop/expiry. (c) `mix(c, light, transmitted/alpha)` assumes opaque sRGB source; black/uninitialized capture pushes colour to black. (d) 8-bit rounding in `mul` (`333`) and `resolve_2x` (`present.rs:1465-1476`) is valid (tests assert `rgb ≤ a`) but band-prone in the large low-alpha gradient. | Veiled highlight; TTL/drop transition pops; dark halo if capture returns black; banding. |
| F13 | **Disabled/solid/high-contrast paths.** High contrast sets `solid` + `refract = false` (`glass.rs:121-134`); transparency off sets `solid` (`138`); the backdrop is disabled for both (`present.rs:1310`, `backdrop.rs:63-68`). | Correctly no sampling, no stale pixels. The only defect is F4 when `enabled` flips mid-fade. |

## 3. Research: what to borrow, what Windows offers

### 3.1 Apple Liquid Glass and glassmorphism (WWDC25 session 219, Apple HIG pointer)
- **Lensing, not blur.** Liquid Glass "dynamically bends, shapes, and concentrates light"; separation comes from optical distortion and specular rim, not from scattering. Our bevel (`glass.rs:254-267`) is the right primitive; it is under-resolved by the 2 px map.
- **Highlights and shadows respond to geometry and content.** Specular travel follows geometry; shadow opacity increases over text/busy content and decreases over solid light backgrounds; tint and dynamic range adapt to what is behind. Small controls flip light/dark (our capsule ink rule and `#6B6B70` are fixed by SPEC/tests, so adapt shell opacity, highlight energy and shadow — not ink colours).
- **Motion is material.** Flex/illumination under touch, spring settle, lift on interaction. We already have `CapsuleSpring`, `velocity`, `press`, `hover`, `contact`; glass can key rim energy and highlight lag off them at zero idle cost.
- **Use on the floating layer only; never glass-on-glass; keep legibility first.** Accessibility modifiers: Reduce Transparency → frostier/more opaque; Increase Contrast → opaque with strong border; Reduce Motion → no elastic motion. Mapping: transparency-off/high-contrast already force `solid`; animations-off already snaps travel.
- **`high-end-visual-design` skill (web-oriented; summarized).** Relevant principles: nested "double-bezel" shell with an inner top hairline (`inset 0 1px 1px rgba(255,255,255,.15)`) ≈ our top crescent highlight; concentric radii (outer r = h/2, inner capsule r = 13 at 3 px inset); custom spring/cubic motion, never linear; glass only on floating/fixed elements, never on scrolling content; avoid heavy blur over scrolling regions (performance). It adds no native-rendering technique to LNG; treat it as taste guidance for highlights and motion.

### 3.2 Windows-native rendering options (fetched docs)
- **GDI `StretchBlt`/`BitBlt` from `GetDC(NULL)`** (current). Works Win7+ with DWM; plain BitBlt excludes layered overlays only if `CAPTUREBLT` is absent, but DWM-composited layered windows still appear in screen captures; HDR/protected/overlay surfaces can be wrong. Cost is small for a 40–260 KB region. Keep, but remove HALFTONE when the grid is 1:1.
- **`SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE = 0x11)`** (Win10 2004+; earlier behaves as `WDA_MONITOR`) marks a window to be omitted from capture. Applied to the pill it would hide the pill from user screenshots/screen shares and does not help GDI screen reads on older builds; keep it only as the owner check.
- **PrintWindow** (`PW_CLIENTONLY`, `PW_RENDERFULLCONTENT`): synchronous `WM_PRINT` round-trip into the owner's thread (docs warn it can block), unreliable for GPU/Chromium/Electron content, excludes overlapping windows and decorations. Reject.
- **Windows.Graphics.Capture** (Win10 1803+, `GraphicsCaptureSession.IsSupported`): D3D11 frame pool + WinRT; programmatic frame acquisition is pull-based, but a yellow capture border is drawn on the captured item unless `IsBorderRequired = false`, which requires `GraphicsCaptureAccess.RequestAccessAsync(Borderless)`, a user consent prompt and the restricted `graphicsCaptureWithoutBorder` packaged-app capability (Win10 2104+). HDR needs `R16G16B16A16_FLOAT`. Unsuitable for an unpackaged tray exe; also captures whole monitor or chosen window, not the composited region under the pill.
- **DirectComposition / Windows.UI.Composition host backdrop** (`Compositor.CreateHostBackdropBrush`, `DWMWA_USE_HOSTBACKDROPBRUSH` Win11 22000+, D3D11 + WinRT): live DWM sampling, never stale; blur/tint via composition effects, but no lensing/refraction without custom pixel shaders; heavy new stack. Future option only.
- **DWM system backdrops** (`DWMWA_SYSTEMBACKDROP_TYPE`: `DWMSBT_MAINWINDOW` = Mica, `DWMSBT_TRANSIENTWINDOW` = Desktop Acrylic) are Windows 11 build 22621+ and draw behind the entire window bounds; Mica is wallpaper-derived, Acrylic is frosted blur; neither does lensing, both impose their own tint/behaviour and do not replace the capsule look; conflicting with `WS_EX_LAYERED` + `UpdateLayeredWindow`. Reject for v9.
- **`DwmEnableBlurBehindWindow`**: docs state it has no blur effect since Windows 8. Reject.
- **`SetWindowCompositionAttribute` `ACCENT_ENABLE_ACRYLICBLURBEHIND`**: undocumented `ACCENT_POLICY`, not supported with `UpdateLayeredWindow` content, known inconsistent blur/opacity between Win10/Win11 builds. Reject.

## 4. Recommended architecture — "perishable capture" (Plan A)

Core rule: **captured pixels are only allowed into a composite while they are young and unsuspected.** Otherwise the pill renders its analytic live material (`backdrop = None`), which DWM composites over the real desktop and therefore can never be stale.

**State machine (`Backdrop`)**
- `FRESH`: one `Frame` with `captured_at`. `prepare` returns `false` while stationary (reuse DIB) or `true` when extended/replaced. `next_deadline() = Some(captured_at + FRAME_TTL_MS)`.
- `LIVE`: no frame. `compose` passes `None`. No timer is armed for the backdrop (idle = zero wakeups). Re-entry into FRESH happens on the next hidden capture (fresh show), a disjoint jump, a successful leading strip, or an optional stationary revalidation.
- `FRAME_TTL_MS = 480` (allowed range 350–700; 400–500 gives sub-half-second bound on video ghosting while keeping a typed-through pill refractive during a typical typing pause). On every expiry the frame is dropped; if the pill is still visible it is recomposed once with live material (`last_frame = None`, one compose + one ULW) and the backdrop timer is not re-armed.
- **Scene invalidation:** a global `AtomicU64 SCENE_EPOCH` bumps in `focus_track::hook_proc` (`src/focus_track.rs:787-813`) for `EVENT_OBJECT_LOCATIONCHANGE/REORDER/SHOW/HIDE`, `EVENT_SYSTEM_FOREGROUND` and new hooks for `EVENT_SYSTEM_MOVESIZESTART/END` and `EVENT_SYSTEM_SCROLLINGSTART/END` (0x8012/0x8013). If a backdrop-backed composite is currently displayed, `note_scene_event` posts one coalesced message (`WM_APP_SCENE`) to the tray window; the handler calls `backdrop.invalidate()` (drop frame), sets `last_frame = None`, and redraws once → LIVE material within one message. It does **not** start a capture loop. Caveat to document: scroll events are best-effort and absent for many canvas/video/terminal updates, hence the TTL backstop.
- **Debounced re-capture:** after going LIVE because of a scene event, store `eligible_at = now + 80 ms`; if the pill is later moved/jumped/hidden before then and a capture is legal, capture normally. While the pill stays visible at the same spot no capture is legal (see F3), so none is attempted — no cooldown-on-failure (fixes F2/F5: `last_attempt` is written only after a successful capture).
- **Legal capture rectangles:** `sample_uncovered(pill, owner, rect, pending_viewport)` rejects if `rect` intersects `GetWindowRect(pill)` **or** the pending viewport rect **or** leaves the monitor. Full captures and strips both go through it.
- **Optional stationary revalidation (flag, off by default):** every `REFRESH_PERIOD_MS = 600`, for a steady, visible, non-hiding, non-dragging pill with unchanged foreground: `ShowWindow(SW_HIDE)` → capture → compose → `UpdateLayeredWindow` (hidden) → `ShowWindow(SW_SHOWNOACTIVATE)`. This is one wakeup every 0.6 s, not a frame loop. Risk: the hidden frame may or may not be presented before the next composite, and the immediate `GetDC(NULL)` read may still contain the pill (self-ghost). It must be gated by a synthetic harness/manual test before enabling; Plan A works without it.
- **Plan B (future, rim-only live glass):** make the opaque interior rely on DWM live alpha (alpha ≈0.35–0.55) and let only the bevel sample a ring **outside** the pill silhouette (within the shadow-pad margin, ≤7.2 logical px outside, inside the 16-logical-px pad). Then stationary re-capture needs no hiding because the pill never occludes its own source; the ring is refreshed on a low-rate one-shot deadline. Costs: look change (clearer interior), subtract our own shadow from captured ring cells (`live = clamp(captured/(1−s), 0, 255)`, `s` = our analytic shadow alpha ≤0.23), and pixel-outside displacement (current shader samples inward: `sy = y·0.95 − (slope+power)·y` with slope ≥0; outward displacement requires a flipped bevel sign near the rim). Prototype behind a flag in v10; do not block the stale-pixel fix on it.

**Backdrop map resolution (fixes F7/F8 within budget):** replace `grid()` with physical-pixel cells up to a cell budget:
- `MAX_CELLS = 262_144` (1 MiB BGRA). `cell = 1` whenever `w·h ≤ MAX_CELLS`, else the smallest integer with `ceil(w/cell)·ceil(h/cell) ≤ MAX_CELLS`. Typical 3-code pill: 100% → 161×64 (40 KB), 250% → 403×160 (252 KB), 500% → 805×320 (1.01 MB, still `cell = 1`).
- With `cell == 1` the DIB is the exact screen rectangle: use `StretchBlt`/`BitBlt` with `SRCCOPY` (no HALFTONE dithering, no driver variance). Keep HALFTONE only for `cell > 1` (huge layout lists).
- Fade width in logical units: `fade_cells = max(1, 3.0·px_per_unit/cell)`; `coverage = (distance/fade_cells).min(1)`. `px_per_unit = metrics.outer_h/32`.
- Leading strips: `need = ceil(|dx|·cols) + 4` cells, `width = min(need·cell, w/2)`, rounded to a multiple of `cell`; `region` minimum width relaxed to 1 px for strips; strip grid reuses the map's `rows`, `cell`, and a column count `width/cell` so `extend` remains a whole-column shift.
- `Frame` stores `px_per_unit`, `captured_at`, and cached `FrameStats { mean_luma, busy }`; `extend` refreshes `captured_at = now` and marks stats dirty (recomputed lazily once per compose).

**Memory budget:** map ≤1 MiB; full-rect capture DIB (transient) ≤1 MiB; window DIB = `w·h·4` (252 KB at 250%, 1.0 MB at 500%); supersample scratch capped at 512 KiB by `sample_factor` (`present.rs:1460-1462`). Worst typical (125–250% DPI) ≈0.7–0.8 MiB, absolute worst (500% DPI) ≈3.0 MiB — inside 4 MiB. `hide_now`/TTL expiry free `colors`; nothing is persisted.

**Scheduling and ULW:** add `TIMER_BACKDROP = 3` on the tray HWND, armed only while a FRESH frame exists (`next_deadline()`), one-shot (kill on fire), killed in `hide_now`/`stop_timer`. `on_backdrop_tick` expires the frame, recomposes once, and does not re-arm unless a frame exists again. Suppress redundant ULW by comparing `(origin_x, origin_y, w, h, frame-signature, hit-digest)` with the last submitted tuple; publish hit changes without uploading pixels.

**Optical refinements (`glass.rs`, rendered only on the existing event/anim frames — zero idle cost):**
1. DPI-floored line widths. `let px = 1.0/scale; let sig = |base: f32, floor_px: f32| base.max(floor_px*px);` Rim core σ = `sig(0.34, 0.75)` (replaces `0.34/edge_aa`, `221,293`), dark inner line σ = `sig(0.55, 0.80)` (`282`), secondary lobe σ = `sig(1.1, 0.90)` (`294`).
2. Highlight stack (replace `283-296`): `rim = hot + (0.44 + 0.48·lobe)·G(edge−0.38; σ_rim) + 0.20·lobe·G(edge−2.0; sig(1.1,0.9)) + 0.07·G(edge−4.6; 2.8)`, multiplied by motion energy `(1 + 0.35·|velocity|.min(1))` and roll-off `(1 − 0.45·mean_luma)` (prevents blown rim on white pages), then `unit(rim)`; compose with `over()` (below) instead of separate alpha addition.
3. Top crescent inside the capsule (`298-317`): `rr = radius.max(1)`, `band_y = y + 0.62·rr + 0.16·rr·(rel/rr)²`, `top_band = exp(−(band_y/(0.30·rr))²)`; add `0.09·top_band·unit((sd − 4.5)/2.0)·(0.6 + 0.4·shine)` to `spec`. Press/shine gain `(1 + 0.20·press)`.
4. Adaptive contrast from `FrameStats` (no backdrop → neutral `mean_luma = 0.5, busy = 0`; keep `theme_contrast` and all fixed inks untouched): `busy01 = (busy/0.12).clamp(0,1)`; `tint' = (tint + (dark ? 0.10 : 0.14)·busy01).min(0.92)`; transmission factor `0.86·(1 − 0.35·busy01)`; shadow base × `(0.85 + 0.50·busy01)`. Over busier or brighter backgrounds the shell gets slightly denser/quieter; over flat dark pages it stays clearer and the rim calmer.
5. Premultiplied correctness: one helper `over(c, a, top, ta) -> (Color, f32)` = `oa = a + (1−a)·ta; (mix(c, top, (1−a)·ta/oa), oa)`. Use it for transmission (`light` over shell), rim/glint (`WHITE` over material; glint then adds white premultiplied, fixing F12a), hover, capsule and text. Clamp output channel ≤ alpha byte in `mul`.
6. Typography: apply a narrow coverage-contrast curve before compositing: `text' = unit((g/255 − 0.5)·1.06 + 0.5)` for factor 2 and `1.10` for factor 1 (starting values; validate with the glyph edge-width metric below; revert if it thins strokes).

## 5. Code sketches (diff suggestions, not applied)

### 5.1 `src/backdrop.rs`
```rust
pub const FRAME_TTL_MS: u64 = 480;
pub const MIN_CAPTURE_GAP_MS: u64 = 120;
pub const FADE_LOGICAL: f32 = 3.0;
pub const MAX_CELLS: usize = 262_144;               // 1 MiB BGRA

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid { pub cols: usize, pub rows: usize, pub cell: i32 }
pub fn grid(w: i32, h: i32) -> Grid {
    let (w, h) = (w.max(1), h.max(1));
    let mut cell = 1;
    while (((w + cell - 1) / cell) as usize) * (((h + cell - 1) / cell) as usize) > MAX_CELLS { cell += 1; }
    Grid { cols: ((w + cell - 1) / cell) as usize, rows: ((h + cell - 1) / cell) as usize, cell }
}
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct FrameStats { pub mean_luma: f32, pub busy: f32 }   // pure, testable on Linux
pub fn frame_stats(colors: &[[u8; 4]], cols: usize, rows: usize) -> FrameStats { /* Rec.709 luma; busy = mean |ΔY| / 0.12, clamped */ }

pub struct Frame {
    area: RECT, cols: usize, rows: usize, cell: i32, colors: Vec<[u8; 4]>, offset: [f32; 2],
    captured_at: u64, px_per_unit: f32, stats: FrameStats, stats_dirty: bool,
}

pub fn prepare(&mut self, pill: HWND, x: i32, y: i32, w: i32, h: i32, now: u64,
               enabled: bool, scene: u64, px_per_unit: f32) -> bool {
    let had = self.frame.is_some();
    if self.scene != scene { self.scene = scene; self.frame = None; }            // dirty -> LIVE
    if !enabled { self.frame = None; return had; }
    if self.frame.as_ref().is_some_and(|f| now.saturating_sub(f.captured_at) >= FRAME_TTL_MS) {
        self.frame = None;                                                        // TTL -> LIVE
    }
    let Some((area, owner)) = region(x, y, w, h).zip(active_owner())
        .filter(|(_, o)| !pill.0.is_null() && o.window() == unsafe { GetForegroundWindow() }) else {
        self.frame = None; return had;
    };
    if self.owner != Some(owner) { self.frame = None; self.owner = Some(owner); }
    if let Some(frame) = self.frame.as_mut() {
        let before = frame.offset[0];
        match frame.reposition(area) {
            Some(true) => {
                if let Some((strip, g)) = frame.leading_strip(before) {
                    if let Some(colors) = sample_uncovered(pill, owner, strip, area) { frame.extend(area, colors, g, now); }
                }
                return true;
            }
            Some(false) => return false,          // fresh and stationary: reuse DIB
            None => self.frame = None,            // left coverage / resized: LIVE until a legal capture
        }
    }
    if self.last_attempt.is_some_and(|t| now.saturating_sub(t) < MIN_CAPTURE_GAP_MS) { return had; }
    if let Some(f) = sample_uncovered(pill, owner, area, area) {                 // only success consumes cooldown
        self.last_attempt = Some(now); self.frame = Some(f);
    }
    had                                            // had == true forces one recompose to live material
}
pub fn next_deadline(&self) -> Option<u64> { self.frame.as_ref().map(|f| f.captured_at + FRAME_TTL_MS) }
pub fn expire(&mut self, now: u64) -> bool {
    let stale = self.frame.as_ref().is_some_and(|f| now.saturating_sub(f.captured_at) >= FRAME_TTL_MS);
    if stale { self.frame = None; } stale
}
```
- `sample_uncovered(..., rect, viewport)`: keep the existing checks but test `overlaps(rect, current_rect) || overlaps(rect, viewport)`; read 1:1 with `SRCCOPY` when `grid.cell == 1`, `StretchBlt(HALFTONE)` otherwise; construct `Frame { captured_at: now, px_per_unit, stats: frame_stats(&colors, cols, rows), … }`.
- `Frame::sample`: replace `distance/3.` with `distance / (FADE_LOGICAL * self.px_per_unit / self.cell as f32).max(1.0)`; return `self.stats` through a `pub fn stats(&self) -> FrameStats`.
- `extend`: assert `strip.rows == self.rows && strip.cell == self.cell`; set `self.captured_at = now; self.stats_dirty = true;`.

### 5.2 `src/present.rs`, `src/tray.rs`, `src/focus_track.rs`
```rust
// tray.rs: pub const TIMER_BACKDROP: u32 = 3;  dispatch in tray_wnd_proc next to TIMER_ANIM (tray.rs:225-228):
if msg == WM_TIMER && wparam.0 == TIMER_BACKDROP as usize { present::on_backdrop_tick(); return LRESULT(0); }

// present.rs — one-shot expiry timer on the tray HWND
fn sync_backdrop_timer(&mut self, now: u64) {
    let Some(raw) = Some(crate::tray::TRAY_HWND.load(Ordering::Acquire)).filter(|p| !p.is_null()) else { return; };
    let hwnd = HWND(raw);
    let want = if self.on_screen { self.backdrop.next_deadline() } else { None };
    unsafe { let _ = KillTimer(Some(hwnd), crate::tray::TIMER_BACKDROP as usize); }
    self.backdrop_timer_on = false;
    if let Some(deadline) = want {
        let ms = deadline.saturating_sub(now).clamp(1, u32::MAX as u64) as u32;
        let id = unsafe { SetTimer(Some(hwnd), crate::tray::TIMER_BACKDROP as usize, ms, None) };
        self.backdrop_timer_on = id != 0;
    }
}
pub fn on_backdrop_tick() {
    let _ = with_presenter(|p| {
        if !p.on_screen { return; }
        let now = ticks();
        if p.backdrop.expire(now) {
            p.last_frame = None;                       // compose(..., backdrop = None)
            let _ = p.redraw(now);                     // one compose + one ULW, no new capture
        }
        p.sync_backdrop_timer(now);                    // no frame -> no timer
    });
}
```
- Call site `draw_once` (`1308-1313`): pass `scene_epoch()` and `metrics.outer_h as f32 / 32.0`; then `self.sync_backdrop_timer(now);`. `hide_now` (`1094-1113`): kill `TIMER_BACKDROP`, `submitted = None`. `stop_timer` (`1447-1455`) also kills it. `sync_timer` caller (`on_anim_frame`, `place_current`, `WM_PREVIEW`) also calls `sync_backdrop_timer(now)`.
- Scene hints: in `present.rs` add `SCENE_EPOCH`, `PILL_VISIBLE`, `SCENE_POSTED`; `note_scene_event()` bumps the epoch and, only if `PILL_VISIBLE && !SCENE_POSTED.swap(true)`, posts `WM_APP_SCENE`; the handler clears the flag, calls `presenter.on_scene(now)` (`backdrop.invalidate(); if frame was displayed { last_frame = None; let _ = redraw(now); }`). Call `note_scene_event()` at the top of `hook_proc` after the own-window check (`focus_track.rs:796-798`) for the events listed in §4, and add hook ranges for movesize/scrolling events in `install_hooks` (`741-752`). Do not call `GetWindowRect` or UIA from the hook.
- ULW suppression at the end of `draw_once` (`1320-1324`): maintain `submitted: Option<Submitted { x, y, w, h, sig: u64, hit: u64 }>` where `sig` is a small FNV hash of quantized `(cap.center, cap.width, cap.cap_h, motion fields, rise_px, opacity, w, h, backdrop.generation(), palette id, glyph generation)`; `hit` is a hash of the `HitSnap` fields. If geometry and `sig` match and `submitted` exists: skip `layered_update`; publish hit only if `hit` differs. Otherwise run `submit_frame` and store the tuple on success. `hide_now` sets `submitted = None`.

### 5.3 `src/glass.rs`
```rust
#[inline] fn over(c: Color, a: f32, top: Color, ta: f32) -> (Color, f32) {
    let ta = ta.clamp(0., 1.);
    let oa = a + (1. - a) * ta;
    if oa <= 1e-6 { return (c, 0.); }
    (mix(c, top, (1. - a) * ta / oa), oa)
}
// inside Lens::draw, before the pixel loop:
let px = 1.0 / scale;
let sig = |base: f32, floor_px: f32| base.max(floor_px * px);
let st = backdrop.map(|f| f.stats()).unwrap_or(crate::backdrop::FrameStats { mean_luma: 0.5, busy: 0.0 });
let busy = (st.busy / 0.12).clamp(0., 1.);
// inside the pixel loop (replacing glass.rs:258-297, 306-313):
let tint = (0.27 + 0.55 * unit(edge / 6.) + (if p.dark { 0.10 } else { 0.14 }) * busy).min(0.92);
let mut alpha = tint;
let mut c = p.shell;
if let Some(frame) = backdrop {
    // ... unchanged bend/sx/sy (254-267) ...
    if let Some((light, coverage)) = frame.sample(0.5 + uv[0] * sx, 0.5 + uv[1] * sy) {
        let transmitted = (1. - tint) * 0.86 * (1. - 0.35 * busy) * coverage;
        (c, alpha) = over(c, alpha, light, transmitted);
    }
}
let sigma_rim = sig(0.34, 0.75);
let energy = 1. + 0.35 * velocity.abs().min(1.);
let rim = unit((hot + (0.44 + 0.48 * lobe) * bell((edge - 0.38) / sigma_rim)
    + 0.24 * lobe * bell((edge - 2.1) / sig(1.1, 0.9))
    + 0.07 * bell((edge - 4.6) / 2.8)) * energy) * (1. - 0.45 * st.mean_luma);
(c, alpha) = over(c, alpha, WHITE, rim);
(c, alpha) = over(c, alpha, WHITE, 0.15 * glint);          // glint now adds premultiplied white
```
- `c = mix(c, BLACK, …*bell((edge−1.1)/sig(0.55, 0.80)))`; shadow `(dark?0.23:0.125)*(0.85+0.50*busy)*bell(...)`; capsule spec adds the `top_band` crescent; text uses `text'` curve. Replace capsule/text blending with `over(gradient, on, …)` only if the alpha accounting is re-derived; the existing `mix(color, c, 0.96−…), alpha += (1−alpha)·on` pair already satisfies premultiplied rules, so keep it or route through `over`.
- Tests to add: `over` bounds (`out_c ≤ out_a` for a grid of inputs), `busy = 0` reproduces old coefficients, `busy = 1` changes tint monotonically, `Lens::draw` over synthetic frames yields channels ≤ alpha for all palettes/motions/DPIs (extends `render_proof.rs:100-102`).

## 6. Compatibility and risk matrix

| Option | Min OS / availability | Cost for 32-px pill | Stale-free? | Verdict |
|---|---|---|---|---|
| GDI screen read (current, 1:1 grid) | Win7+ / Win10 1809 target | ~1 small BitBlt per capture; 40–260 KB map; trivial CPU | Only with TTL + invalidation | **Keep** |
| WDA_EXCLUDEFROMCAPTURE on self | Win10 2004+ (older = `WDA_MONITOR`) | zero | would help, but hides pill from user captures | Do not use on self |
| Windows.Graphics.Capture | Win10 1803+, `IsSupported` | D3D11 + WinRT + frame pool; yellow border unless packaged consent capability; HDR float | live | Reject |
| DirectComposition host backdrop | Win11 22000+, D3D11 + WinRT | high; blur/tint only, no lens shader out of the box | live | Future spike |
| DWMWA_SYSTEMBACKDROP_TYPE (Mica/Acrylic) | Win11 22621+ | low OS cost, but static wallpaper blur/acrylic, no lensing, not ULW-compatible | live | Reject |
| DwmEnableBlurBehindWindow | no effect since Win8 | n/a | n/a | Reject |
| SetWindowCompositionAttribute acrylic | undocumented, Win10/11 inconsistent | conflicts with ULW | live | Reject |
| PrintWindow(owner) | WinXP+ | blocking cross-thread WM_PRINT; misses GPU content/occluders | no | Reject |
| Plan A (TTL + live fallback + scene epoch) | Win10 1809+ (same as today) | one wakeup at TTL expiry; extra ULW only on expiry | ≤ TTL, immediate on scene events | **Implement now** |
| Plan B (rim-only live glass) | Win10 1809+ | low-rate ring captures, same GDI | structurally live interior | Prototype later |
| Optional hide-capture-show refresh | Win10 1809+ | +1 wakeup / 600 ms; possible 1-frame blink or self-ghost | if verified | Flag, off by default |

Residual risks: (1) scene hints are incomplete (video, canvas, terminal) → TTL is the hard bound, not zero; (2) TTL → LIVE transition changes alpha from ≈0.975 to 0.82 in the interior — may be perceived as a subtle "clearer" step; tune fallback tint or accept, and measure with the boundary-flicker metric; (3) 1:1 mapping raises per-capture GDI bytes ~5–10× (still <260 KB at ≤250% DPI) — measure capture time; (4) DWM can compose between our hide/show and ULW only in the optional refresh path, not in Plan A; (5) elevated/protected/HDR windows still give wrong pixels while fresh — bounded by TTL/events; (6) `SetTimer` minimum resolution and `GetTickCount64` wrap are non-issues for 480 ms.

## 7. Testable invariants (pure Rust, runnable on Linux)

Move the geometry/state core into plain structs (no `RECT`/`HWND`) or add pure wrappers; unit tests need no Win32:
1. `grid(w,h)`: `cols*rows ≤ MAX_CELLS`, `cell == 1` for `w*h ≤ MAX_CELLS`, `cols = ceil(w/cell)`, monotone in `w,h`; `grid(px(161, dpi), px(64, dpi)).cell == 1` for dpi 96–240.
2. `Frame::sample`: for all finite `(u,v)` and offsets in `[-4,4]`, never panics; `None` iff mapped point is outside the cell-center hull; coverage ∈[0,1] and reaches 1 at `distance ≥ fade_cells`; fade width in logical units is `FADE_LOGICAL ± cell`.
3. `extend` conservation: `colors.len()` unchanged; every screen point covered by both old and new viewport samples identically before/after `extend` (property test over random strips, integer cell grid, 1–3 px cells); `area` shifts by exactly `n·cell`.
4. `leading_strip`: never intersects `self.area` or the viewport rect; `None` when `|dy| > 0.16`, on reversal, or when width < cell; `width ≤ w/2`; `strip.cols*cell == strip width`.
5. Freshness state machine (`step(now, enabled, dirty, visible, event) -> Use(frame) | Live`): a frame is never returned with `age ≥ FRAME_TTL_MS`; `invalidate` or scene bump → `Live` immediately; `next_deadline()` is `Some` only in FRESH and equals `captured_at+TTL`; after `expire` it is `None`; a failed capture never advances `last_attempt`; no capture is planned when rect ∩ (pill ∪ viewport) ≠ ∅.
6. `over(c,a,top,ta)`: output alpha ∈[0,1], channelwise `out_c ≤ out_a`; associative against a reference premultiplied compositor within 1e-6; opaque top returns top.
7. `frame_stats`: all-white → `(1.0, 0.0)`; all-black → `(0.0, 0.0)`; checkerboard → luma ≈0.5 and `busy ≥ 0.1`; bounded `[0,1]`.
8. `adaptive`: identical output to the pre-change formulas when `busy = 0, mean_luma = 0.5` except the explicit rim/over fixes; tint non-decreasing in `busy`; rim factor ∈[0.55, 1].
9. `resolve_2x`/`draw` premultiplied invariant at 96/120/144/192/240/288 DPI across palettes and motion states; `render_pixels` contains zero channel > alpha.
10. Frame-signature hash: unchanged inputs ⇒ equal `sig`; any of origin/size/cap/motion/rise/opacity/backdrop-generation change ⇒ different `sig`; `HitSnap` hash ignores nothing that affects `nchit`.

## 8. Before/after evaluation plan (synthetic, then manual on Windows)

Harness: extend `render_proof.rs` patterns (synthetic background striping `over_stripe`, 8× reference raster `5-50`, material matrix `67-135`, motion/perf loop `136-242`). Drive `Backdrop`'s pure state machine with synthetic time and frames instead of GDI; composite pill pixels over the current synthetic background with premultiplied `over` to model DWM. Run each scenario at 100/125/150/175/200/250% DPI (`frame_metrics`).
- **Scenarios:** (a) scrolling high-contrast text beneath a stationary pill (step/scroll 16 ms, 60 Hz); (b) video-like colour animation; (c) idle static background past TTL (transition check); (d) rapid hide/show 80–120 ms cycles and show-during-hide-fade; (e) jump move (> pill width) and 160 ms eased move across a text background; (f) DPI change 100→200→250 and back while visible; (g) label count 1→4 (window resize); (h) duplicate run at 120 Hz steps to catch one-frame ghosts.
- **Staleness:** per frame, MAE and max channel error between the simulated on-screen composite and the ideal composite built with the *current* background and fresh backdrop; report `time_to_clean` = ms until error stays below threshold (e.g., MAE ≤ 2/255) after each background step, and the maximum stale duration. Target: ≤ `FRAME_TTL_MS` on (a)/(b) without scene events, ≤ 1 message tick with simulated scene events, 0 at rest before TTL.
- **TTL boundary flicker:** mean |ΔRGB| across the frame before and after expiry on a static scene; target below a chosen perceptual threshold (e.g., mean < 4/255, max local < 12/255) or retune Tier-2 tint.
- **Capture/CPU budget:** count synthetic capture requests, captured pixels, strip calls, timer wakeups and ULW calls per scenario; expect: 1 capture on fresh show, 0 captures in steady LIVE idle, 0 timer wakeups per 10 s idle, O(move/travel) strips, ≤1 compose+ULW per scene event/expiry, ULW suppressed when only hit metadata changes.
- **Optical quality:** PSNR/SSIM of the final composite against the 8× reference over stripe, text and gradient backgrounds, before vs after (grid + rim + adaptive changes), per DPI; rim highlight 10–90% width in physical px across DPI (target variation ≤15%); edge coverage profile monotonic (no double edge at outer silhouette); glyph edge 10–90% width at 96–250% DPI; `theme_contrast` unchanged.
- **Memory/time:** assert map ≤1 MiB, window DIB + samples + transient DIB ≤4 MiB at each DPI; report `compose` median/p95 µs (existing benchmark `render_proof.rs:224-241`) and a new `capture` timing on Windows for 40 KB vs 260 KB maps.
- **Manual Windows checklist:** not yet run. Scroll a long webpage/PDF with the pill stationary; play video; drag a window under the pill; show/hide via Alt-Tab quickly; move across a 100%↔250% monitor boundary; watch the TTL expiry at rest. Record whether any stale text/image is visible and whether the expiry step is noticeable. Also update README:39 and V81.md:19-21, which currently document "A stationary pill does not continuously update the map for video or scrolling" and "The map … is discarded on hide" — they must state the TTL fallback to live transparency and that no sample outlives the TTL.

## 9. Prioritized changes

1. **P0 — Perishable frames:** `captured_at`, `FRAME_TTL_MS`, `expire()`, `next_deadline()`, `TIMER_BACKDROP` one-shot on the tray HWND, live fallback compose, timer kill on hide. Removes F1 unconditionally.
2. **P0 — Scene invalidation:** `SCENE_EPOCH` + coalesced `WM_APP_SCENE` from `hook_proc`; drop frame and recompose live on foreground/window move/scroll/caret events. Removes most of the TTL window.
3. **P0 — Capture legality & retry:** reject rect ∩ (visible pill ∪ pending viewport); write `last_attempt` only on success; `prepare` returns `had_frame` so drops recompose; handle size/owner/DPI drops as LIVE without a dead cooldown; fix hide-reversal and DPI-transition paths (F2–F5).
4. **P0 — Premultiplied `over()`** and rim/glint consistency; channel ≤ alpha clamp. (F12a)
5. **P0 — 1-px grid (`MAX_CELLS = 262_144`), `SRCCOPY` at cell 1, cell/DPI-aware fade and strips, `region` min width 1.** Fixes F6–F8 and the pixelated look.
6. **P1 — ULW suppression** via submitted signature + hit digest. (F11)
7. **P1 — Optical pass:** DPI-floored Gaussian widths, rim stack with motion energy and luminance roll-off, inner top crescent, `FrameStats` adaptive tint/shadow, text coverage curve. (All only on existing frames.)
8. **P1 — Tests/harness:** pure core + invariants §7; `render_proof` staleness/TTL/ULW metrics §8; doc updates.
9. **P2 — Plan B rim-only live glass** prototype (ring capture outside the silhouette, unshadow, interior live alpha); **optional hide-capture-show stationary refresh** behind a flag only if measured blink/self-ghost is acceptable; re-evaluate DirectComposition host backdrop when dropping Win10.

## 10. References (fetched 2026-12-18)
- Apple, *Meet Liquid Glass* (WWDC25 session 219): https://developer.apple.com/videos/play/wwdc2025/219/
- Microsoft Learn, `DWMWINDOWATTRIBUTE` / `DWMWA_SYSTEMBACKDROP_TYPE`: https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute · https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwm_systembackdrop_type
- Microsoft Learn, `SetWindowDisplayAffinity`, `UpdateLayeredWindow`, `BitBlt`, `PrintWindow`: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity · https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow · https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-bitblt · https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-printwindow
- Microsoft Learn, *Screen capture* (`Windows.Graphics.Capture`), `GraphicsCaptureSession`, `IsBorderRequired`: https://learn.microsoft.com/en-us/windows/apps/develop/media-authoring-processing/screen-capture · https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscapturesession · https://learn.microsoft.com/en-us/uwp/api/windows.graphics.capture.graphicscapturesession.isborderrequired
- Microsoft Learn, *DirectComposition*, `IDCompositionDevice::CreateTargetForHwnd`, `Compositor.CreateHostBackdropBrush`: https://learn.microsoft.com/en-us/windows/win32/directcomp/directcomposition-portal · https://learn.microsoft.com/en-us/windows/win32/api/dcomp/nf-dcomp-idcompositiondevice-createtargetforhwnd · https://learn.microsoft.com/en-us/uwp/api/windows.ui.composition.compositor.createhostbackdropbrush
- Microsoft Learn, *Acrylic material*, *System backdrops (Mica/Acrylic)*, `DwmEnableBlurBehindWindow`: https://learn.microsoft.com/en-us/windows/apps/design/style/acrylic · https://learn.microsoft.com/en-us/windows/apps/develop/ui/system-backdrops · https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/nf-dwmapi-dwmenableblurbehindwindow
- `SetWindowCompositionAttribute` is undocumented and was not fetched; the rejection is based on its undocumented status and incompatibility with `UpdateLayeredWindow`, not on a vendor statement.
