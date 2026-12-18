#!/usr/bin/env python3
"""Build compact LNG v9 language tables from Tatoeba train sentences + slang lists.

Outputs to --out:
  en.lex, ru.lex   sorted 64-bit hash -> quantized word log10 probability
  en.tri, ru.tri   quantized smoothed character-trigram conditional log10 probabilities
  build_stats.txt  human-readable summary and source hashes

Only training sentences (sentence id % 10 < 8) are used. Dev (mod 10 == 8) and
sealed (mod 10 == 9) sentences never enter these tables.
"""
import argparse
import hashlib
import math
import re
import struct
import sys
from collections import Counter
from pathlib import Path

EN_ALPHA = "abcdefghijklmnopqrstuvwxyz"
RU_ALPHA = "абвгдежзийклмнопрстуфхцчшщъыьэюяё"
EN_WORD = re.compile(r"[A-Za-z]+(?:'[A-Za-z]+)?")
RU_WORD = re.compile(r"[А-Яа-яЁё]+")

FNV_OFFSET = 14695981039346656037
FNV_PRIME = 1099511628211
MASK64 = (1 << 64) - 1

LEX_LOGP_MIN = -8.0
LEX_LOGP_SPAN = 8.0
TRI_LOGP_MIN = -5.0


def fnv1a64(text):
    h = FNV_OFFSET
    for b in text.encode("utf-8"):
        h ^= b
        h = (h * FNV_PRIME) & MASK64
    return h


def load_slang(path, allowed):
    out = {}
    if not path.exists():
        return out
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        starred = line.endswith("*")
        word = line[:-1] if starred else line
        word = word.lower()
        if not word or any(ch not in allowed for ch in word):
            continue
        if len(word) > 32:
            continue
        logp = -4.7 if starred else -5.6
        out[word] = max(out.get(word, -99.0), logp)
    return out


def score_u8(logp):
    v = round((logp - LEX_LOGP_MIN) / LEX_LOGP_SPAN * 255.0)
    return max(0, min(255, v))


def write_lex(path, scores):
    items = sorted((fnv1a64(w), w, logp) for w, logp in scores.items())
    seen = {}
    for h, w, _ in items:
        if h in seen and seen[h] != w:
            raise SystemExit(f"hash collision: {w!r} vs {seen[h]!r}")
        seen[h] = w
    with open(path, "wb") as f:
        f.write(b"LXL1")
        f.write(struct.pack("<I", len(items)))
        for h, _, _ in items:
            f.write(struct.pack("<Q", h))
        for _, _, logp in items:
            f.write(struct.pack("<B", score_u8(logp)))
    return len(items)


def build_language(lang, path, alpha, slang_path, out, top_n):
    radix = len(alpha) + 1
    idx = {ch: i + 1 for i, ch in enumerate(alpha)}
    counts = Counter()
    c1 = [0] * radix
    c2 = [0] * (radix * radix)
    c3 = [0] * (radix ** 3)
    word_re = EN_WORD if lang == "eng" else RU_WORD
    sentences = 0
    tokens = 0
    with open(path, "r", encoding="utf-8") as f:
        for line in f:
            parts = line.rstrip("\n").split("\t")
            if len(parts) < 3 or parts[1] != lang:
                continue
            try:
                sid = int(parts[0])
            except ValueError:
                continue
            if sid % 10 >= 8:
                continue
            sentences += 1
            for m in word_re.finditer(parts[2]):
                word = m.group(0).lower()
                if len(word) > 32:
                    continue
                if lang == "eng" and "'" in word:
                    # Keep contractions in the lexicon only (not the letter model).
                    counts[word] += 1
                    tokens += 1
                    continue
                if any(ch not in idx for ch in word):
                    continue
                counts[word] += 1
                tokens += 1
                # Trigrams over [0, 0, letters..., 0]
                prev2, prev1 = 0, 0
                r = radix
                r2 = r * r
                for ch in word:
                    cur = idx[ch]
                    c3[(prev2 * r + prev1) * r + cur] += 1
                    c2[prev1 * r + cur] += 1
                    c1[cur] += 1
                    prev2, prev1 = prev1, cur
                c3[(prev2 * r + prev1) * r + 0] += 1
                c2[prev1 * r + 0] += 1
                c1[0] += 1
    print(f"{lang}: train sentences={sentences} tokens={tokens} types={len(counts)}", file=sys.stderr)

    # Lexicon: top corpus words plus slang.
    ranked = counts.most_common(top_n)
    lex = {}
    for word, count in ranked:
        logp = math.log10((count + 0.5) / (tokens + 1.0))
        lex[word] = logp
    slang = load_slang(slang_path, set(alpha) | {"'"})
    added = 0
    for word, logp in slang.items():
        if word not in lex:
            lex[word] = logp
            added += 1
    nlex = write_lex(out / f"{'en' if lang == 'eng' else 'ru'}.lex", lex)

    # Smoothed trigram conditional probabilities.
    r = radix
    r2 = r * r
    total1 = sum(c1)
    uni = [(c + 1.0) / (total1 + r) for c in c1]
    # Bigram sums by previous char.
    c2sum = [0] * r
    for b in range(r):
        c2sum[b] = sum(c2[b * r:(b + 1) * r])
    K2 = 3.0
    bi = [0.0] * r2
    for b in range(r):
        pb = uni[b]
        denom = c2sum[b] + K2
        for c in range(r):
            bi[b * r + c] = (c2[b * r + c] + K2 * uni[c]) / denom
    # Trigram context sums by (a, b).
    c3sum = [0] * r2
    for ab in range(r2):
        c3sum[ab] = sum(c3[ab * r:(ab + 1) * r])
    K3 = 4.0
    table = bytearray(r ** 3)
    for a in range(r):
        for b in range(r):
            ab = a * r + b
            denom = c3sum[ab] + K3
            base = ab * r
            for c in range(r):
                p = (c3[base + c] + K3 * bi[b * r + c]) / denom
                lp = math.log10(p)
                q = round((lp - TRI_LOGP_MIN) / (-TRI_LOGP_MIN) * 255.0)
                table[base + c] = max(0, min(255, q))
    tri_path = out / f"{'en' if lang == 'eng' else 'ru'}.tri"
    with open(tri_path, "wb") as f:
        f.write(b"TRI1")
        f.write(struct.pack("<B", radix))
        f.write(table)
    print(f"{lang}: lex entries={nlex} (corpus {len(ranked)} + slang {added}), tri={len(table)} bytes", file=sys.stderr)
    return {
        "sentences": sentences,
        "tokens": tokens,
        "types": len(counts),
        "lex": nlex,
        "corpus_lex": len(ranked),
        "slang_added": added,
        "tri_bytes": len(table),
        "sha": hashlib.sha256(Path(path).read_bytes()).hexdigest(),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--eng", required=True)
    ap.add_argument("--rus", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--top-en", type=int, default=45000)
    ap.add_argument("--top-ru", type=int, default=75000)
    ap.add_argument("--slang-en", default="tools/slang_en.txt")
    ap.add_argument("--slang-ru", default="tools/slang_ru.txt")
    args = ap.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    en = build_language("eng", args.eng, EN_ALPHA, Path(args.slang_en), out, args.top_en)
    ru = build_language("rus", args.rus, RU_ALPHA, Path(args.slang_ru), out, args.top_ru)
    with open(out / "build_stats.txt", "w", encoding="utf-8") as f:
        for k, v in (("en", en), ("ru", ru)):
            f.write(f"{k}: {v}\n")


if __name__ == "__main__":
    main()
