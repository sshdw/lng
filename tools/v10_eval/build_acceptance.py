#!/usr/bin/env python3
"""Build the public LNG v10 acceptance regression TSV.

The acceptance table is intentionally authored as explicit metadata rows
(not generated from engine lexicon or allowlists) and is consumed by
crates/lng-core/tests/v10_acceptance.rs through the public lng-core API.

Columns (UTF-8 TSV, header line starts with '#'):

  id              unique row id
  category        semantic group used in failure summaries
  dir             ToRu (active EN layout, target RU) or ToEn (active RU, target EN)
  token           typed token at caret (no surrounding whitespace/quotes)
  context_before  text before the token (may be empty)
  context_after   text after the token (may be empty)
  expected        literal expected token, '@unchanged', or alternatives separated
                  by '|' (e.g. 'прмвет|@unchanged'); '@unchanged' means the token
                  must be returned unchanged / correction returns None
  flags           comma-separated metadata tags
  session_group   'fresh' for independent rows, or a group id whose Session prior
                  is shared across consecutive rows (sequential rapid typing)

Run from repo root:
  python3 tools/v10_eval/build_acceptance.py
"""
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
OUT = REPO_ROOT / "tests" / "v10_acceptance.tsv"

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

rows = []
ids = set()


def row(cat, dir_, token, before, after, expected, flags, group="fresh"):
    rid = f"{cat}-{sum(1 for r in rows if r[0].startswith(cat + '-')) + 1:03d}"
    assert rid not in ids, rid
    ids.add(rid)
    flags = [f for f in flags if f]
    if not any(f in flags for f in ("positive", "negative", "guard", "ambiguous")):
        flags.append("negative" if expected == "@unchanged" else "positive")
    fields = (rid, cat, dir_, token, before, after, expected, ",".join(dict.fromkeys(flags)), group)
    for field in fields:
        assert "\t" not in field and "\n" not in field and "\r" not in field, (rid, field)
    assert dir_ in ("ToRu", "ToEn"), rid
    rows.append(fields)


U = "@unchanged"

# ---------------------------------------------------------------------------
# Required user examples with positive and negative twins
# ---------------------------------------------------------------------------
# рш -> hi (ToEn): English context positive; Russian context and isolated negative.
row("example_rsh_hi", "ToEn", "рш", "She smiled and said ", "", "hi",
    ["required", "positive", "english_context"])
row("example_rsh_hi", "ToEn", "рш", "Say ", "", "hi", ["positive", "english_context", "short_context"])
row("example_rsh_hi", "ToEn", "Рш", "She said ", "", "Hi", ["positive", "case_preserve"])
row("example_rsh_hi", "ToEn", "рш!", "She said ", "", "hi!", ["positive", "trailing_punct"])
row("example_rsh_hi", "ToEn", "рш", "She said, \"", "\"", "hi", ["positive", "quoted"])
row("example_rsh_hi", "ToEn", "рш", "В русском тексте буквы ", "", U,
    ["required", "negative", "russian_context"])
row("example_rsh_hi", "ToEn", "рш", "Он сказал ", " громко", U,
    ["negative", "russian_context"])
row("example_rsh_hi", "ToEn", "рш", "", "", U, ["required", "negative", "isolated"])
row("example_rsh_hi", "ToEn", "рш", "const ", " = 1;", U, ["negative", "code", "identifier"])
row("example_rsh_hi", "ToEn", "рш", "Он написал буквы «", "»", U,
    ["negative", "quoted", "russian_context"])

# cfg -> сап (ToRu): casual Russian greeting positive; technical/config/acronym/code negative.
row("example_cfg_sap", "ToRu", "cfg", "Привет, ", "", "сап",
    ["required", "positive", "casual", "russian_context"])
row("example_cfg_sap", "ToRu", "cfg", "О, ", "", "сап", ["positive", "casual", "russian_context"])
row("example_cfg_sap", "ToRu", "cfg", "Слушай, ", "", "сап", ["positive", "casual", "russian_context"])
row("example_cfg_sap", "ToRu", "cfg!", "Привет, ", "", "сап!", ["positive", "trailing_punct", "casual"])
row("example_cfg_sap", "ToRu", "cfg", "Привет — ", "", "сап", ["positive", "separator", "casual"])
row("example_cfg_sap", "ToRu", "cfg", "Use ", "", U, ["required", "negative", "english_context", "code"])
row("example_cfg_sap", "ToRu", "cfg", "В файле укажи ", "", U,
    ["required", "negative", "russian_context", "config"])
row("example_cfg_sap", "ToRu", "config.cfg", "Открой ", "", U, ["required", "negative", "path", "config"])
row("example_cfg_sap", "ToRu", "CFG", "Привет, ", "", U,
    ["required", "negative", "uppercase", "identifier"])
row("example_cfg_sap", "ToRu", "cfg", "const ", " = 1;", U, ["required", "negative", "code"])
row("example_cfg_sap", "ToRu", "cfg", "Проверь параметр ", "", U,
    ["negative", "russian_context", "config"])
row("example_cfg_sap", "ToRu", "cfgLoader", "Привет, ", "", U, ["negative", "identifier"])
row("example_cfg_sap", "ToRu", "--cfg", "Запусти ", "", U, ["negative", "identifier", "config"])
row("example_cfg_sap", "ToRu", "CFG_PATH", "Привет, ", "", U, ["negative", "identifier", "env"])

