# LNG v10 Liquid Glass — synthetic offline evidence

> **These are synthetic offline renders generated on Linux, not Windows desktop
> screenshots or live DWM/GDI output.** They execute the real `src/glass.rs`
> (`Lens::draw`, `Palette`, `Motion`) and `src/backdrop.rs` (`Frame`,
> `frame_stats`, `sample_at`, `Backdrop::expire`, `synthetic_rgb`) from this
> worktree against a small stub for the Windows API imports. No GDI screen
> capture, DirectWrite, layered-window upload, DWM composition, timer loop,
> power/session broadcast, or Windows interactive check was run. Windows runtime
> evidence is still required (see [Limitations](#limitations)).

## Provenance and reproducibility

- Current renderer: `src/glass.rs` and `src/backdrop.rs` on branch
  `feat/glass-v10` (baseline `768e670`).
- v8.1 baseline (`--before-ref`, default pinned to tag **`v8.1`**, commit
  `8988c3a7412d43539c595ef23f7265833d82b744`): extracted with
  `git show v8.1:src/glass.rs`. It is no longer `main`, which now equals v9 HEAD
  and would make a "before" comparison zero.
- v9 baseline (`--v9-ref`, default tag **`v9.0.1`**, commit
  `768e670cda236d718dcb90c4c6985c7c8dd33bf5`): extracted with
  `git show v9.0.1:src/glass.rs` for the v9-vs-v10 panels.
- Backgrounds: deterministic synthetic stripe (`synthetic_rgb`), colorful
  gradient, busy patterned tiles/rules, and checkerboard. No assets are copied.
- Glyphs: synthetic 5×7 block coverage mask for `EN RU KZ` fed through the real
  `glyphs` input of `Lens::draw`; this is **not** DirectWrite output.
- Geometry: three 20-logical-px labels with production metrics
  (`outer_h=32`, `capsule_h=26`, `pad_x=10`, `gap=6`, `inset=3`,
  `shadow_pad=16` logical px), scaled with `pill_geom::px`.
- Sampling policy now **mirrors production** (`present::sample_factor`): 2×2
  supersampling only when `body_h <= 48` and `w*h <= 32K`, so 100/125/150% use
  2× and 175/200% use 1×. The earlier v9 preview rendered 200% at 2× even though
  production used 1×; that mismatch is removed.
- Palette index 0 (Glacier), default motion; active capsule on `EN`.

```sh
# Linux offline preview (stdlib Python + Cargo/Rust + Git; no network/PIL)
python3 tools/render_preview/render_preview.py --out v10-evidence
# Defaults: --before-ref v8.1 --v9-ref v9.0.1

# Python validator/determinism unit tests
(cd tools/render_preview && python3 -m unittest -v test_render_preview.py)

# Windows-target typecheck of the binary and all tests
CARGO_TARGET_DIR=/tmp/opencode/target-wincheck-glass \
  cargo check --locked --target x86_64-pc-windows-msvc --tests

# Optional: run the pure glass/backdrop unit tests on Linux via the stub crate
python3 tools/render_preview/render_preview.py --out /tmp/v10-check --keep-work /tmp/lng-preview-work
(cd /tmp/lng-preview-work && cargo test --release --lib -- --skip render_previews)
```

The harness renders every current panel twice and asserts equality
(`deterministic_panels_checked=13`, `deterministic_mismatches=0`), and the
Python driver rebuilds all boards from the raw panels and requires byte-identical
PNGs. It also fails on zero v8.1/v9/v10 or refraction diffs, a non-zero TTL
fallback diff, wrong DPI sampling policy, or missing measurements.

## Images

| File | Size | SHA-256 | Shows |
| --- | ---: | --- | --- |
| `refraction-off-vs-on-v10.png` | 564×388, 48,402 B | `5dad04c62b571d81a7568800c356efb76869e066afe13b90ddbf42060b6d40c7` | v10 at 150% DPI: live fallback vs fresh synthetic backdrop, dark and light stripes. |
| `v81-vs-v10-dark.png` | 564×208, 26,119 B | `71e18b48e84ab656cac798fa68e620aa42aa4c42cd2f6c2f88eebe63cbd7df9b` | v8.1 tag vs v10, dark stripe, refraction on. |
| `v81-vs-v10-light.png` | 564×208, 25,131 B | `e6185820d9926a37de120a6b48dbb8d02d07d09bb7a98bf8081b40d21abeab44` | v8.1 tag vs v10, light stripe, refraction on. |
| `v9-vs-v10-dark.png` | 564×208, 23,351 B | `b87dbc5b9ec02ac9e013f8347e40421b9f368cdc4f462dcc8ead11fc13afb855` | v9 tag vs v10, dark stripe, refraction on. |
| `v9-vs-v10-light.png` | 564×208, 22,380 B | `1c41bf764ee77d78ca789c1d5a1391be9ab1831064d56dc942fec2332a4b638e` | v9 tag vs v10, light stripe, refraction on. |
| `colorful-backdrop-v10.png` | 836×354, 110,543 B | `c58541adf91c62e22ac25cab5ae252d73171c2020c692cfddc303f52e7b1db3d` | Live fallback vs v9 vs v10 over a saturated gradient, dark and light palettes. |
| `patterned-backdrop-v10.png` | 836×354, 80,294 B | `badde951eb1fd2907d6cecd28f519d324debdce08f799c759e53744db8f2b612` | Live fallback vs v9 vs v10 over a busy synthetic pattern, dark and light palettes. |
| `dpi-edges-v10.png` | 1445×436, 88,927 B | `a51173e3a2d75c1ab38f1d1046e38eae11bbfdff664cb2b79f9a3e7c1ab51872` | 100/125/150/175/200% DPI native panels plus 4× nearest-neighbor left-endpoint crops. |
| `fallback-after-ttl-v10.png` | 564×388, 45,888 B | `16811c845b156ade6c3a704435681fdf7a29a4e8c0e783310e2910dcf8b629e0` | Fresh backdrop vs TTL-expired live fallback on unchanged stripe and changed checkerboard. |

## What changed

### P0 correctness

- **Preview baseline pinned.** `--before-ref` defaults to tag `v8.1`; a separate
  `--v9-ref` (default `v9.0.1`) supplies the v9 comparison. Both refs must
  resolve to distinct commits. Driver and Python assertions require non-zero
  v8.1-vs-v10, v9-vs-v10 and refraction diffs on every tone/background, plus a
  zero TTL-fallback diff and deterministic output.
- **Retention-correct statistics.** `Frame::stats_at(now)` (used by `frame.stats()`
  and `Lens::draw`) computes luma, busy and chroma weighted by each column's live
  retention; expired columns have zero weight and an all-expired frame returns
  `FrameStats::NEUTRAL`. A fresh-frame fast path reuses the cached stats.
- **Live-column interpolation.** `Frame::sample_at` no longer rejects the whole
  2×2 pair when one sampled column is expired. It weights colours and retention
  by spatial weight × column retention, renormalising to the live neighbour, and
  returns `None` only when the combined weight vanishes. Expired pixels still
  never enter the result.
- **Power/session/lock invalidation.** The tray window now handles
  `WM_POWERBROADCAST` (suspend + resume variants) and `WM_WTSSESSION_CHANGE`
  (console/remote connect-disconnect, lock/unlock) using raw documented message
  ids (no Cargo feature changes) and best-effort `WTSRegisterSessionNotification`
  via a direct `wtsapi32` import. A transition drops the frame, recomposes live
  at most once, and re-syncs/kills the one-shot TTL timer.
- **Fail-closed capture unchanged.** Capture legality, single-monitor check,
  display-affinity fail-closed rule, visible-pill exclusion and
  `CAPTUREBLT`-free GDI read are untouched.

### P1 optics and readability

- Subtle radial 3-channel dispersion (`dispersion_shift`, max 0.55 logical px
  in the outer bevel, 0.22 in the capsule lens, zero in the flat interior) with
  per-channel premultiplied transmission; fast single-sample path when zero.
- Restrained near-neutral shell/idle ink (`#2b2e34`/`#e9ecf0` dark,
  `#f3f5f7`/`#3c4046` light), cooler indigo Iris palette, lower busy adaptive
  tint (0.06 dark / 0.09 light) and ceiling 0.90 (was 0.92).
- Local luminance + chroma highlight gain (`highlight_scale`, bounded
  `[0.473, 1.0]`) and adaptive capsule gradient (`capsule_gradient`, bounded
  6% away from ink) improve active-capsule text contrast and reduce neon/muddy
  tinting on busy/colourful backdrops.
- Edge coverage (`edge_coverage`) is an analytic one-physical-pixel ramp at all
  DPIs; line sigmas are floored to physical pixels (`line_sigma`).

## Measured facts from the v10 render run

All numbers below are from synthetic Linux runs on this host; timings vary by
host and are not Windows performance claims.

**Diff pixels (default output, 150% DPI, 256×96 window):**

| Comparison | Dark | Light |
| --- | ---: | ---: |
| Refraction off vs on (v10) | 11,678 px, max Δ 91 | 14,264 px, max Δ 84 |
| v8.1 vs v10 | 14,348 px, max Δ 48 | 15,113 px, max Δ 39 |
| v9 vs v10 | 9,329 px, max Δ 29 | 9,351 px, max Δ 31 |
| Colorful backdrop: v9 vs v10 | 9,376 px, max Δ 27 | 9,376 px, max Δ 31 |
| Patterned backdrop: v9 vs v10 | 9,377 px, max Δ 27 | 9,386 px, max Δ 31 |

**Measured rendered text contrast** (minimum WCAG relative-luminance contrast
between opaque full-coverage synthetic glyph pixels and the active capsule
background behind them, palette 0, synthetic backdrop frame, rendered pixels —
not palette values):

| DPI | Dark v9 → v10 | Light v9 → v10 |
| --- | ---: | ---: |
| 100% | 9.942 → 10.039 | 5.650 → 5.759 |
| 125% | 9.928 → 9.942 | 5.650 → 5.737 |
| 150% | 9.845 → 9.942 | 5.573 → 5.679 |
| 175% | 9.832 → 9.845 | 5.573 → 5.679 |
| 200% | 9.832 → 9.845 | 5.573 → 5.658 |

**Edge AA across DPI** (left endpoint, center row, partial-alpha pixels in the
ramp): 4 / 5 / 5 / 5 / 6 at 100/125/150/175/200%; no hard one-pixel step. The
200% panel is 1×, matching production.

**TTL fallback:** `FRAME_TTL_MS=480`; fresh vs expired differs in 11,678 px;
un-expired stale frame over changed checkerboard differs from live material in
13,859 px (max Δ 89); expired fallback vs clean live material is 0 px, max Δ 0
(byte-identical).

**Boundedness (measured/analytical):**

- 150% panel render (256×96 output, 2× supersampled, dispersion + 3-channel
  sampling): mean **9.7 ms/frame** over 20 release iterations on this shared
  Linux host (≈9.7 µs per output pixel); static render only, no animation loop.
- Retention-weighted live stats during the fade window: **~0.42 ms/call** for
  the 24,576-cell 150% map (500 calls); the fresh path is cached.
- Backdrop frame memory: `colors` ≤ 262,144 cells × 4 B = **1 MiB**; `col_times`
  = `cols` × 8 B (2 KiB at 150%; ≤ **16 KiB** for the maximum legal 2048-wide
  capture rect); transient capture DIB ≤ **1 MiB**, alive only inside
  `read_map` and freed after the copy. Persistent window DIB = `w*h*4`
  (98,304 B at 150%, 174,080 B at 200%). 2×2 scratch is capped at **512 KiB**
  (393,216 B used at 150%; zero at 175/200% under the production policy), plus
  the glyph buffer and small `Frame` metadata. Peak capture-time transient
  allocation is therefore ≈2.02 MiB (map + `col_times` + DIB) before window DIB
  and scratch; nothing is persisted or written to disk by the app.

## Limitations

- **Not Windows runtime evidence.** No Windows desktop capture, live DWM
  composition, layered-window upload, timer/fade runtime, `WM_POWERBROADCAST`
  or `WM_WTSSESSION_CHANGE` delivery, lock/unlock/sleep/resume behavior,
  multi-monitor/DPI change, or interactive click/drag/hover test was run.
  `wtsapi32` registration is best-effort and linking/delivery must be verified
  on Windows. Windows tests/CI and real interactive runtime checks remain
  required.
- **TTL-bound body refraction.** Capture refuses any rectangle overlapping the
  visible pill, so a stationary pill cannot refresh its background: refraction
  is TTL-bound (fresh for ~384 ms, fading over the final 96 ms, then live
  fallback). Hide-reversal, DPI change and resize also use live material until
  the pill is hidden and freshly captured. No blink/self-capture overlays or
  bounded live outer-rim sampling prototype was added in v10; fail-closed
  capture behavior takes precedence.
- **Protected content / accessibility paths.** Display-affinity fail-closed
  capture and the high-contrast, disabled-transparency and solid live paths are
  unchanged; they are covered by existing Windows tests, not by these previews
  (preview boards only render normal refractive palettes).
- **Synthetic text and layout.** Glyphs are a 5×7 block mask, not DirectWrite;
  only `EN RU KZ` at equal 20-logical-px label widths and palette 0 are shown;
  hover/press/velocity/reduced-motion states and non-default palettes are not
  rendered here. Mixed-DPI multi-monitor rendering is not supported by the
  preview tool (single-DPI panels only).
- **Contrast metric scope.** Rendered contrast measures solid glyph cores over
  the active capsule on a synthetic frame; antialiased glyph-edge pixels are
  lower by construction, and real wallpaper/app content, Windows accent palettes
  and DirectWrite gamma were not measured.
- **Power/session and memory claims** are static/analytical plus Linux
  measurements; Windows allocator/GDI behavior for the transient DIB and
  session broadcast timing were not measured on Windows.
