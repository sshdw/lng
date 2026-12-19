#!/usr/bin/env python3
"""Render honest offline Liquid Glass before/after previews on Linux.

Compiles the repository's real `src/glass.rs` and `src/backdrop.rs` against a
tiny stub for the Windows APIs they mention, plus v8.1's `src/glass.rs`
extracted from a git revision (default `main`). No Windows desktop capture or
DirectWrite rendering is involved: backgrounds and text are synthetic.

Usage:
    python3 tools/render_preview/render_preview.py
    python3 tools/render_preview/render_preview.py --out v9-evidence --before-ref main
"""

from __future__ import annotations

import argparse
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOL = Path(__file__).resolve().parent

BG = (20, 22, 28)
TITLE = (250, 252, 255)
TEXT = (214, 220, 230)
ACCENT = (128, 200, 255)
BORDER = (58, 64, 76)

FONT = {
    " ": ["00000"] * 7,
    "A": ["01110", "10001", "10001", "11111", "10001", "10001", "10001"],
    "B": ["11110", "10001", "10001", "11110", "10001", "10001", "11110"],
    "C": ["01110", "10001", "10000", "10000", "10000", "10001", "01110"],
    "D": ["11110", "10001", "10001", "10001", "10001", "10001", "11110"],
    "E": ["11111", "10000", "10000", "11110", "10000", "10000", "11111"],
    "F": ["11111", "10000", "10000", "11110", "10000", "10000", "10000"],
    "G": ["01110", "10001", "10000", "10111", "10001", "10001", "01111"],
    "H": ["10001", "10001", "10001", "11111", "10001", "10001", "10001"],
    "I": ["01110", "00100", "00100", "00100", "00100", "00100", "01110"],
    "J": ["00111", "00010", "00010", "00010", "00010", "10010", "01100"],
    "K": ["10001", "10010", "10100", "11000", "10100", "10010", "10001"],
    "L": ["10000", "10000", "10000", "10000", "10000", "10000", "11111"],
    "M": ["10001", "11011", "10101", "10101", "10001", "10001", "10001"],
    "N": ["10001", "11001", "10101", "10011", "10001", "10001", "10001"],
    "O": ["01110", "10001", "10001", "10001", "10001", "10001", "01110"],
    "P": ["11110", "10001", "10001", "11110", "10000", "10000", "10000"],
    "Q": ["01110", "10001", "10001", "10001", "10101", "10010", "01101"],
    "R": ["11110", "10001", "10001", "11110", "10100", "10010", "10001"],
    "S": ["01111", "10000", "10000", "01110", "00001", "00001", "11110"],
    "T": ["11111", "00100", "00100", "00100", "00100", "00100", "00100"],
    "U": ["10001", "10001", "10001", "10001", "10001", "10001", "01110"],
    "V": ["10001", "10001", "10001", "10001", "10001", "01010", "00100"],
    "W": ["10001", "10001", "10001", "10101", "10101", "11011", "10001"],
    "X": ["10001", "10001", "01010", "00100", "01010", "10001", "10001"],
    "Y": ["10001", "10001", "01010", "00100", "00100", "00100", "00100"],
    "Z": ["11111", "00001", "00010", "00100", "01000", "10000", "11111"],
    "0": ["01110", "10011", "10101", "10101", "10101", "11001", "01110"],
    "1": ["00100", "01100", "00100", "00100", "00100", "00100", "01110"],
    "2": ["01110", "10001", "00001", "00010", "00100", "01000", "11111"],
    "3": ["11110", "00001", "00001", "01110", "00001", "00001", "11110"],
    "4": ["00010", "00110", "01010", "10010", "11111", "00010", "00010"],
    "5": ["11111", "10000", "11110", "00001", "00001", "10001", "01110"],
    "6": ["00110", "01000", "10000", "11110", "10001", "10001", "01110"],
    "7": ["11111", "00001", "00010", "00100", "01000", "01000", "01000"],
    "8": ["01110", "10001", "10001", "01110", "10001", "10001", "01110"],
    "9": ["01110", "10001", "10001", "01111", "00001", "00010", "01100"],
    "%": ["11001", "11010", "00010", "00100", "01000", "01011", "10011"],
    "-": ["00000", "00000", "00000", "11111", "00000", "00000", "00000"],
    ".": ["00000", "00000", "00000", "00000", "00000", "00110", "00110"],
    ",": ["00000", "00000", "00000", "00000", "00110", "00100", "01000"],
    ":": ["00000", "00110", "00110", "00000", "00110", "00110", "00000"],
    "/": ["00001", "00010", "00010", "00100", "01000", "01000", "10000"],
    "(": ["00010", "00100", "01000", "01000", "01000", "00100", "00010"],
    ")": ["01000", "00100", "00010", "00010", "00010", "00100", "01000"],
    "+": ["00000", "00100", "00100", "11111", "00100", "00100", "00000"],
    "=": ["00000", "00000", "11111", "00000", "11111", "00000", "00000"],
    "_": ["00000", "00000", "00000", "00000", "00000", "00000", "11111"],
    "!": ["00100", "00100", "00100", "00100", "00100", "00000", "00100"],
}