# ye -> ну; Ye -> Ну case preserving; English/name/code negatives.
row("example_ye_nu", "ToRu", "ye", "Ладно, ", "", "ну",
    ["required", "positive", "russian_context"])
row("example_ye_nu", "ToRu", "ye", "Он сказал: ", "", "ну", ["positive", "russian_context"])
row("example_ye_nu", "ToRu", "Ye", "Ладно, ", "", "Ну",
    ["required", "positive", "case_preserve", "russian_context"])
row("example_ye_nu", "ToRu", "Ye", "Привет! ", "", "Ну",
    ["positive", "case_preserve", "boundary", "previous_sentence_ru"])
row("example_ye_nu", "ToRu", "ye?", "Ладно, ", "", "ну?", ["positive", "trailing_punct"])
row("example_ye_nu", "ToRu", "ye", "They sell ", "", U,
    ["required", "negative", "english_context"])
row("example_ye_nu", "ToRu", "Ye", "We saw ", " olde", U,
    ["negative", "english_phrase", "english_context"])
row("example_ye_nu", "ToRu", "Ye", "The artist ", " released a new album.", U,
    ["required", "negative", "name", "english_context"])
row("example_ye_nu", "ToRu", "ye", "const ", " = 1;", U, ["negative", "code"])
row("example_ye_nu", "ToRu", "ye", "", "", U, ["negative", "isolated"])
row("example_ye_nu", "ToRu", "YE", "The sign said ", " olde", U,
    ["negative", "uppercase", "english_context"])

# 'n -> эт (ASCII U+0027): Russian context positive; Rock 'n' roll / quotes / code negative.
row("example_apostrophe_n_et", "ToRu", "'n", "Ну ", "", "эт",
    ["required", "positive", "ascii_apostrophe", "russian_context"])
row("example_apostrophe_n_et", "ToRu", "'n", "Слушай, ну ", "", "эт",
    ["positive", "ascii_apostrophe", "russian_context"])
row("example_apostrophe_n_et", "ToRu", "'n", "Это ", "", "эт",
    ["positive", "ascii_apostrophe", "russian_context"])
row("example_apostrophe_n_et", "ToRu", "'n!", "Ну ", "", "эт!",
    ["positive", "ascii_apostrophe", "trailing_punct"])
row("example_apostrophe_n_et", "ToRu", "'n", "Rock ", " roll", U,
    ["required", "negative", "ascii_apostrophe", "english_phrase", "quoted"])
row("example_apostrophe_n_et", "ToRu", "'n", "Он написал «", "»", U,
    ["required", "negative", "ascii_apostrophe", "quoted", "russian_context"])
row("example_apostrophe_n_et", "ToRu", "'n", "const quote = ", ";", U,
    ["required", "negative", "ascii_apostrophe", "code"])
row("example_apostrophe_n_et", "ToRu", "'n", "let s = \"", "\";", U,
    ["negative", "ascii_apostrophe", "code"])
row("example_apostrophe_n_et", "ToRu", "'n", "", "", U,
    ["negative", "ascii_apostrophe", "isolated"])

# [p -> хз (ToRu): casual Russian positive; code / Use / $ negative.
row("example_bracket_p_hz", "ToRu", "[p", "Ну ", "", "хз",
    ["required", "positive", "russian_context", "slang"])
row("example_bracket_p_hz", "ToRu", "[p", "Да ", "", "хз", ["positive", "russian_context", "slang"])
row("example_bracket_p_hz", "ToRu", "[p", "Ну и ", "", "хз", ["positive", "russian_context", "slang"])
row("example_bracket_p_hz", "ToRu", "[p?", "Ну ", "", "хз?", ["positive", "trailing_punct", "slang"])
row("example_bracket_p_hz", "ToRu", "[p", "$ echo ", "", U,
    ["required", "negative", "shell", "code"])
row("example_bracket_p_hz", "ToRu", "[p", "Use ", "", U,
    ["required", "negative", "english_context", "code"])
row("example_bracket_p_hz", "ToRu", "[p", "const a = ", ";", U,
    ["required", "negative", "code"])
row("example_bracket_p_hz", "ToRu", "[p", "Открой https://example.com/", "", U,
    ["negative", "url", "identifier"])
row("example_bracket_p_hz", "ToRu", "[p", "", "", U, ["negative", "isolated", "ambiguous"])

# jr -> ок (ToRu): Russian context positive; Jr name / jr suffix / English / code negative.
row("example_jr_ok", "ToRu", "jr", "Ладно, ", "", "ок",
    ["required", "positive", "russian_context", "slang"])
row("example_jr_ok", "ToRu", "jr", "Он ответил: ", "", "ок", ["positive", "russian_context", "slang"])
row("example_jr_ok", "ToRu", "jr", "Ну ", "", "ок", ["positive", "russian_context", "slang"])
row("example_jr_ok", "ToRu", "jr!", "Ладно, ", "", "ок!", ["positive", "trailing_punct", "slang"])
row("example_jr_ok", "ToRu", "Jr", "John Smith ", "", U,
    ["required", "negative", "name", "english_context"])
row("example_jr_ok", "ToRu", "jr", "Sammy ", " scored", U,
    ["required", "negative", "name", "suffix", "english_context"])
row("example_jr_ok", "ToRu", "jr", "I run ", "", U,
    ["required", "negative", "english_context"])
