#!/usr/bin/env python3
"""Build development and sealed evaluation datasets from Tatoeba exports.

Inputs (arguments):
  --eng eng_full.tsv  --rus rus_full.tsv (Tatoeba per-language exports)
Outputs go to --out directory:
  eval_dev.tsv, eval_sealed.tsv, lexicon_train_en.txt, lexicon_train_ru.txt

Split rule is deterministic on the Tatoeba sentence id:
  id % 10 in 0..7 -> train (lexicon and n-grams only)
  id % 10 == 8    -> development evaluation
  id % 10 == 9    -> sealed final evaluation (never used for tuning)
"""
import argparse
import re
import sys
from collections import Counter
from pathlib import Path

LATIN = "`qwertyuiop[]asdfghjkl;'zxcvbnm,."
SHIFTED = '~QWERTYUIOP{}ASDFGHJKL:"ZXCVBNM<>'
RUS = "ёйцукенгшщзхъфывапролджэячсмитьбю"
RUS_UP = "ЁЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮ"

EN2RU = {}
RU2EN = {}
for lo, up, rlo, rup in zip(LATIN, SHIFTED, RUS, RUS_UP):
    EN2RU[lo] = rlo
    EN2RU[up] = rup
    RU2EN[rlo] = lo
    RU2EN[rup] = up
EN2RU["?"] = ","
RU2EN[","] = "?"

EN_WORD = re.compile(r"[A-Za-z]+(?:'[A-Za-z]+)?")
RU_WORD = re.compile(r"[А-Яа-яЁё]+(?:-[А-Яа-яЁё]+)?")
TRAILING = ".,!?"
MAX_CONTEXT = 200


def flip(text, table):
    out = []
    for ch in text:
        if ch not in table:
            return None
        out.append(table[ch])
    return "".join(out)


def sentence_words(text, lang):
    """Yield (start, end, word, trailing) for words in a single-line text."""
    pat = EN_WORD if lang == "eng" else RU_WORD
    for m in pat.finditer(text):
        word = m.group(0)
        # hyphenated Russian words are skipped for flipping simplicity
        if "-" in word:
            continue
        if not word.isalpha() and lang == "rus":
            continue
        end = m.end()
        trailing = ""
        if end < len(text) and text[end] in TRAILING:
            trailing = text[end]
            end += 1
        yield m.start(), end, word, trailing


def word_ok(word, lang):
    if lang == "eng":
        return word.replace("'", "").isalpha()
    return word.isalpha()


def case_flags(word, flipped):
    flags = []
    if word.isupper() and len(word) > 1:
        flags.append("caps")
    elif word[0].isupper():
        flags.append("cap")
    if flipped and any(c in ",.;'[]`" for c in flipped):
        flags.append("punctkeys")
    return flags


def clean_text(text):
    return text.replace("\t", " ").replace("\n", " ").replace("\r", " ")


def load_sentences(path, lang):
    rows = []
    with open(path, "r", encoding="utf-8") as f:
        for line in f:
            parts = line.rstrip("\n").split("\t")
            if len(parts) < 3:
                continue
            try:
                sid = int(parts[0])
            except ValueError:
                continue
            if parts[1] != lang:
                continue
            text = clean_text(parts[2])
            rows.append((sid, text))
    return rows