class Canvas:
    def __init__(self, w: int, h: int, bg=BG):
        self.w = w
        self.h = h
        self.buf = bytearray(bytes(bg) * (w * h))

    def rect(self, x: int, y: int, w: int, h: int, color):
        x0 = max(0, x)
        y0 = max(0, y)
        x1 = min(self.w, x + w)
        y1 = min(self.h, y + h)
        if x1 <= x0 or y1 <= y0:
            return
        row = bytes(color) * (x1 - x0)
        for yy in range(y0, y1):
            start = (yy * self.w + x0) * 3
            self.buf[start : start + len(row)] = row

    def outline(self, x: int, y: int, w: int, h: int, color):
        self.rect(x, y, w, 1, color)
        self.rect(x, y + h - 1, w, 1, color)
        self.rect(x, y, 1, h, color)
        self.rect(x + w - 1, y, 1, h, color)

    def paste(self, panel, x: int, y: int):
        pw, ph, data = panel
        for row in range(ph):
            dst = ((y + row) * self.w + x) * 3
            src = row * pw * 3
            self.buf[dst : dst + pw * 3] = data[src : src + pw * 3]

    def text_width(self, text: str, scale: int) -> int:
        return len(text) * 6 * scale - scale

    def text(self, x: int, y: int, text: str, scale: int, color):
        for ch in text.upper():
            pat = FONT.get(ch, FONT[" "])
            for row, bits in enumerate(pat):
                for col, bit in enumerate(bits):
                    if bit == "1":
                        self.rect(
                            x + col * scale,
                            y + row * scale,
                            scale,
                            scale,
                            color,
                        )
            x += 6 * scale

    def text_centered(self, cx: int, y: int, text: str, scale: int, color):
        x = cx - self.text_width(text, scale) // 2
        self.text(max(0, x), y, text, scale, color)


