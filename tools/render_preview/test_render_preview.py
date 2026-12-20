#!/usr/bin/env python3
"""Unit tests for the offline preview driver's validation and determinism."""

from __future__ import annotations

import subprocess
import tempfile
import unittest
from pathlib import Path

import render_preview as rp


def sample_measurements() -> str:
    lines = [
        "baseline_ref=v8.1 baseline_commit=8988c3a",
        "v9_ref=v9.0.1 v9_commit=768e670",
        "refraction_diff_pixels_dark=100 max_delta=50",
        "refraction_diff_pixels_light=100 max_delta=50",
        "v81_vs_v10_diff_pixels_dark=100 max_delta=50",
        "v81_vs_v10_diff_pixels_light=100 max_delta=50",
        "v9_vs_v10_diff_pixels_dark=100 max_delta=50",
        "v9_vs_v10_diff_pixels_light=100 max_delta=50",
        "fresh_vs_expired_diff_pixels=100 max_delta=50",
        "stale_vs_live_changed_bg_diff_pixels=100 max_delta=50",
        "expired_fallback_vs_live_changed_bg_diff_pixels=0 max_delta=0",
        "frame_ttl_ms=480",
        "deterministic_panels_checked=13",
        "deterministic_mismatches=0",
        "preview_render_mean_us=9000",
        "frame_map_bytes=98304",
        "window_dib_bytes=98304",
    ]
    for name in ("colorful", "patterned"):
        for tone in ("dark", "light"):
            for kind in ("refraction", "v9_vs_v10", "v81_vs_v10"):
                lines.append(f"{name}_{kind}_diff_pixels_{tone}=100 max_delta=50")
    for dpi, factor in [(96, 2), (120, 2), (144, 2), (168, 1), (192, 1)]:
        lines.append(f"supersample_dpi_{dpi}={factor}")
    return "\n".join(lines) + "\n"


class PreviewTests(unittest.TestCase):
    def test_default_baseline_is_pinned_to_v81_not_main(self):
        self.assertEqual(rp.DEFAULT_BEFORE_REF, "v8.1")
        self.assertEqual(rp.DEFAULT_V9_REF, "v9.0.1")
        self.assertNotEqual(rp.DEFAULT_BEFORE_REF, "main")

    def test_validate_accepts_nonzero_baseline_and_optics(self):
        values = rp.validate_measurements(sample_measurements())
        self.assertEqual(rp.first_int(values, "v81_vs_v10_diff_pixels_dark"), 100)

    def test_validate_rejects_zero_v81_baseline_diff(self):
        text = sample_measurements().replace(
            "v81_vs_v10_diff_pixels_dark=100 max_delta=50",
            "v81_vs_v10_diff_pixels_dark=0 max_delta=0",
        )
        with self.assertRaises(SystemExit):
            rp.validate_measurements(text)

    def test_validate_rejects_zero_v9_diff_and_stale_fallback(self):
        for old, new in [
            (
                "v9_vs_v10_diff_pixels_light=100 max_delta=50",
                "v9_vs_v10_diff_pixels_light=0 max_delta=0",
            ),
            (
                "expired_fallback_vs_live_changed_bg_diff_pixels=0 max_delta=0",
                "expired_fallback_vs_live_changed_bg_diff_pixels=9 max_delta=4",
            ),
            ("deterministic_mismatches=0", "deterministic_mismatches=1"),
            ("supersample_dpi_192=1", "supersample_dpi_192=2"),
        ]:
            self.assertIn(old, sample_measurements())
            with self.assertRaises(SystemExit):
                rp.validate_measurements(sample_measurements().replace(old, new))

    def test_validate_rejects_missing_or_malformed_measurement(self):
        with self.assertRaises(SystemExit):
            rp.validate_measurements(sample_measurements().replace("frame_ttl_ms=480\n", ""))
        with self.assertRaises(SystemExit):
            rp.validate_measurements(
                sample_measurements().replace("preview_render_mean_us=9000", "preview_render_mean_us=0")
            )

    def test_png_writer_is_deterministic(self):
        w, h = 16, 8
        rgb = bytes((x * 13 + y * 29) % 256 for y in range(h) for x in range(w) for _ in range(3))
        with tempfile.TemporaryDirectory() as tmp:
            a = Path(tmp) / "a.png"
            b = Path(tmp) / "b.png"
            rp.write_png(a, w, h, rgb)
            rp.write_png(b, w, h, rgb)
            self.assertEqual(a.read_bytes(), b.read_bytes())
            self.assertTrue(a.read_bytes().startswith(b"\x89PNG\r\n\x1a\n"))

    def test_pinned_refs_resolve_to_distinct_commits(self):
        before = rp.resolve_commit(rp.ROOT, rp.DEFAULT_BEFORE_REF)
        v9 = rp.resolve_commit(rp.ROOT, rp.DEFAULT_V9_REF)
        self.assertNotEqual(before, v9)
        self.assertEqual(before, "8988c3a7412d43539c595ef23f7265833d82b744")
        self.assertEqual(v9, "768e670cda236d718dcb90c4c6985c7c8dd33bf5")
        self.assertNotEqual(rp.show_glass(rp.ROOT, before), rp.show_glass(rp.ROOT, v9))


if __name__ == "__main__":
    unittest.main()