row("example_jr_ok", "ToRu", "jr", "const ", " = 0;", U, ["negative", "code"])
row("example_jr_ok", "ToRu", "jr_dev", "Ладно, ", "", U, ["negative", "identifier"])
row("example_jr_ok", "ToRu", "john_jr", "I met ", "", U, ["negative", "identifier", "name"])
row("example_jr_ok", "ToRu", "jr", "", "", U, ["negative", "isolated", "ambiguous"])

# ghbdtn -> привет (ToRu): Russian prose positive; code/shell/URL/mixed/English negative.
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "Я хотел сказать ", "", "привет",
    ["required", "positive", "russian_context"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "Он написал ", "", "привет",
    ["positive", "russian_context"])
row("example_ghbdtn_privet", "ToRu", "Ghbdtn", "Он написал ", "", "Привет",
    ["positive", "case_preserve", "russian_context"])
row("example_ghbdtn_privet", "ToRu", "GHBDTN", "Он написал ", "", "ПРИВЕТ",
    ["positive", "uppercase", "russian_context"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn!", "Он сказал ", "", "привет!",
    ["positive", "trailing_punct"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "Он сказал: \"", "\"", "привет",
    ["positive", "quoted", "russian_context"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "Привет! ", "", "привет",
    ["positive", "boundary", "previous_sentence_ru"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "const ", " = null;", U,
    ["required", "negative", "code"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "$ ", " --help", U,
    ["required", "negative", "shell", "command"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "Мы запустили ssh ", " и всё", U,
    ["required", "negative", "shell", "prose_guard", "inline_shell"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "В терминале набери ", " и нажми Enter", U,
    ["negative", "shell", "prose_guard", "inline_shell"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "Открой https://example.com/", " в браузере", U,
    ["required", "negative", "url", "identifier"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn.ru", "Сайт ", "", U,
    ["negative", "url", "domain", "identifier"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn_var", "Я хотел сказать ", "", U,
    ["negative", "identifier"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "The wrong-layout string ", "", U,
    ["negative", "english_context"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "I typed ", " in the terminal", U,
    ["negative", "english_context"])
row("example_ghbdtn_privet", "ToRu", "ghbdtn", "", "", "привет",
    ["required", "positive", "isolated"])

# руддщ -> hello (ToEn): English context positive; Russian context / shell / code / empty negative.
row("example_ruddsh_hello", "ToEn", "руддщ", "She wanted to say ", "", "hello",
    ["required", "positive", "english_context"])
row("example_ruddsh_hello", "ToEn", "руддщ", "I wanted to type ", "", "hello",
    ["positive", "english_context"])
row("example_ruddsh_hello", "ToEn", "Руддщ", "She said ", "", "Hello",
    ["positive", "case_preserve", "english_context"])
row("example_ruddsh_hello", "ToEn", "РУДДЩ", "She said ", "", "HELLO",
    ["positive", "uppercase", "english_context"])
row("example_ruddsh_hello", "ToEn", "руддщ!", "She said ", "", "hello!",
    ["positive", "trailing_punct", "english_context"])
row("example_ruddsh_hello", "ToEn", "руддщ", "В тексте слово ", "", U,
    ["required", "negative", "russian_context"])
row("example_ruddsh_hello", "ToEn", "руддщ", "Он написал ", "", U,
    ["negative", "russian_context"])
row("example_ruddsh_hello", "ToEn", "руддщ", "$ ", " --help", U,
    ["required", "negative", "shell", "code"])
row("example_ruddsh_hello", "ToEn", "руддщ", "", "", "hello",
    ["required", "positive", "isolated"])
row("example_ruddsh_hello", "ToEn", "руддщ", "const ", " = 1;", U,
    ["negative", "code"])
row("example_ruddsh_hello", "ToEn", "руддщ", "Он написал слово «", "»", U,
    ["negative", "quoted", "russian_context"])
row("example_ruddsh_hello", "ToEn", "руддщ", "Открой https://example.com/", " в браузере", U,
    ["negative", "url", "identifier"])

# ghvdtn: typo-aware layout correction of ghbdtn (missing и key b).
row("example_ghvdtn_typo", "ToRu", "ghvdtn", "Я хотел написать ", "", "привет",
    ["required", "positive", "typo", "strong_russian_context"])
row("example_ghvdtn_typo", "ToRu", "ghvdtn", "Он опять набрал ", "", "привет",
    ["required", "positive", "typo", "strong_russian_context"])
row("example_ghvdtn_typo", "ToRu", "Ghvdtn", "Я хотел написать ", "", "Привет",
    ["required", "positive", "typo", "strong_russian_context", "case_preserve"])
row("example_ghvdtn_typo", "ToRu", "ghvdtn!", "Я хотел написать ", "", "привет!",
    ["positive", "typo", "strong_russian_context", "trailing_punct"])
row("example_ghvdtn_typo", "ToRu", "ghvdtn", "О, ", "", "прмвет|" + U,
    ["ambiguous", "guard", "typo", "weak_context", "no_typo_hallucination"])
row("example_ghvdtn_typo", "ToRu", "ghvdtn", "", "", "прмвет|" + U,
    ["ambiguous", "guard", "typo", "empty_context", "no_typo_hallucination"])
row("example_ghvdtn_typo", "ToRu", "ghvdtn", "123 ", "", "прмвет|" + U,
    ["ambiguous", "guard", "typo", "neutral_context", "no_typo_hallucination"])
row("example_ghvdtn_typo", "ToRu", "ghvdtn", "I typed ", "", U,
    ["negative", "guard", "typo", "english_context", "no_typo_hallucination"])
row("example_ghvdtn_typo", "ToRu", "ghvdtn", "const ", " = 1;", U,
    ["negative", "guard", "typo", "code"])

# Wrong-layout + typo positives (strong evidence, exact spelling) and same-layout typo negatives.
row("layout_typo_correction", "ToRu", "ghbdtm", "Я хотел написать ", "", "привет",
    ["positive", "typo", "adjacent_substitution", "strong_russian_context"])
row("layout_typo_correction", "ToRu", "ghbdnt", "Я хотел написать ", "", "привет",
    ["positive", "typo", "transposition", "strong_russian_context"])
row("layout_typo_correction", "ToRu", "ghbdttn", "Я хотел написать ", "", "привет",
    ["positive", "typo", "extra_letter", "strong_russian_context"])
row("layout_typo_correction", "ToRu", "ghbtn", "Я хотел написать ", "", "привет",
    ["positive", "typo", "omission", "strong_russian_context"])
row("layout_typo_correction", "ToRu", "ghbdn", "Я хотел написать ", "", "привет",
    ["positive", "typo", "omission", "strong_russian_context"])
row("layout_typo_correction", "ToRu", "ghbdtnn", "Он написал ", "", "привет",
    ["positive", "typo", "extra_letter", "strong_russian_context"])
row("layout_typo_correction", "ToRu", "Ghbdtm", "Я хотел написать ", "", "Привет",
    ["positive", "typo", "adjacent_substitution", "strong_russian_context", "case_preserve"])
row("layout_typo_correction", "ToRu", "ghbdtm", "Он сказал: \"", "\"", "привет",
    ["positive", "typo", "quoted", "strong_russian_context"])
row("layout_typo_correction", "ToRu", "ghbdtm", "I typed ", "", U,
    ["negative", "guard", "typo", "english_context"])
row("layout_typo_correction", "ToRu", "ghbdtm", "const ", " = 1;", U,
    ["negative", "guard", "typo", "code"])
# ToEn typo targets: intended English word typed on RU layout with one typo.
row("layout_typo_correction", "ToEn", "рудщ", "She said ", "", "hello",
    ["positive", "typo", "omission", "strong_english_context"])
row("layout_typo_correction", "ToEn", "ерфлы", "She said ", "", "thanks",
    ["positive", "typo", "omission", "strong_english_context"])
row("layout_typo_correction", "ToEn", "ерфтлы", "She said ", "", "thanks",
    ["positive", "exact_layout", "strong_english_context"])

row("same_layout_typo_negative", "ToEn", "превет", "Я хотел написать ", "", U,
    ["negative", "typo", "same_layout_typo", "russian_context"])
row("same_layout_typo_negative", "ToEn", "привееет", "Я хотел написать ", "", U,
    ["negative", "elongation", "same_layout_typo", "russian_context"])
row("same_layout_typo_negative", "ToEn", "приветт", "Он сказал ", "", U,
    ["negative", "typo", "same_layout_typo", "russian_context"])
row("same_layout_typo_negative", "ToEn", "пиривет", "Он сказал ", "", U,
    ["negative", "typo", "same_layout_typo", "russian_context"])
row("same_layout_typo_negative", "ToRu", "teh", "I saw ", "", U,
    ["negative", "typo", "same_layout_typo", "english_context"])
row("same_layout_typo_negative", "ToRu", "recieve", "I will ", "", U,
    ["negative", "typo", "same_layout_typo", "english_context"])
row("same_layout_typo_negative", "ToRu", "hahaha", "She wrote ", "", U,
    ["negative", "elongation", "slang", "english_context"])
row("same_layout_typo_negative", "ToRu", "yessss", "He said ", "", U,
    ["negative", "elongation", "english_context"])
row("same_layout_typo_negative", "ToRu", "broooo", "My friend said ", "", U,
    ["negative", "elongation", "slang", "english_context"])

# Names / slang / elongation negatives in the token's own language.
row("name_slang_elongation_negative", "ToEn", "Джон", "Вчера ", " пришёл", U,
    ["negative", "name", "russian_context"])
row("name_slang_elongation_negative", "ToEn", "Иван", "Вчера ", " звонил", U,
    ["negative", "name", "russian_context"])
row("name_slang_elongation_negative", "ToRu", "John", "Вчера ", " написал", U,
    ["negative", "name", "loanword", "russian_context"])
row("name_slang_elongation_negative", "ToRu", "Apple", "Вчера ", " показала", U,
    ["negative", "brand", "loanword", "russian_context"])
row("name_slang_elongation_negative", "ToEn", "кринж", "Это ", " какой-то", U,
    ["negative", "slang", "russian_context"])
row("name_slang_elongation_negative", "ToEn", "лол", "Ну ты ", " выдал", U,
    ["negative", "slang", "russian_context"])
row("name_slang_elongation_negative", "ToEn", "го", "Ну что, ", " в игру?", U,
    ["negative", "slang", "russian_context"])
row("name_slang_elongation_negative", "ToEn", "имба", "Это ", " просто", U,
    ["negative", "slang", "russian_context"])
row("name_slang_elongation_negative", "ToEn", "краш", "Мой ", " пишет", U,
    ["negative", "slang", "russian_context"])
row("name_slang_elongation_negative", "ToEn", "рофл", "Ну ты ", " выдал", U,
    ["negative", "slang", "russian_context"])
row("name_slang_elongation_negative", "ToRu", "yeet", "He will ", " it", U,
    ["negative", "slang", "english_context"])

# ---------------------------------------------------------------------------
# Quotes / punctuation / separators / suffixes / identifiers
# ---------------------------------------------------------------------------
row("punctuation_quotes_separators", "ToRu", "ghbdtn!", "Он крикнул ", "", "привет!",
    ["positive", "trailing_punct", "exclamation"])
row("punctuation_quotes_separators", "ToRu", "ghbdtn,", "Он сказал ", "", "привет,",
    ["positive", "trailing_punct", "comma"])
row("punctuation_quotes_separators", "ToRu", "ghbdtn?", "Он спросил ", "", "привет?",
    ["positive", "trailing_punct", "question"])
row("punctuation_quotes_separators", "ToRu", "ghbdtn", "Он сказал: \"", "\"", "привет",
    ["positive", "quoted", "double_quotes"])
row("punctuation_quotes_separators", "ToRu", "ghbdtn", "Он написал «", "»", "привет",
    ["positive", "quoted", "guillemets"])
row("punctuation_quotes_separators", "ToRu", "ghbdtn", "Он произнёс: '", "'", "привет",
    ["positive", "quoted", "single_quotes"])
row("punctuation_quotes_separators", "ToRu", "ghbdtn", "Он сказал (", ")", "привет",
    ["positive", "bracketed"])
row("punctuation_quotes_separators", "ToEn", "руддщ!", "She said ", "", "hello!",
    ["positive", "trailing_punct", "exclamation"])
row("punctuation_quotes_separators", "ToEn", "руддщ,", "She said ", "", "hello,",
    ["positive", "trailing_punct", "comma"])
row("punctuation_quotes_separators", "ToEn", "руддщ", "She wrote \"", "\"", "hello",
    ["positive", "quoted", "double_quotes"])
row("punctuation_quotes_separators", "ToEn", "руддщ", "She wrote «", "»", "hello",
    ["positive", "quoted", "guillemets"])
row("punctuation_quotes_separators", "ToRu", "ye", "Ладно — ", "", "ну",
    ["positive", "separator", "emdash"])
row("punctuation_quotes_separators", "ToRu", "cfg", "Привет... ", "", "сап",
    ["positive", "separator", "ellipsis", "casual"])

row("suffix_identifier_guard", "ToRu", "ghbdtn2", "Он сказал ", "", U,
    ["negative", "suffix", "identifier"])
row("suffix_identifier_guard", "ToRu", "cfg1", "Привет, ", "", U,
    ["negative", "suffix", "identifier"])
row("suffix_identifier_guard", "ToRu", "ghbdtn_test", "Я хотел сказать ", "", U,
    ["negative", "identifier", "underscore"])
row("suffix_identifier_guard", "ToRu", "ghbdtn-test", "Я хотел сказать ", "", U,
    ["negative", "identifier", "hyphen"])
row("suffix_identifier_guard", "ToRu", "ghbdtn.ru", "Сайт ", "", U,
    ["negative", "url", "domain"])
row("suffix_identifier_guard", "ToRu", "src/ghbdtn.rs", "Открой ", "", U,
    ["negative", "path", "identifier"])
row("suffix_identifier_guard", "ToRu", "ghbdtn@example.com", "Напиши ", "", U,
    ["negative", "email", "identifier"])
row("suffix_identifier_guard", "ToRu", "sk-ghbdtn123", "Ключ ", "", U,
    ["negative", "secret", "identifier"])
row("suffix_identifier_guard", "ToRu", "AKIA-GHBDTN-EXAMPLE", "Ключ ", "", U,
    ["negative", "secret", "identifier"])
row("suffix_identifier_guard", "ToRu", "cfg=1", "Формула ", "", U,
    ["negative", "formula", "identifier"])
row("suffix_identifier_guard", "ToRu", "E=mc2", "Формула ", "", U,
    ["negative", "formula"])
row("suffix_identifier_guard", "ToEn", "руддщ_тест", "const ", " = 1;", U,
    ["negative", "identifier", "code"])

# ---------------------------------------------------------------------------
# Mixed-language sentence token-level context (expected context untouched)
# ---------------------------------------------------------------------------
row("mixed_language", "ToRu", "push", "я сегодня ", " сделал", U,
    ["negative", "mixed_language", "english_loanword", "russian_context"])
row("mixed_language", "ToRu", "deploy", "Мы обсудили ", " перед релизом", U,
    ["negative", "mixed_language", "english_loanword", "russian_context"])
row("mixed_language", "ToRu", "Docker", "Мы используем ", " для сборки", U,
    ["negative", "mixed_language", "brand", "loanword", "russian_context"])
row("mixed_language", "ToRu", "Kubernetes", "Мы используем Docker и ", " в проде", U,
    ["negative", "mixed_language", "brand", "loanword", "russian_context"])
row("mixed_language", "ToRu", "API", "Проверь ", " перед релизом", U,
    ["negative", "mixed_language", "acronym", "russian_context"])
row("mixed_language", "ToRu", "pull", "Он открыл ", " request вчера", U,
    ["negative", "mixed_language", "english_loanword", "russian_context"])
row("mixed_language", "ToRu", "request", "Он открыл pull ", " вчера", U,
    ["negative", "mixed_language", "english_loanword", "russian_context"])
row("mixed_language", "ToRu", "review", "Я жду ", " от коллеги", U,
    ["negative", "mixed_language", "english_loanword", "russian_context"])
row("mixed_language", "ToRu", "fix", "Он запушил ", " в ветку", U,
    ["negative", "mixed_language", "english_loanword", "russian_context"])
row("mixed_language", "ToRu", "bug", "Нашёл ", " в проде", U,
    ["negative", "mixed_language", "english_loanword", "russian_context"])
row("mixed_language", "ToRu", "commit", "Сделай ", " и пуш", U,
    ["negative", "mixed_language", "english_loanword", "russian_context"])
row("mixed_language", "ToRu", "ghbdtn", "я сегодня push сделал и ", " коллеге", "привет",
    ["positive", "mixed_language", "russian_target", "russian_context"])
row("mixed_language", "ToRu", "cltkfk", "я сегодня push ", " и всё", "сделал",
    ["positive", "mixed_language", "russian_target", "russian_context"])
row("mixed_language", "ToEn", "вуздщн", "I will ", " tomorrow", "deploy",
    ["positive", "mixed_language", "english_target", "english_context"])
row("mixed_language", "ToEn", "лгиуктуеуы", "We use Docker and ", " in production", "kubernetes",
    ["positive", "mixed_language", "english_target", "english_context"])
row("mixed_language", "ToEn", "привет", "I said ", " to him", U,
    ["negative", "mixed_language", "russian_word", "english_context"])

# ---------------------------------------------------------------------------
# Contemporary slang / profanity / abbreviations, positive + negative twins
# ---------------------------------------------------------------------------
# Russian slang abbreviations typed on EN layout (ToRu).
row("slang_abbrev", "ToRu", "xl", "Ну ", "", "чд",
    ["positive", "slang", "abbreviation", "russian_context"])
row("slang_abbrev", "ToRu", "cgc", "Ну ", "", "спс",
    ["required", "positive", "slang", "abbreviation", "russian_context"])
row("slang_abbrev", "ToRu", "cgc!", "Спасибо ", "", "спс!",
    ["positive", "slang", "abbreviation", "trailing_punct"])
row("slang_abbrev", "ToRu", "g;", "Ну ", "", "пж",
    ["positive", "slang", "abbreviation", "russian_context"])
row("slang_abbrev", "ToRu", ",k", "Ну ", "", "бл",
    ["positive", "slang", "profanity", "russian_context"])
row("slang_abbrev", "ToRu", "v,", "Ну ", "", "мб",
    ["positive", "slang", "abbreviation", "russian_context"])
row("slang_abbrev", "ToRu", "of", "Ну ", "", "ща",
    ["positive", "slang", "abbreviation", "russian_context", "ambiguous"])
row("slang_abbrev", "ToRu", ",kz", "Да ", "", "бля",
    ["positive", "slang", "profanity", "russian_context"])
row("slang_abbrev", "ToRu", "gbpltw", "Ну это ", "", "пиздец",
    ["positive", "slang", "profanity", "russian_context"])
row("slang_abbrev", "ToRu", "[eqyz", "Ну ", "", "хуйня",
    ["positive", "slang", "profanity", "russian_context"])
# Valid Russian slang in Russian context (ToEn) must stay unchanged.
for tok, ctx in [
    ("хз", "Ну "), ("чд", "Ну "), ("спс", "Ну "), ("пж", "Ну "),
    ("бл", "Ну "), ("мб", "Ну "), ("ок", "Ну "), ("ща", "Ну "),
    ("эт", "Ну "), ("сап", "Привет, "), ("бля", "Да "), ("пиздец", "Это "),
    ("хуйня", "Ну "), ("кринж", "Это "), ("краш", "Мой "), ("вайб", "Какой "),
    ("рофл", "Ну ты "), ("имба", "Это "), ("го", "Ну что, "), ("лол", "Ну ты "),
]:
    row("slang_abbrev", "ToEn", tok, ctx, "", U,
        ["negative", "slang", "valid_russian_slang", "russian_context"])
# Ambiguous English twins for punctuation-key tokens.
row("slang_abbrev", "ToRu", "of", "One ", " the best", U,
    ["required", "negative", "english_context", "ambiguous", "english_function_word"])
row("slang_abbrev", "ToRu", "xl", "Buy size ", " shirt", U,
    ["negative", "english_context", "abbreviation", "ambiguous"])
row("slang_abbrev", "ToRu", "g;", "for (", ")", U,
    ["negative", "code", "ambiguous"])
row("slang_abbrev", "ToRu", "v,", "foo(", ");", U,
    ["negative", "code", "ambiguous"])
row("slang_abbrev", "ToRu", ",k", "Use ", "", U,
    ["negative", "english_context", "code", "ambiguous"])

# English slang typed on RU layout (ToEn) targets and valid English negatives (ToRu).
for word, ru_token, before in [
    ("hi", "рш", "She said "), ("lol", "дщд", "He laughed and said "),
    ("wtf", "цеа", "He yelled "), ("idk", "швл", "She shrugged: "),
    ("ngl", "тпд", "Honestly, "), ("fr", "ак", "He nodded: "),
    ("bruh", "икгр", "He sighed "), ("gg", "пп", "She wrote "),
    ("afk", "фал", "He is "),
]:
    row("slang_english", "ToEn", ru_token, before, "", word,
        ["positive", "slang", "english_target", "english_context"])
for word, ctx in [
    ("hi", "She said "), ("lol", "He laughed and said "), ("wtf", "He yelled "),
    ("idk", "She shrugged: "), ("ngl", "Honestly, "), ("fr", "He nodded: "),
    ("bruh", "He sighed "), ("gg", "She wrote "), ("afk", "He is "),
    ("based", "That take is "), ("cringe", "That video is "), ("vibe", "Nice "),
    ("rizz", "He has "), ("sigma", "He is a "), ("sus", "That looks "),
    ("cap", "No "), ("bet", "Alright, "), ("lowkey", "I "), ("highkey", "That is "),
    ("yeet", "He will "),
]:
    row("slang_english", "ToRu", word, ctx, "", U,
        ["negative", "slang", "valid_english_slang", "english_context"])
# Russian-layout English slang tokens in Russian context are negatives (ambiguous/no English evidence).
for ru_token, before in [("дщд", "Он сказал "), ("цеа", "Он крикнул "), ("швл", "Он пожал плечами ")]:
    row("slang_english", "ToEn", ru_token, before, "", U,
        ["negative", "slang", "russian_context", "ambiguous"])

# ---------------------------------------------------------------------------
# Code / config / URL / path / email / secret / identifier / formula guards
# ---------------------------------------------------------------------------
for tok, before, after, flags in [
    ("ghbdtn", "function ", "() {}", ["code", "function"]),
    ("ghbdtn", "git ", " --help", ["code", "command"]),
    ("ghbdtn", "export const ", " = 1;", ["code", "declaration"]),
    ("ghbdtn", "ssh ", "@host", ["shell", "command", "inline_shell"]),
    ("ghbdtn", "sudo ", " install", ["shell", "command"]),
    ("ghbdtn", "echo ", " > file", ["shell", "command"]),
    ("ghbdtn", "{\"key\": \"", "\"}", ["code", "json"]),
    ("ghbdtn", "def ", "(x):", ["code", "python"]),
    ("ghbdtn", "import ", " from module", ["code", "python"]),
    ("cfg", "docker run --", " /app", ["config", "command"]),
    ("ghbdtn", "SELECT * FROM ", ";", ["code", "sql"]),
]:
    row("guards_code_config", "ToRu", tok, before, after, U,
        ["negative", "guard"] + flags)
row("guards_code_config", "ToEn", "руддщ", "const ", " = 1;", U,
    ["negative", "guard", "code"])
row("guards_code_config", "ToEn", "дщд", "print(\"", "\")", U,
    ["negative", "guard", "code"])
row("guards_code_config", "ToEn", "руддщ", "api_key=", ";", U,
    ["negative", "guard", "config", "secret"])
row("guards_code_config", "ToRu", "ghbdtn", "token=", ";", U,
    ["negative", "guard", "config", "secret"])

for tok, before, after, d, flags in [
    ("ghbdtn", "https://example.com/", "", "ToRu", ["url"]),
    ("example.com/ghbdtn", "Открой ", "", "ToRu", ["url"]),
    ("C:\\Users\\ghbdtn\\file.txt", "Открой ", "", "ToRu", ["path", "windows"]),
    ("/home/ghbdtn/.ssh/id_rsa", "Файл ", "", "ToRu", ["path", "unix"]),
    ("user@example.com", "Напиши ", "", "ToRu", ["email"]),
    ("ghbdtn@example.com", "Напиши ", "", "ToRu", ["email"]),
    ("www.ghbdtn.com", "Сайт ", "", "ToRu", ["url", "domain"]),
    ("руддщ", "https://example.com/", "", "ToEn", ["url"]),
    ("руддщ", "C:\\Users\\", "\\file.txt", "ToEn", ["path", "windows"]),
    ("руддщ@example.com", "Напиши ", "", "ToEn", ["email"]),
    ("example.com/руддщ", "Открой ", "", "ToEn", ["url"]),
]:
    row("guards_url_path_email", d, tok, before, after, U,
        ["negative", "guard"] + flags)

for tok, before, after, d, flags in [
    ("sk-proj-AbCdEf123456", "Ключ: ", "", "ToRu", ["secret", "api_key"]),
    ("ghp_1234567890abcdefghijklmnopqrstuvwxyz", "Токен ", "", "ToRu", ["secret", "token"]),
    ("AKIAIOSFODNN7EXAMPLE", "AWS ключ ", "", "ToRu", ["secret", "aws"]),
    ("password=ghbdtn", "config ", "", "ToRu", ["secret", "config"]),
    ("ghbdtn", "api_key=", ";", "ToRu", ["secret", "config"]),
    ("ghbdtn+1", "Формула ", "", "ToRu", ["formula"]),
    ("ghbdtn^2", "Формула ", "", "ToRu", ["formula"]),
    ("x=ghbdtn", "Код ", "", "ToRu", ["formula", "code"]),
    ("руддщ", "password=", ";", "ToEn", ["secret", "config"]),
]:
    row("guards_secret_formula", d, tok, before, after, U,
        ["negative", "guard"] + flags)

# ---------------------------------------------------------------------------
# Boundary + rapid continuation / sequential Session groups
# ---------------------------------------------------------------------------
row("boundary_behavior", "ToEn", "рш", "I went home. Он сказал ", " громко", U,
    ["negative", "boundary", "russian_context", "sentence_reset"])
row("boundary_behavior", "ToRu", "ghbdtn", "Он ушёл. ", " домой", "привет",
    ["positive", "boundary", "previous_sentence_ru"])
row("boundary_behavior", "ToRu", "ghbdtn", "I went home. ", " again", U,
    ["negative", "boundary", "english_context", "sentence_reset"])

# Sequential group: Russian prior established by a correct first row, then
# isolated/short tokens use the persistent Session prior.
row("rapid_continuation", "ToRu", "ghbdtn", "Я хотел сказать ", "", "привет",
    ["positive", "russian_context", "sequence_start"], group="seq_ru")
row("rapid_continuation", "ToRu", "rfr", "ghbdtn ", "", "как",
    ["positive", "russian_context", "sequential"], group="seq_ru")
row("rapid_continuation", "ToRu", "ltkf", "ghbdtn rfr ", "", "дела",
    ["positive", "russian_context", "sequential"], group="seq_ru")
row("rapid_continuation", "ToRu", "jr", "", "", "ок",
    ["positive", "rapid_continuation", "session_prior_ru", "slang"], group="seq_ru")

# Sequential group: English prior, then isolated short ToEn tokens.
row("rapid_continuation", "ToRu", "hello", "He said ", "", U,
    ["negative", "english_valid", "sequence_start"], group="seq_en")
row("rapid_continuation", "ToEn", "рш", "hello ", "", "hi",
    ["positive", "rapid_continuation", "session_prior_en"], group="seq_en")
row("rapid_continuation", "ToEn", "дщд", "hi ", "", "lol",
    ["positive", "rapid_continuation", "session_prior_en", "slang"], group="seq_en")

# Sequential rapid typing of consecutive wrong-layout words in one phrase,
# using the observed corrected word in the next context.
row("rapid_continuation", "ToRu", "ghbdtn", "Он сказал: ", "", "привет",
    ["positive", "sequence_start"], group="seq_phrase")
row("rapid_continuation", "ToRu", "rfr", "Он сказал: привет ", "", "как",
    ["positive", "sequential"], group="seq_phrase")
row("rapid_continuation", "ToRu", "ltkf", "Он сказал: привет как ", "", "дела",
    ["positive", "sequential"], group="seq_phrase")

# Caret-truncated tokens: partial prefixes must not be completed/rewritten.
row("caret_truncated", "ToRu", "ghbdt", "Я хотел написать ", "", U,
    ["negative", "guard", "caret_truncated", "partial_prefix"])
row("caret_truncated", "ToEn", "рудд", "She wanted to say ", "", U,
    ["negative", "guard", "caret_truncated", "partial_prefix"])


# Rows observed failing on baseline v9.0.1 (commit 768e670). This metadata only
# labels failures for triage; it never exempts a row from the acceptance test.
BASELINE_V9_MISSES = set("""
example_rsh_hi-009
example_cfg_sap-001
example_cfg_sap-002
example_cfg_sap-003
example_cfg_sap-004
example_cfg_sap-005
example_ye_nu-004
example_apostrophe_n_et-001
example_apostrophe_n_et-002
example_apostrophe_n_et-003
example_apostrophe_n_et-004
example_bracket_p_hz-001
example_bracket_p_hz-002
example_bracket_p_hz-003
example_bracket_p_hz-004
example_ghbdtn_privet-010
example_ghbdtn_privet-011
example_ghbdtn_privet-012
example_ghbdtn_privet-015
example_ghbdtn_privet-016
example_ruddsh_hello-010
example_ghvdtn_typo-001
example_ghvdtn_typo-002
example_ghvdtn_typo-003
example_ghvdtn_typo-004
layout_typo_correction-001
layout_typo_correction-002
layout_typo_correction-003
layout_typo_correction-004
layout_typo_correction-005
layout_typo_correction-006
layout_typo_correction-007
layout_typo_correction-008
layout_typo_correction-011
layout_typo_correction-012
punctuation_quotes_separators-013
slang_abbrev-001
slang_abbrev-004
slang_abbrev-005
slang_english-006
guards_code_config-004
guards_code_config-007
guards_code_config-011
guards_code_config-012
guards_code_config-013
guards_code_config-014
guards_code_config-015
guards_url_path_email-001
guards_url_path_email-008
guards_url_path_email-009
guards_secret_formula-005
guards_secret_formula-009
boundary_behavior-003
rapid_continuation-004
caret_truncated-001
caret_truncated-002
""".split())

# Validate ASCII apostrophe requirement and basic mapping sanity for a few rows.
for fields in rows:
    rid, cat, dir_, token, before, after, expected, flags, group = fields
    if "ascii_apostrophe" in flags:
        assert "'" in token and "\u2019" not in token, rid

OUT.parent.mkdir(parents=True, exist_ok=True)
header = "# id\tcategory\tdir\ttoken\tcontext_before\tcontext_after\texpected\tflags\tsession_group"
with OUT.open("w", encoding="utf-8", newline="\n") as f:
    f.write(header + "\n")
    for fields in rows:
        fields = list(fields)
        if fields[0] in BASELINE_V9_MISSES:
            flags = fields[7].split(",")
            if "baseline_v9_known_miss" not in flags:
                flags.append("baseline_v9_known_miss")
            fields[7] = ",".join(flags)
        f.write("\t".join(fields) + "\n")
print(f"wrote {len(rows)} rows -> {OUT}")