def wrap_text(text: str, width_px: int, scale: int):
    max_chars = max(1, width_px // (6 * scale))
    words = text.upper().split()
    lines = []
    cur = ""
    for word in words:
        candidate = word if not cur else cur + " " + word
        if len(candidate) <= max_chars:
            cur = candidate
        else:
            if cur:
                lines.append(cur)
            cur = word
    if cur:
        lines.append(cur)
    return lines or [""]


def write_png(path: Path, w: int, h: int, rgb: bytes):
    """Stdlib-only RGB PNG writer with simple Sub/Up/None row filters."""
    raw = bytearray()
    prev = bytearray(w * 3)
    stride = w * 3
    for y in range(h):
        row = rgb[y * stride : (y + 1) * stride]
        # None, Sub, Up candidate filters; pick the smallest signed-byte score.
        none = bytes(row)
        sub = bytearray(stride)
        for i in range(stride):
            sub[i] = (row[i] - (row[i - 3] if i >= 3 else 0)) & 255
        up = bytearray(stride)
        for i in range(stride):
            up[i] = (row[i] - prev[i]) & 255
        candidates = ((0, none), (1, sub), (2, up))
        best_type, best_data, best_score = 0, none, None
        for ftype, data in candidates:
            score = 0
            for b in data:
                score += b if b < 128 else 256 - b
            if best_score is None or score < best_score:
                best_type, best_data, best_score = ftype, data, score
        raw.append(best_type)
        raw.extend(best_data)
        prev = bytearray(row)

    def chunk(tag: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )
    path.write_bytes(png)


def read_panels(panel_dir: Path):
    panels = {}
    for line in (panel_dir / "manifest.txt").read_text().splitlines():
        if not line.strip():
            continue
        key, w, h, filename = line.split()
        w, h = int(w), int(h)
        bgra = (panel_dir / filename).read_bytes()
        assert len(bgra) == w * h * 4, key
        rgb = bytearray(w * h * 3)
        for i in range(w * h):
            b = bgra[i * 4]
            g = bgra[i * 4 + 1]
            r = bgra[i * 4 + 2]
            rgb[i * 3] = r
            rgb[i * 3 + 1] = g
            rgb[i * 3 + 2] = b
        panels[key] = (w, h, bytes(rgb))
    return panels


def px(logical: int, dpi: int) -> int:
    return (logical * dpi + 48) // 96


def crop_left_bevel(panel, dpi: int, mag: int = 4, cw: int = 56, ch: int = 36):
    w, h, data = panel
    pad = px(16, dpi)
    x0 = max(0, min(w - cw, pad - 18))
    center_y = h // 2
    y0 = max(0, min(h - ch, center_y - ch // 2))
    out_w, out_h = cw * mag, ch * mag
    out = bytearray(out_w * out_h * 3)
    for yy in range(out_h):
        sy = y0 + yy // mag
        for xx in range(out_w):
            sx = x0 + xx // mag
            si = (sy * w + sx) * 3
            di = (yy * out_w + xx) * 3
            out[di : di + 3] = data[si : si + 3]
    return out_w, out_h, bytes(out)


def render_board(
    out_path: Path,
    title: str,
    subtitle: str,
    rows,
    panels,
):
    """rows: [(row_label_or_None, [(caption, panel_tuple), ...]), ...]"""
    margin = 18
    gutter = 16
    title_scale = 2
    sub_scale = 1
    cap_scale = 2
    ncols = max(len(cells) for _, cells in rows)
    col_widths = [0] * ncols
    for _, cells in rows:
        for c, (_, panel) in enumerate(cells):
            col_widths[c] = max(col_widths[c], panel[0])

    title_lines = wrap_text(title, 1100, title_scale)
    sub_lines = wrap_text(subtitle, 1100, sub_scale)
    y = margin
    title_ys = []
    for line in title_lines:
        title_ys.append(y)
        y += 7 * title_scale + 4
    sub_ys = []
    for line in sub_lines:
        sub_ys.append(y)
        y += 7 * sub_scale + 3
    y += 10

    laid_rows = []
    for row_label, cells in rows:
        row_label_lines = wrap_text(row_label, 1100, sub_scale) if row_label else []
        label_ys = []
        for line in row_label_lines:
            label_ys.append(y)
            y += 7 * sub_scale + 4
        if row_label_lines:
            y += 4
        cell_layouts = []
        max_cap_lines = 0
        max_panel_h = 0
        for c, (caption, panel) in enumerate(cells):
            cap_lines = wrap_text(caption, col_widths[c] - 8, cap_scale)
            max_cap_lines = max(max_cap_lines, len(cap_lines))
            max_panel_h = max(max_panel_h, panel[1])
            cell_layouts.append((cap_lines, panel))
        cap_h = max_cap_lines * (7 * cap_scale + 3) + 4
        panel_y = y + cap_h
        laid = {
            "label_lines": row_label_lines,
            "label_y": label_ys,
            "cap_y": y,
            "panel_y": panel_y,
            "cells": cell_layouts,
        }
        laid_rows.append(laid)
        y = panel_y + max_panel_h + gutter

    width = margin * 2 + sum(col_widths) + gutter * (ncols - 1)
    height = y + margin - gutter
    canvas = Canvas(width, height, BG)
    for line, ly in zip(title_lines, title_ys):
        canvas.text_centered(width // 2, ly, line, title_scale, TITLE)
    for line, sy in zip(sub_lines, sub_ys):
        canvas.text_centered(width // 2, sy, line, sub_scale, TEXT)

    for laid in laid_rows:
        for line, ly in zip(laid["label_lines"], laid["label_y"]):
            canvas.text(margin, ly, line, sub_scale, ACCENT)
        for c, (cap_lines, panel) in enumerate(laid["cells"]):
            cx = margin + sum(col_widths[:c]) + gutter * c + col_widths[c] // 2
            for li, line in enumerate(cap_lines):
                canvas.text_centered(
                    cx,
                    laid["cap_y"] + li * (7 * cap_scale + 3),
                    line,
                    cap_scale,
                    TEXT,
                )
            px_x = cx - panel[0] // 2
            px_y = laid["panel_y"]
            canvas.outline(px_x - 1, px_y - 1, panel[0] + 2, panel[1] + 2, BORDER)
            canvas.paste(panel, px_x, px_y)

    write_png(out_path, width, height, bytes(canvas.buf))
    return width, height


def run_harness(repo: Path, before_ref: str, panel_dir: Path, work_dir: Path):
    stub_src = TOOL / "stub-windows"
    shutil.copytree(stub_src, work_dir / "stub-windows")
    (work_dir / "src").mkdir()
    shutil.copy2(TOOL / "driver_lib.rs", work_dir / "src" / "lib.rs")
    shutil.copy2(repo / "src" / "glass.rs", work_dir / "src" / "glass.rs")
    shutil.copy2(repo / "src" / "backdrop.rs", work_dir / "src" / "backdrop.rs")
    proc = subprocess.run(
        ["git", "-C", str(repo), "show", f"{before_ref}:src/glass.rs"],
        check=True,
        capture_output=True,
    )
    (work_dir / "src" / "v81_glass.rs").write_bytes(proc.stdout)
    (work_dir / "Cargo.toml").write_text(
        """[package]
name = "lng-preview"
version = "0.0.0"
edition = "2021"

[lib]
path = "src/lib.rs"

[dependencies]
windows = { path = "stub-windows" }
"""
    )
    env = os.environ.copy()
    env["PREVIEW_OUT"] = str(panel_dir)
    env["CARGO_TARGET_DIR"] = str(work_dir / "target")
    result = subprocess.run(
        ["cargo", "test", "--release", "--lib", "--", "--nocapture", "render_previews"],
        cwd=work_dir,
        env=env,
        capture_output=True,
        text=True,
    )
    sys.stdout.write(result.stdout)
    sys.stderr.write(result.stderr)
    if result.returncode != 0:
        raise SystemExit(f"preview harness failed with exit code {result.returncode}")
    return (panel_dir / "measurements.txt").read_text()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--repo", type=Path, default=ROOT)
    parser.add_argument("--out", type=Path, default=ROOT / "v9-evidence")
    parser.add_argument("--before-ref", default="main")
    parser.add_argument("--keep-work", type=Path, default=None)
    args = parser.parse_args()

    args.out.mkdir(parents=True, exist_ok=True)
    created = []

    if args.keep_work:
        if args.keep_work.exists():
            shutil.rmtree(args.keep_work)
        wd = args.keep_work
        wd.mkdir(parents=True)
        panel_dir = wd / "panels"
        panel_dir.mkdir()
        measurements = run_harness(args.repo, args.before_ref, panel_dir, wd)
        panels = read_panels(panel_dir)
        created = build_boards(args.out, panels)
    else:
        with tempfile.TemporaryDirectory(prefix="lng-preview-") as tmp:
            wd = Path(tmp)
            panel_dir = wd / "panels"
            panel_dir.mkdir()
            measurements = run_harness(args.repo, args.before_ref, panel_dir, wd)
            panels = read_panels(panel_dir)
            created = build_boards(args.out, panels)
    print(measurements)
    for path, w, h in created:
        print(f"wrote {path.relative_to(args.repo) if path.is_relative_to(args.repo) else path}: {w}x{h}, {path.stat().st_size} bytes")


def build_boards(out: Path, panels):
    created = []

    def board(name, title, subtitle, rows):
        path = out / name
        w, h = render_board(path, title, subtitle, rows, panels)
        created.append((path, w, h))

    board(
        "refraction-off-vs-on-v9.png",
        "LNG V9 - REFRACTION OFF VS ON",
        "OFFLINE PREVIEW - SYNTHETIC STRIPE - 150% DPI - 2X2 SUPERSAMPLING - SYNTHETIC GLYPHS",
        [
            (
                "DARK SYNTHETIC STRIPE",
                [
                    ("REFRACTION OFF (LIVE FALLBACK)", panels["v9_off_dark"]),
                    ("REFRACTION ON (FRESH BACKDROP)", panels["v9_on_dark"]),
                ],
            ),
            (
                "LIGHT SYNTHETIC STRIPE",
                [
                    ("REFRACTION OFF (LIVE FALLBACK)", panels["v9_off_light"]),
                    ("REFRACTION ON (FRESH BACKDROP)", panels["v9_on_light"]),
                ],
            ),
        ],
    )
    board(
        "refraction-v81-vs-v9-dark.png",
        "LNG - V8.1 VS V9 GLASS - DARK SYNTHETIC STRIPE",
        "OFFLINE PREVIEW - REFRACTION ON - 150% DPI - 2X2 SUPERSAMPLING - SYNTHETIC GLYPHS",
        [
            (
                None,
                [
                    ("V8.1 GLASS (MAIN)", panels["v81_on_dark"]),
                    ("V9 GLASS (CURRENT)", panels["v9_on_dark"]),
                ],
            )
        ],
    )
    board(
        "refraction-v81-vs-v9-light.png",
        "LNG - V8.1 VS V9 GLASS - LIGHT SYNTHETIC STRIPE",
        "OFFLINE PREVIEW - REFRACTION ON - 150% DPI - 2X2 SUPERSAMPLING - SYNTHETIC GLYPHS",
        [
            (
                None,
                [
                    ("V8.1 GLASS (MAIN)", panels["v81_on_light"]),
                    ("V9 GLASS (CURRENT)", panels["v9_on_light"]),
                ],
            )
        ],
    )

    dpi_specs = [
        (96, "dpi_96", "100% DPI - 64 PX HIGH"),
        (120, "dpi_120", "125% DPI - 80 PX HIGH"),
        (144, "dpi_144", "150% DPI - 96 PX HIGH"),
        (192, "dpi_192", "200% DPI - 128 PX HIGH"),
    ]
    native_cells = []
    crop_cells = []
    for dpi, key, caption in dpi_specs:
        panel = panels[key]
        native_cells.append((caption, panel))
        crop = crop_left_bevel(panel, dpi)
        crop_cells.append((f"{caption.split(' - ')[0]} - 4X CROP", crop))
    board(
        "dpi-edges-v9.png",
        "LNG V9 - DPI EDGE AND ANTIALIASING",
        "OFFLINE PREVIEW - DARK SYNTHETIC STRIPE - 2X2 SUPERSAMPLING - CROPS 4X NEAREST NEIGHBOR",
        [
            (None, native_cells),
            ("4X MAGNIFIED CROPS - LEFT ENDPOINT AND BEVEL", crop_cells),
        ],
    )
    board(
        "fallback-after-ttl.png",
        "LNG V9 - BACKDROP TTL FALLBACK",
        "OFFLINE PREVIEW - 150% DPI - TTL 480 MS - EXPIRED FALLBACK IS BYTE-IDENTICAL TO LIVE MATERIAL",
        [
            (
                "CAPTURED BACKGROUND (SYNTHETIC STRIPE)",
                [
                    ("FRESH FRAME - AGE 0", panels["fresh_same"]),
                    ("TTL EXPIRED - LIVE FALLBACK", panels["fallback_same"]),
                ],
            ),
            (
                "BACKGROUND CHANGED AFTER CAPTURE (CHECKERBOARD)",
                [
                    ("STALE FRAME OVER NEW BACKGROUND", panels["stale_changed"]),
                    ("TTL EXPIRED - CLEAN LIVE FALLBACK", panels["fallback_changed"]),
                ],
            ),
        ],
    )
    return created


if __name__ == "__main__":
    main()
