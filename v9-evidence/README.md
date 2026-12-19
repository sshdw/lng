# LNG v9 Liquid Glass offline preview evidence

> **Snapshot note (release candidate):** These PNGs were generated during the RC cycle from the v9 worktree at `d7646d7`, before the final per-column glass TTL/fade and timer-failure hardening. They remain synthetic offline comparisons produced by the real optical/backdrop code paths at that revision; they are not Windows runtime or interactive verification. Re-running the command below on the final commit regenerates them from the final source.

These images are **offline renders generated on Linux**, not Windows desktop screenshots. They execute the actual Rust optical code (`Lens::draw`, `Palette`, and `Motion` from `src/glass.rs`) and the actual synthetic backdrop/expiry code (`synthetic_rgb`, `synthetic_frame`, and `Backdrop::expire` from `src/backdrop.rs`) against a small stub for the Windows API imports. Only non-rendering Windows calls (registry, accessibility, GDI handles used by sampling) are stubbed.

- Before: `src/glass.rs` extracted from `main` at `8988c3a` (LNG 8.1).
- After: `src/glass.rs` from the v9 worktree at `d7646d7`.
- Backgrounds: the synthetic stripe from `backdrop.rs::synthetic_rgb` (dark and light), composited under the premultiplied pill surface with the same formula as `v8.1`'s `over_stripe`. The changed-background example uses a separate deterministic checkerboard to make stale captured pixels visible.
- Glyphs: a synthetic 5×7 bitmap coverage mask for `EN RU KZ` fed through the real `glyphs` input of `Lens::draw`. It is not DirectWrite output.
- Geometry: three 20-logical-px labels with the production metrics (`outer_h = 32`, `capsule_h = 26`, `pad_x = 10`, `gap = 6`, `inset = 3`, `shadow_pad = 16` logical px), scaled with `pill_geom::px`. Active capsule is on `EN`; motion is default; palette is preset index 0 (Glacier).
- DPI scales: 100%, 125%, 150%, 200% (`dpi = 96/120/144/192`, window heights `64/80/96/128`, body widths `138/177/208/276`, window widths `170/217/256/340`).
- Supersampling: all preview glass surfaces are rendered at 2× and resolved with the real premultiplied 2×2 box filter (`resolve_2x`), as requested for this comparison. Note production uses 2×2 only for small controls (`body_h <= 48`), so 200% in production uses 1×.

## Images

| File | Size | Shows |
| --- | ---: | --- |
| `refraction-off-vs-on-v9.png` | 564×388, 47.8 KB | v9 at 150% DPI: refraction off (live fallback, no backdrop) vs on (fresh synthetic backdrop), dark and light stripes. |
| `refraction-v81-vs-v9-dark.png` | 564×191, 25.8 KB | v8.1 (`main`) vs v9 on the dark synthetic stripe, refraction on, same geometry and palette. |
| `refraction-v81-vs-v9-light.png` | 564×191, 24.3 KB | v8.1 (`main`) vs v9 on the light synthetic stripe, refraction on. |
| `dpi-edges-v9.png` | 1128×436, 70.1 KB | v9 dark stripe at 100/125/150/200% native display size, plus 4× nearest-neighbor crops of the left endpoint/bevel for edge/AA inspection. |
| `fallback-after-ttl.png` | 564×388, 47.0 KB | v9 at 150% DPI: fresh backdrop vs TTL-expired live fallback, on the unchanged stripe and after the background changes to a checkerboard. |

## What changed between v8.1 and v9

- Rim/glint/highlight compositing uses correct premultiplied `over()` (white glint now adds premultiplied white instead of alpha only).
- Highlight widths are floored to physical pixels across DPI (`sig(base, floor_px)`).
- Rim stack includes motion energy, a luminance roll-off that only calms bright backgrounds, rebalanced outer-silhouette coefficients, and an inner top crescent on the selection capsule.
- Adaptive tint/transmission/shadow uses `FrameStats` (`mean_luma`, `busy`) from the captured map and fades with `Frame.retention()`.
- Backdrop frames are perishable (`FRAME_TTL_MS = 480`). In the preview driver, the fresh frame is obtained from the real synthetic backdrop and dropped via `Backdrop::expire(deadline)`.

## Measured facts from the render run

The harness asserts key invariants and prints these measurements (`expired_fallback_vs_live_changed_bg_diff_pixels=0`):

- `refraction off` vs `on` (150% DPI): 11,578 differing pixels / max channel delta 90 (dark); 13,433 / 83 (light).
- v8.1 vs v9 (refraction on): 13,471 differing pixels / max channel delta 44 (dark); 13,349 / 23 (light).
- TTL fallback: `frame_ttl_ms=480`; fresh vs expired differs in 11,578 pixels; on the changed checkerboard, the un-expired stale frame differs from live material in 13,614 pixels (max delta 89), while the TTL-expired fallback is **byte-identical** to rendering with no backdrop (0 differing pixels).

## Reproduce

Requires Python 3 (stdlib only), Git, and Cargo/Rust. No network, PIL, or Windows toolchain is needed.

```sh
python3 tools/render_preview/render_preview.py --out v9-evidence --before-ref main
```

The script builds a temporary crate from `tools/render_preview/driver_lib.rs`, `tools/render_preview/stub-windows/`, the worktree's `src/glass.rs` and `src/backdrop.rs`, and `git show main:src/glass.rs`; it runs the `render_previews` test, composites the raw BGRA panels, adds captions/crops, and writes the PNGs with a stdlib zlib/struct PNG encoder. Use `--keep-work ./preview-work` to inspect the temporary crate and raw panels.

## Limitations

- **Not Windows desktop verification.** These are synthetic offline renders; no screen capture, layered-window upload, timer, DWM composition, or Windows visual check was performed here.
- **No DirectWrite glyphs.** Text is a synthetic block bitmap mask; real glyph hinting, subpixel coverage, and font metrics are not represented. The synthetic mask only exercises the text compositing path in `Lens::draw`.
- **Backdrop capture/refraction layout simplified.** The preview uses the real synthetic frame and sampling code paths, but not Windows GDI screen capture, leading strips, window occlusion, or multi-monitor/DPI change handling. `Backdrop::prepare` cannot be exercised without Win32 foreground/monitor state.
- **2×2 supersampling everywhere.** Per the evidence brief, all preview scales are rendered at 2× and box-resolved; production uses 1× for larger windows (`body_h > 48` or > 32K pixels).
- Windows CI tests (`render_proof.rs`, `present.rs`, `backdrop.rs`, `glass.rs`) remain the source of truth for Windows Direct2D/DirectWrite composition assertions; they were not run on this Linux VPS.