def acceptable(text):
    if len(text) > 240 or "\t" in text:
        return False
    words = text.split()
    if not (3 <= len(words) <= 50):
        return False
    if "http" in text or "www." in text or "@" in text:
        return False
    return True


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--eng", required=True)
    ap.add_argument("--rus", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--target-per-class", type=int, default=20000)
    ap.add_argument("--seq-target", type=int, default=4000)
    args = ap.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)

    en = load_sentences(args.eng, "eng")
    ru = load_sentences(args.rus, "rus")
    print(f"sentences: en={len(en)} ru={len(ru)}", file=sys.stderr)

    train_en = Counter()
    train_ru = Counter()
    train_sentences = 0
    for sid, text in en:
        if sid % 10 < 8:
            train_sentences += 1
            for m in EN_WORD.finditer(text):
                w = m.group(0).lower()
                if w.isalpha() and 1 <= len(w) <= 32:
                    train_en[w] += 1
    for sid, text in ru:
        if sid % 10 < 8:
            train_sentences += 1
            for m in RU_WORD.finditer(text):
                w = m.group(0).lower()
                if w.isalpha() and 1 <= len(w) <= 32:
                    train_ru[w] += 1
    print(f"train sentences={train_sentences} vocab en={len(train_en)} ru={len(train_ru)}", file=sys.stderr)
    with open(out / "lexicon_train_en.txt", "w", encoding="utf-8") as f:
        for w, c in train_en.most_common():
            f.write(f"{w}\t{c}\n")
    with open(out / "lexicon_train_ru.txt", "w", encoding="utf-8") as f:
        for w, c in train_ru.most_common():
            f.write(f"{w}\t{c}\n")

    for split, bucket in (("dev", 8), ("sealed", 9)):
        rows = []
        counts = Counter()

        def emit(category, length, flags, dir_, token, expected, before, after):
            rows.append((split, category, str(length), flags or "none", dir_, token, expected,
                         before[-MAX_CONTEXT:], after[:30]))
            counts[category] += 1

        def gen_valid(sentences, lang, category, dir_):
            n = 0
            for sid, text in sentences:
                if sid % 10 != bucket or not acceptable(text):
                    continue
                for start, end, word, trailing in sentence_words(text, lang):
                    if not word_ok(word, lang):
                        continue
                    token = word + trailing
                    flags = case_flags(word, None)
                    emit(category, len(word), ",".join(flags), dir_, token, token,
                         text[:start], text[end:])
                    n += 1
                    if n >= args.target_per_class:
                        return

        def gen_wrong(sentences, lang, category, dir_, flip_table, upper_ratio=0.0):
            n = 0
            for sid, text in sentences:
                if sid % 10 != bucket or not acceptable(text):
                    continue
                for start, end, word, trailing in sentence_words(text, lang):
                    if not word_ok(word, lang):
                        continue
                    intended = word
                    flipped = flip(word, flip_table)
                    if flipped is None:
                        continue
                    flags = case_flags(word, flipped)
                    token = flipped + trailing
                    emit(category, len(word), ",".join(flags), dir_, token, intended + trailing,
                         text[:start], text[end:])
                    n += 1
                    if n >= args.target_per_class:
                        return

        def gen_sequence(sentences, lang, category, dir_, flip_table):
            n = 0
            for sid, text in sentences:
                if sid % 10 != bucket or not acceptable(text):
                    continue
                toks = list(sentence_words(text, lang))
                if len(toks) < 3:
                    continue
                # flipped prefix used as context, original words are targets
                for idx, (start, end, word, trailing) in enumerate(toks):
                    if not word_ok(word, lang):
                        continue
                    flipped = flip(word, flip_table)
                    if flipped is None:
                        continue
                    # Build context by flipping the words before this one
                    prefix = []
                    pos = 0
                    ok = True
                    for s2, e2, w2, t2 in toks[:idx]:
                        f2 = flip(w2, flip_table)
                        if f2 is None:
                            ok = False
                            break
                        prefix.append(text[pos:s2])
                        prefix.append(f2 + t2)
                        pos = e2
                    if not ok:
                        continue
                    prefix.append(text[pos:start])
                    before = "".join(prefix)
                    emit(category, len(word), "sequence", dir_, flipped + trailing,
                         word + trailing, before, text[end:])
                    n += 1
                    if n >= args.seq_target:
                        return

        gen_valid(en, "eng", "valid_en", "ToRu")
        gen_valid(ru, "rus", "valid_ru", "ToEn")
        gen_wrong(ru, "rus", "wrong_en_to_ru", "ToRu", RU2EN)
        gen_wrong(en, "eng", "wrong_ru_to_en", "ToEn", EN2RU)
        gen_sequence(ru, "rus", "seq_en_to_ru", "ToRu", RU2EN)
        gen_sequence(en, "eng", "seq_ru_to_en", "ToEn", EN2RU)

        path = out / f"eval_{split}.tsv"
        with open(path, "w", encoding="utf-8") as f:
            f.write("# split\tcategory\tlength\tflags\tdir\ttoken\texpected\tcontext_before\tcontext_after\n")
            for r in rows:
                # Defensive: drop records with tabs/newlines
                if any("\t" in x or "\n" in x or "\r" in x for x in r):
                    continue
                f.write("\t".join(r) + "\n")
        print(f"{split}: {len(rows)} rows -> {path} {dict(counts)}", file=sys.stderr)


if __name__ == "__main__":
    main()
