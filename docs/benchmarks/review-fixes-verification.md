# Independent Review Fix Verification — Final Round-3 Hardened Core

Date: 2026-12-19 (UTC). Repository: `lng`, branch `feature/lng-v9-intelligent-correction`, working tree HEAD `d7646d7` plus final round-1 + round-2 + round-3 post-review fixes. Core manifest SHA-256: `7f24eae0f52f365bf8091c192619012a6b376f57af0b61ed52795687f8ef6b4c` (19 files). Clean locked evaluator SHA-256: `dc7be40dac573c006e49c291c47ebf55c8c22437a5e487156749f5bcbdc5fc2c`. Core unit tests: **60 passed, 0 failed**. Temporary Rust probe harness outside the repository calls the unchanged public `lng_core::{correction, correction_context, context::analyze_context, layout::map_core, Session}` APIs; no engine/source/tools/frozen TSV files were modified.

## Summary

**387/389 probes passed; 2 failed.**

- First-round probe set (C1, C2, H1–H4, H6, L1): **152/152 PASS** (the `$5` H2 probe now passes).
- Round-2 probe set (N1, N2, N4, N5, N6): **70/70 PASS**.
- Round-3 R3 probe set: **165/167 PASS**.

| Finding | Probes | Passed | Failed |
|---|---:|---:|---:|
| C1 | 15 | 15 | 0 |
| C2 | 19 | 19 | 0 |
| H1 | 12 | 12 | 0 |
| H2 | 20 | 20 | 0 |
| H3 | 71 | 71 | 0 |
| H4 | 4 | 4 | 0 |
| H6 | 6 | 6 | 0 |
| L1 | 5 | 5 | 0 |
| N1 | 24 | 24 | 0 |
| N2 | 20 | 20 | 0 |
| N4 | 9 | 9 | 0 |
| N5 | 9 | 9 | 0 |
| N6 | 8 | 8 | 0 |
| R3-1 | 51 | 51 | 0 |
| R3-1-variant | 6 | 6 | 0 |
| R3-2 | 88 | 88 | 0 |
| R3-3 | 9 | 7 | 2 |
| R3-4 | 3 | 3 | 0 |
| R3-5 | 10 | 10 | 0 |

**Remaining failures (2; residual inline shell-context probes from round-3 review R3-3):**
- `correction_context("ghbdtn", ToRu, "Мы запустили ssh ", 0.0)` → `привет` (expected `None`).
- `correction_context("ghbdtn", ToRu, "Выполни cat ", 0.0)` → `привет` (expected `None`).
- These are the two inline Russian-prose shell examples listed in the round-3 review; the 7 prompt/REPL variants in Agent B’s R3-3 unit test and all other prompts pass. No benchmark suite contains these contexts; reported as a known residual guard gap (missing correction, not silent corruption on valid words).

**Round-3 verified fixes:**
- R3-1: all 36 wrapper/partial/normalized corruption negatives (`"[jhjij.`, `'[jhjij.`, `[[jhjij`, `[[jhji`, `'gjcnb;tybt`, `"gjcnb;tybt`, `"nf,kbw`, `"gj;fkeqcn`, `[vty`, `[hf,j`, `;yj`, `gjy;bvf.`, `gjv;bvf.`, `hf,,jnf`, `;fyf;jpty`, `((ghbdtn))`, `"'ghbdtn`, `..` in empty and Russian contexts) return `None`; all 15 R3-1 positives preserved; 6 quick extra wrapper/partial bypass variants all `None`.
- R3-2: all 88 lowercase/Title/uppercase Russian abbreviation probes (НДФЛ/РСФСР/СССР/ФЗ/ГК/УК/МГУ/МФЦ variants and 20 more abbreviations in empty/English contexts) return `None`.
- R3-3: all 7 prompt/REPL variants `(venv) user@host:~$ `, `(venv) user@host:~$ ls `, `~/projects$ `, `~/ $ `, `>>> `, `>>> print(`, `λ ` guard `ghbdtn` to `None`; only the 2 inline Russian shell-prose probes fail as noted above.
- R3-4: `$5` English prose `"The price is $5 and "`→`привет`, Russian `"Цена $5 и "`→`привет`, and `// `→`привет` all pass (the previous H2 `$5` probe failure is resolved).
- R3-5: empty-context `Иуде`, `Иуду`, `иуду` return `None`; contextual `"Please make certain your seat иуде"`→`belt`; H4/C1 protections (`аферу.`, `Иуды,`, `geek`, `Мы`, `Ты`, `Не`) remain `None`.
- H5/M1/M3 are Windows auto-edit/glass/UI integration items outside this core-API probe harness; they are not runtime-verified on Linux.

## Probe table

| # | Finding | Probe | Expected | Actual | Result |
|---:|---|---|---|---|---|
| 1 | C1 | correction_context("Я", ToEn, "I know. ", 0.0000) | None | None | **PASS** |
| 2 | C1 | correction_context("Мы", ToEn, "I know. ", 0.0000) | None | None | **PASS** |
| 3 | C1 | correction_context("Ты", ToEn, "Hi!\\n", 0.0000) | None | None | **PASS** |
| 4 | C1 | correction_context("Вы", ToEn, "ok\\n", 0.0000) | None | None | **PASS** |
| 5 | C1 | correction_context("Не", ToEn, "Hello. ", 0.0000) | None | None | **PASS** |
| 6 | C1 | correction_context("Я", ToEn, "", -0.8336) | None | None | **PASS** |
| 7 | C1 | correction_context("Мы", ToEn, "", -0.8336) | None | None | **PASS** |
| 8 | C1 | correction_context("Ты", ToEn, "", -0.8336) | None | None | **PASS** |
| 9 | C1 | correction_context("Вы", ToEn, "", -0.8336) | None | None | **PASS** |
| 10 | C1 | correction_context("Не", ToEn, "", -0.8336) | None | None | **PASS** |
| 11 | C1 | Session observe Hello/world/today prior | -0.8336 (±0.001) | -0.8336 | **PASS** |
| 12 | C1 | correction_context("z", ToRu, "Я хочу сказать ", 0.0000) | я | я | **PASS** |
| 13 | C1 | correction_context("vs", ToRu, "Я хочу сказать ", 0.0000) | мы | мы | **PASS** |
| 14 | C1 | correction_context("lf", ToRu, "Я хочу сказать ", 0.0000) | да | да | **PASS** |
| 15 | C1 | correction_context("ytn", ToRu, "Я хочу сказать ", 0.0000) | нет | нет | **PASS** |
| 16 | C2 | correction_context("[ghbdtn]", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 17 | C2 | correction_context("ghbdtn;", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 18 | C2 | correction_context("'ghbdtn", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 19 | C2 | correction_context("`ghbdtn", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 20 | C2 | correction_context("\\"ghbdtn", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 21 | C2 | correction_context("ghbdtn]", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 22 | C2 | correction_context("ghbdtn`", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 23 | C2 | correction_context("...", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 24 | C2 | correction_context(".", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 25 | C2 | correction_context(",", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 26 | C2 | correction_context(";", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 27 | C2 | correction_context("~", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 28 | C2 | correction_context("....", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 29 | C2 | correction_context("cgfcb,j", ToRu, "Я хочу сказать ", 0.0000) | спасибо | спасибо | **PASS** |
| 30 | C2 | correction_context("k.,k.", ToRu, "Я хочу сказать ", 0.0000) | люблю | люблю | **PASS** |
| 31 | C2 | correction_context("[jhjij", ToRu, "Я хочу сказать ", 0.0000) | хорошо | хорошо | **PASS** |
| 32 | C2 | correction_context("ghbdtn...", ToRu, "Я хочу сказать ", 0.0000) | привет... | привет... | **PASS** |
| 33 | C2 | correction_context("[jlzxbv", ToRu, "людей, которых называют ", 0.0000) | ходячим | ходячим | **PASS** |
| 34 | C2 | correction_context("gjcnb;tyb..", ToRu, "это первый шаг на пути к ", 0.0000) | постижению. | постижению. | **PASS** |
| 35 | H1 | analyze_context("Открой https://example.com/page ").bias | bias > 0.3 | 1.0000 | **PASS** |
| 36 | H1 | correction_context("с", ToEn, "Открой https://example.com/page ", 0.0000) | None | None | **PASS** |
| 37 | H1 | correction_context("и", ToEn, "Открой https://example.com/page ", 0.0000) | None | None | **PASS** |
| 38 | H1 | correction_context("мы", ToEn, "Открой https://example.com/page ", 0.0000) | None | None | **PASS** |
| 39 | H1 | correction_context("не", ToEn, "Открой https://example.com/page ", 0.0000) | None | None | **PASS** |
| 40 | H1 | correction_context("я", ToEn, "Открой https://example.com/page ", 0.0000) | None | None | **PASS** |
| 41 | H1 | analyze_context("Kato's ").bias | bias <= 0.0 | -1.0000 | **PASS** |
| 42 | H1 | analyze_context("Satoyama's ").bias | bias <= 0.0 | 0.0000 | **PASS** |
| 43 | H1 | analyze_context("c ").bias | bias <= 0.0 | 0.0000 | **PASS** |
| 44 | H1 | correction_context("keys", ToRu, "Satoyama's ", 0.0000) | None | None | **PASS** |
| 45 | H1 | correction_context("geek", ToRu, "Kato's ", 0.0000) | None | None | **PASS** |
| 46 | H1 | correction_context("keys", ToRu, "Kato's ", 0.0000) | None | None | **PASS** |
| 47 | H2 | correction_context("ghbdtn", ToRu, "$ cat ", 0.0000) | None | None | **PASS** |
| 48 | H2 | correction_context("ghbdtn", ToRu, "$ curl ", 0.0000) | None | None | **PASS** |
| 49 | H2 | correction_context("ghbdtn", ToRu, "$ ls ", 0.0000) | None | None | **PASS** |
| 50 | H2 | correction_context("ghbdtn", ToRu, "$ grep ", 0.0000) | None | None | **PASS** |
| 51 | H2 | correction_context("ghbdtn", ToRu, "$ git commit -m ", 0.0000) | None | None | **PASS** |
| 52 | H2 | correction_context("ghbdtn", ToRu, "$ git log --oneline ", 0.0000) | None | None | **PASS** |
| 53 | H2 | correction_context("ghbdtn", ToRu, "> rm -rf ", 0.0000) | None | None | **PASS** |
| 54 | H2 | correction_context("ghbdtn", ToRu, "% make ", 0.0000) | None | None | **PASS** |
| 55 | H2 | correction_context("ghbdtn", ToRu, "# systemctl restart ", 0.0000) | None | None | **PASS** |
| 56 | H2 | correction_context("ghbdtn.eu", ToRu, "", 0.0000) | None | None | **PASS** |
| 57 | H2 | correction_context("ghbdtn.us", ToRu, "", 0.0000) | None | None | **PASS** |
| 58 | H2 | correction_context("ghbdtn.au", ToRu, "", 0.0000) | None | None | **PASS** |
| 59 | H2 | correction_context("ghbdtn.sql", ToRu, "", 0.0000) | None | None | **PASS** |
| 60 | H2 | correction_context("ghbdtn.db", ToRu, "", 0.0000) | None | None | **PASS** |
| 61 | H2 | correction_context("ghbdtn.cc", ToRu, "", 0.0000) | None | None | **PASS** |
| 62 | H2 | correction_context("ghbdtn.gg", ToRu, "", 0.0000) | None | None | **PASS** |
| 63 | H2 | correction_context("ghbdtn.ru", ToRu, "", 0.0000) | None | None | **PASS** |
| 64 | H2 | correction_context("ghbdtn.com", ToRu, "", 0.0000) | None | None | **PASS** |
| 65 | H2 | correction_context("ghbdtn", ToRu, "The price is $5 and ", 0.0000) | привет | привет | **PASS** |
| 66 | H2 | correction_context("ghbdtn", ToRu, "// ", 0.0000) | привет | привет | **PASS** |
| 67 | H3 | correction_context("ТУ.", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 68 | H3 | correction_context("ТУ.", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 69 | H3 | correction_context("ТУ.", ToEn, "", 0.0000) | None | None | **PASS** |
| 70 | H3 | correction_context("ПК.", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 71 | H3 | correction_context("ПК.", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 72 | H3 | correction_context("ПК.", ToEn, "", 0.0000) | None | None | **PASS** |
| 73 | H3 | correction_context("ПО.", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 74 | H3 | correction_context("ПО.", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 75 | H3 | correction_context("ПО.", ToEn, "", 0.0000) | None | None | **PASS** |
| 76 | H3 | correction_context("ИНН.", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 77 | H3 | correction_context("ИНН.", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 78 | H3 | correction_context("ИНН.", ToEn, "", 0.0000) | None | None | **PASS** |
| 79 | H3 | correction_context("ОС.", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 80 | H3 | correction_context("ОС.", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 81 | H3 | correction_context("ОС.", ToEn, "", 0.0000) | None | None | **PASS** |
| 82 | H3 | correction_context("РФ.", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 83 | H3 | correction_context("РФ.", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 84 | H3 | correction_context("РФ.", ToEn, "", 0.0000) | None | None | **PASS** |
| 85 | H3 | correction_context("СССР.", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 86 | H3 | correction_context("СССР.", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 87 | H3 | correction_context("СССР.", ToEn, "", 0.0000) | None | None | **PASS** |
| 88 | H3 | correction_context("ДТП", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 89 | H3 | correction_context("ДТП", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 90 | H3 | correction_context("ДТП", ToEn, "", 0.0000) | None | None | **PASS** |
| 91 | H3 | correction_context("Огрн", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 92 | H3 | correction_context("Огрн", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 93 | H3 | correction_context("Огрн", ToEn, "", 0.0000) | None | None | **PASS** |
| 94 | H3 | correction_context("Инн", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 95 | H3 | correction_context("Инн", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 96 | H3 | correction_context("Инн", ToEn, "", 0.0000) | None | None | **PASS** |
| 97 | H3 | correction_context("ос", ToEn, "", 0.0000) | None | None | **PASS** |
| 98 | H3 | correction_context("ос", ToEn, "В документе указан ", 0.0000) | None | None | **PASS** |
| 99 | H3 | correction_context("ГК", ToRu, "", 0.0000) | None | None | **PASS** |
| 100 | H3 | correction_context("ГК", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 101 | H3 | correction_context("УК", ToRu, "", 0.0000) | None | None | **PASS** |
| 102 | H3 | correction_context("УК", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 103 | H3 | correction_context("ФЗ", ToRu, "", 0.0000) | None | None | **PASS** |
| 104 | H3 | correction_context("ФЗ", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 105 | H3 | correction_context("ПФ", ToRu, "", 0.0000) | None | None | **PASS** |
| 106 | H3 | correction_context("ПФ", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 107 | H3 | correction_context("VS", ToRu, "", 0.0000) | None | None | **PASS** |
| 108 | H3 | correction_context("VS", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 109 | H3 | correction_context("TV", ToRu, "", 0.0000) | None | None | **PASS** |
| 110 | H3 | correction_context("TV", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 111 | H3 | correction_context("US", ToRu, "", 0.0000) | None | None | **PASS** |
| 112 | H3 | correction_context("US", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 113 | H3 | correction_context("RU", ToRu, "", 0.0000) | None | None | **PASS** |
| 114 | H3 | correction_context("RU", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 115 | H3 | correction_context("KZ", ToRu, "", 0.0000) | None | None | **PASS** |
| 116 | H3 | correction_context("KZ", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 117 | H3 | correction_context("NPP", ToRu, "", 0.0000) | None | None | **PASS** |
| 118 | H3 | correction_context("NPP", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 119 | H3 | correction_context("FPS", ToRu, "", 0.0000) | None | None | **PASS** |
| 120 | H3 | correction_context("FPS", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 121 | H3 | correction_context("DB", ToRu, "", 0.0000) | None | None | **PASS** |
| 122 | H3 | correction_context("DB", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 123 | H3 | correction_context("GB", ToRu, "", 0.0000) | None | None | **PASS** |
| 124 | H3 | correction_context("GB", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 125 | H3 | correction_context("HR", ToRu, "", 0.0000) | None | None | **PASS** |
| 126 | H3 | correction_context("HR", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 127 | H3 | correction_context("KB", ToRu, "", 0.0000) | None | None | **PASS** |
| 128 | H3 | correction_context("KB", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 129 | H3 | correction_context("NS", ToRu, "", 0.0000) | None | None | **PASS** |
| 130 | H3 | correction_context("NS", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 131 | H3 | correction_context("ECC", ToRu, "", 0.0000) | None | None | **PASS** |
| 132 | H3 | correction_context("ECC", ToRu, "Мы используем ", 0.0000) | None | None | **PASS** |
| 133 | H3 | correction("GHBDTN", ToRu) | ПРИВЕТ | ПРИВЕТ | **PASS** |
| 134 | H3 | correction("РУДДЩ", ToEn) | HELLO | HELLO | **PASS** |
| 135 | H3 | correction("DTXTH", ToRu) | ВЕЧЕР | ВЕЧЕР | **PASS** |
| 136 | H3 | correction("jq", ToRu) | None | None | **PASS** |
| 137 | H3 | correction("Jq,", ToRu) | Ой, | Ой, | **PASS** |
| 138 | H4 | correction_context("аферу.", ToEn, "Насколько мне известно, он не был втянут в эту ", 0.0000) | None | None | **PASS** |
| 139 | H4 | correction_context("Иуды,", ToEn, "Они, ", 0.0000) | None | None | **PASS** |
| 140 | H4 | correction_context("geek", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 141 | H4 | correction_context("ghbdtttn", ToRu, "", 0.0000) | привееет | привееет | **PASS** |
| 142 | H6 | correction_context("ер", ToEn, "", 0.0000) | None | None | **PASS** |
| 143 | H6 | correction_context("ер", ToEn, "Ол ", 0.0000) | None | None | **PASS** |
| 144 | H6 | correction_context("ви", ToEn, "I think ", 0.0000) | None | None | **PASS** |
| 145 | H6 | correction_context("ти", ToEn, "I think ", 0.0000) | None | None | **PASS** |
| 146 | H6 | correction_context("що", ToEn, "I think ", 0.0000) | None | None | **PASS** |
| 147 | H6 | correction_context("де", ToEn, "I think ", 0.0000) | None | None | **PASS** |
| 148 | L1 | layout::map_core(32-char core "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", ToRu) | Some | Some | **PASS** |
| 149 | L1 | layout::map_core(33-char core "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", ToRu) | None | None | **PASS** |
| 150 | L1 | correction_context("ghbdtn…", ToRu, "", 0.0000) | привет… | привет… | **PASS** |
| 151 | L1 | correction_context("ghbdtn—", ToRu, "", 0.0000) | привет— | привет— | **PASS** |
| 152 | L1 | correction("—", ToRu) | None | None | **PASS** |
| 153 | N1 | correction_context("[ghbdt", ToRu, "", 0.0000) | None | None | **PASS** |
| 154 | N1 | correction_context("ghb'dtn", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 155 | N1 | correction_context("\\"[jhjij", ToRu, "", 0.0000) | None | None | **PASS** |
| 156 | N1 | correction_context("gjcnb;tyb", ToRu, "", 0.0000) | None | None | **PASS** |
| 157 | N1 | correction_context("[fkkty[", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 158 | N1 | correction_context("c]", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 159 | N1 | correction_context("d]", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 160 | N1 | correction_context("c`", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 161 | N1 | correction_context("[jlzxbv", ToRu, "людей, которых называют ", 0.0000) | ходячим | ходячим | **PASS** |
| 162 | N1 | correction_context("gjcnb;tyb..", ToRu, "это первый шаг на пути к ", 0.0000) | постижению. | постижению. | **PASS** |
| 163 | N1 | correction_context(",f[dfkmcndf.", ToRu, "Я до смерти устал от его ", 0.0000) | бахвальства. | бахвальства. | **PASS** |
| 164 | N1 | correction_context(":fyfjpty", ToRu, "Мы обсудили ", 0.0000) | Жанаозен | Жанаозен | **PASS** |
| 165 | N1 | correction_context("{hjvnfe", ToRu, "Мы обсудили ", 0.0000) | Хромтау | Хромтау | **PASS** |
| 166 | N1 | correction("to`", ToRu) | ещё | ещё | **PASS** |
| 167 | N1 | correction("TO~", ToRu) | ЕЩЁ | ЕЩЁ | **PASS** |
| 168 | N1 | correction("GJL}TPL", ToRu) | ПОДЪЕЗД | ПОДЪЕЗД | **PASS** |
| 169 | N1 | correction("HFPHF<JNXBR", ToRu) | РАЗРАБОТЧИК | РАЗРАБОТЧИК | **PASS** |
| 170 | N1 | correction("NF<KBWF", ToRu) | ТАБЛИЦА | ТАБЛИЦА | **PASS** |
| 171 | N1 | correction_context("рук", ToEn, "I took her by the ", 0.0000) | her | her | **PASS** |
| 172 | N1 | correction_context("Ру", ToEn, "I saw ", 0.0000) | He | He | **PASS** |
| 173 | N1 | correction_context("Ищи", ToEn, "Look, ", 0.0000) | Bob | Bob | **PASS** |
| 174 | N1 | correction_context("ем", ToEn, "I watch ", 0.0000) | tv | tv | **PASS** |
| 175 | N1 | correction_context("here", ToRu, "Он положил это ", 0.0000) | руку | руку | **PASS** |
| 176 | N1 | correction_context("tv", ToRu, "Я смотрю ", 0.0000) | ем | ем | **PASS** |
| 177 | N2 | correction_context("d", ToRu, "", 0.0000) | None | None | **PASS** |
| 178 | N2 | correction_context("d", ToRu, "", -1.0000) | None | None | **PASS** |
| 179 | N2 | correction_context("r", ToRu, "", 0.0000) | None | None | **PASS** |
| 180 | N2 | correction_context("r", ToRu, "", -1.0000) | None | None | **PASS** |
| 181 | N2 | correction_context("c", ToRu, "", 0.0000) | None | None | **PASS** |
| 182 | N2 | correction_context("c", ToRu, "", -1.0000) | None | None | **PASS** |
| 183 | N2 | correction_context("e", ToRu, "", 0.0000) | None | None | **PASS** |
| 184 | N2 | correction_context("e", ToRu, "", -1.0000) | None | None | **PASS** |
| 185 | N2 | correction_context("f", ToRu, "", 0.0000) | None | None | **PASS** |
| 186 | N2 | correction_context("f", ToRu, "", -1.0000) | None | None | **PASS** |
| 187 | N2 | correction_context("b", ToRu, "", 0.0000) | None | None | **PASS** |
| 188 | N2 | correction_context("b", ToRu, "", -1.0000) | None | None | **PASS** |
| 189 | N2 | correction_context("j", ToRu, "", 0.0000) | None | None | **PASS** |
| 190 | N2 | correction_context("j", ToRu, "", -1.0000) | None | None | **PASS** |
| 191 | N2 | correction_context("z", ToRu, "", 0.0000) | None | None | **PASS** |
| 192 | N2 | correction_context("z", ToRu, "", -1.0000) | None | None | **PASS** |
| 193 | N2 | correction_context("c", ToRu, "C ", 0.0000) | None | None | **PASS** |
| 194 | N2 | correction_context("c", ToRu, "c ", 0.0000) | None | None | **PASS** |
| 195 | N2 | correction_context("c!", ToRu, "", 0.0000) | None | None | **PASS** |
| 196 | N2 | correction_context("z", ToRu, "Я хочу сказать ", 0.0000) | я | я | **PASS** |
| 197 | N4 | correction_context("ПП", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 198 | N4 | correction_context("ПП", ToEn, "I think ", 0.0000) | None | None | **PASS** |
| 199 | N4 | correction_context("ПП", ToEn, "The word ", 0.0000) | None | None | **PASS** |
| 200 | N4 | correction_context("рф", ToEn, "", 0.0000) | None | None | **PASS** |
| 201 | N4 | correction_context("рф", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 202 | N4 | correction_context("Рф", ToEn, "", 0.0000) | None | None | **PASS** |
| 203 | N4 | correction_context("Рф", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 204 | N4 | correction_context("огрн", ToEn, "", 0.0000) | None | None | **PASS** |
| 205 | N4 | correction_context("огрн", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 206 | N5 | correction_context("Иуде", ToEn, "Они, ", 0.0000) | None | None | **PASS** |
| 207 | N5 | correction_context("Иуде", ToEn, "Я думаю, что ", 0.0000) | None | None | **PASS** |
| 208 | N5 | correction_context("xfce", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 209 | N5 | correction_context("fps", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 210 | N5 | correction_context("db", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 211 | N5 | correction_context("gb", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 212 | N5 | correction_context("hr", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 213 | N5 | correction_context("kb", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 214 | N5 | correction_context("jc", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 215 | N6 | correction_context("ghbdtn", ToRu, "PS> ", 0.0000) | None | None | **PASS** |
| 216 | N6 | correction_context("ghbdtn", ToRu, "PS> dir ", 0.0000) | None | None | **PASS** |
| 217 | N6 | correction_context("ghbdtn", ToRu, "C:\\\\> ", 0.0000) | None | None | **PASS** |
| 218 | N6 | correction_context("ghbdtn", ToRu, "C:\\\\> dir ", 0.0000) | None | None | **PASS** |
| 219 | N6 | correction_context("ghbdtn", ToRu, "user@host:~$ ", 0.0000) | None | None | **PASS** |
| 220 | N6 | correction_context("ghbdtn", ToRu, "user@host:~$ ls ", 0.0000) | None | None | **PASS** |
| 221 | N6 | correction_context("ghbdtn", ToRu, "[user@host dir]$ ", 0.0000) | None | None | **PASS** |
| 222 | N6 | correction_context("ghbdtn", ToRu, "PS C:\\\\Users\\\\foo> ", 0.0000) | None | None | **PASS** |
| 223 | R3-1 | correction_context("\\"[jhjij.", ToRu, "", 0.0000) | None | None | **PASS** |
| 224 | R3-1 | correction_context("\\"[jhjij.", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 225 | R3-1 | correction_context("'[jhjij.", ToRu, "", 0.0000) | None | None | **PASS** |
| 226 | R3-1 | correction_context("'[jhjij.", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 227 | R3-1 | correction_context("[[jhjij", ToRu, "", 0.0000) | None | None | **PASS** |
| 228 | R3-1 | correction_context("[[jhjij", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 229 | R3-1 | correction_context("[[jhji", ToRu, "", 0.0000) | None | None | **PASS** |
| 230 | R3-1 | correction_context("[[jhji", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 231 | R3-1 | correction_context("'gjcnb;tybt", ToRu, "", 0.0000) | None | None | **PASS** |
| 232 | R3-1 | correction_context("'gjcnb;tybt", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 233 | R3-1 | correction_context("\\"gjcnb;tybt", ToRu, "", 0.0000) | None | None | **PASS** |
| 234 | R3-1 | correction_context("\\"gjcnb;tybt", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 235 | R3-1 | correction_context("\\"nf,kbw", ToRu, "", 0.0000) | None | None | **PASS** |
| 236 | R3-1 | correction_context("\\"nf,kbw", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 237 | R3-1 | correction_context("\\"gj;fkeqcn", ToRu, "", 0.0000) | None | None | **PASS** |
| 238 | R3-1 | correction_context("\\"gj;fkeqcn", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 239 | R3-1 | correction_context("[vty", ToRu, "", 0.0000) | None | None | **PASS** |
| 240 | R3-1 | correction_context("[vty", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 241 | R3-1 | correction_context("[hf,j", ToRu, "", 0.0000) | None | None | **PASS** |
| 242 | R3-1 | correction_context("[hf,j", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 243 | R3-1 | correction_context(";yj", ToRu, "", 0.0000) | None | None | **PASS** |
| 244 | R3-1 | correction_context(";yj", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 245 | R3-1 | correction_context("gjy;bvf.", ToRu, "", 0.0000) | None | None | **PASS** |
| 246 | R3-1 | correction_context("gjy;bvf.", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 247 | R3-1 | correction_context("gjv;bvf.", ToRu, "", 0.0000) | None | None | **PASS** |
| 248 | R3-1 | correction_context("gjv;bvf.", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 249 | R3-1 | correction_context("hf,,jnf", ToRu, "", 0.0000) | None | None | **PASS** |
| 250 | R3-1 | correction_context("hf,,jnf", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 251 | R3-1 | correction_context(";fyf;jpty", ToRu, "", 0.0000) | None | None | **PASS** |
| 252 | R3-1 | correction_context(";fyf;jpty", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 253 | R3-1 | correction_context("((ghbdtn))", ToRu, "", 0.0000) | None | None | **PASS** |
| 254 | R3-1 | correction_context("((ghbdtn))", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 255 | R3-1 | correction_context("\\"'ghbdtn", ToRu, "", 0.0000) | None | None | **PASS** |
| 256 | R3-1 | correction_context("\\"'ghbdtn", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 257 | R3-1 | correction_context("..", ToRu, "", 0.0000) | None | None | **PASS** |
| 258 | R3-1 | correction_context("..", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 259 | R3-1 | correction_context("[jlzxbv", ToRu, "людей, которых называют ", 0.0000) | ходячим | ходячим | **PASS** |
| 260 | R3-1 | correction_context("gjcnb;tyb..", ToRu, "это первый шаг на пути к ", 0.0000) | постижению. | постижению. | **PASS** |
| 261 | R3-1 | correction_context(",f[dfkmcndf.", ToRu, "Я до смерти устал от его ", 0.0000) | бахвальства. | бахвальства. | **PASS** |
| 262 | R3-1 | correction_context(":fyfjpty", ToRu, "Мы обсудили ", 0.0000) | Жанаозен | Жанаозен | **PASS** |
| 263 | R3-1 | correction_context("{hjvnfe", ToRu, "Мы обсудили ", 0.0000) | Хромтау | Хромтау | **PASS** |
| 264 | R3-1 | correction_context("cgfcb,j", ToRu, "Я хочу сказать ", 0.0000) | спасибо | спасибо | **PASS** |
| 265 | R3-1 | correction_context("k.,k.", ToRu, "", 0.0000) | люблю | люблю | **PASS** |
| 266 | R3-1 | correction_context("[jhjij", ToRu, "Я хочу сказать ", 0.0000) | хорошо | хорошо | **PASS** |
| 267 | R3-1 | correction_context("{jhjij.", ToRu, "Я хочу сказать ", 0.0000) | Хорошо. | Хорошо. | **PASS** |
| 268 | R3-1 | correction_context("vtyz.", ToRu, "У тебя не хватает терпения на ", 0.0000) | меня. | меня. | **PASS** |
| 269 | R3-1 | correction_context("gjybvf..", ToRu, "Я не ", 0.0000) | понимаю. | понимаю. | **PASS** |
| 270 | R3-1 | correction_context("ghbdtn...", ToRu, "", 0.0000) | привет... | привет... | **PASS** |
| 271 | R3-1 | correction_context("gk.c", ToRu, "", 0.0000) | плюс | плюс | **PASS** |
| 272 | R3-1 | correction_context("to`", ToRu, "Я хочу сказать ", 0.0000) | ещё | ещё | **PASS** |
| 273 | R3-1 | correction_context("t`", ToRu, "Я знаю ", 0.0000) | её | её | **PASS** |
| 274 | R3-1-variant | correction_context("([jhjij", ToRu, "", 0.0000) | None | None | **PASS** |
| 275 | R3-1-variant | correction_context("[[ghbdtn]]", ToRu, "", 0.0000) | None | None | **PASS** |
| 276 | R3-1-variant | correction_context("'\\"ghbdtn", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 277 | R3-1-variant | correction_context("gjcnb;tybt", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 278 | R3-1-variant | correction_context("[vtyz.", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 279 | R3-1-variant | correction_context("\\"[jhjij.", ToRu, "Я хочу сказать ", 0.0000) | None | None | **PASS** |
| 280 | R3-2 | correction_context("ндфл", ToEn, "", 0.0000) | None | None | **PASS** |
| 281 | R3-2 | correction_context("ндфл", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 282 | R3-2 | correction_context("Ндфл", ToEn, "", 0.0000) | None | None | **PASS** |
| 283 | R3-2 | correction_context("Ндфл", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 284 | R3-2 | correction_context("НДФЛ", ToEn, "", 0.0000) | None | None | **PASS** |
| 285 | R3-2 | correction_context("НДФЛ", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 286 | R3-2 | correction_context("рсфср", ToEn, "", 0.0000) | None | None | **PASS** |
| 287 | R3-2 | correction_context("рсфср", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 288 | R3-2 | correction_context("Рсфср", ToEn, "", 0.0000) | None | None | **PASS** |
| 289 | R3-2 | correction_context("Рсфср", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 290 | R3-2 | correction_context("РСФСР", ToEn, "", 0.0000) | None | None | **PASS** |
| 291 | R3-2 | correction_context("РСФСР", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 292 | R3-2 | correction_context("сср", ToEn, "", 0.0000) | None | None | **PASS** |
| 293 | R3-2 | correction_context("сср", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 294 | R3-2 | correction_context("Сср", ToEn, "", 0.0000) | None | None | **PASS** |
| 295 | R3-2 | correction_context("Сср", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 296 | R3-2 | correction_context("ССР", ToEn, "", 0.0000) | None | None | **PASS** |
| 297 | R3-2 | correction_context("ССР", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 298 | R3-2 | correction_context("фз", ToEn, "", 0.0000) | None | None | **PASS** |
| 299 | R3-2 | correction_context("фз", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 300 | R3-2 | correction_context("Фз", ToEn, "", 0.0000) | None | None | **PASS** |
| 301 | R3-2 | correction_context("Фз", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 302 | R3-2 | correction_context("ФЗ", ToEn, "", 0.0000) | None | None | **PASS** |
| 303 | R3-2 | correction_context("ФЗ", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 304 | R3-2 | correction_context("гк", ToEn, "", 0.0000) | None | None | **PASS** |
| 305 | R3-2 | correction_context("гк", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 306 | R3-2 | correction_context("Гк", ToEn, "", 0.0000) | None | None | **PASS** |
| 307 | R3-2 | correction_context("Гк", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 308 | R3-2 | correction_context("ГК", ToEn, "", 0.0000) | None | None | **PASS** |
| 309 | R3-2 | correction_context("ГК", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 310 | R3-2 | correction_context("ук", ToEn, "", 0.0000) | None | None | **PASS** |
| 311 | R3-2 | correction_context("ук", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 312 | R3-2 | correction_context("Ук", ToEn, "", 0.0000) | None | None | **PASS** |
| 313 | R3-2 | correction_context("Ук", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 314 | R3-2 | correction_context("УК", ToEn, "", 0.0000) | None | None | **PASS** |
| 315 | R3-2 | correction_context("УК", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 316 | R3-2 | correction_context("мгу", ToEn, "", 0.0000) | None | None | **PASS** |
| 317 | R3-2 | correction_context("мгу", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 318 | R3-2 | correction_context("Мгу", ToEn, "", 0.0000) | None | None | **PASS** |
| 319 | R3-2 | correction_context("Мгу", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 320 | R3-2 | correction_context("МГУ", ToEn, "", 0.0000) | None | None | **PASS** |
| 321 | R3-2 | correction_context("МГУ", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 322 | R3-2 | correction_context("мфц", ToEn, "", 0.0000) | None | None | **PASS** |
| 323 | R3-2 | correction_context("мфц", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 324 | R3-2 | correction_context("Мфц", ToEn, "", 0.0000) | None | None | **PASS** |
| 325 | R3-2 | correction_context("Мфц", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 326 | R3-2 | correction_context("МФЦ", ToEn, "", 0.0000) | None | None | **PASS** |
| 327 | R3-2 | correction_context("МФЦ", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 328 | R3-2 | correction_context("ндс", ToEn, "", 0.0000) | None | None | **PASS** |
| 329 | R3-2 | correction_context("ндс", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 330 | R3-2 | correction_context("НДС", ToEn, "", 0.0000) | None | None | **PASS** |
| 331 | R3-2 | correction_context("НДС", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 332 | R3-2 | correction_context("вуз", ToEn, "", 0.0000) | None | None | **PASS** |
| 333 | R3-2 | correction_context("вуз", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 334 | R3-2 | correction_context("Вуз", ToEn, "", 0.0000) | None | None | **PASS** |
| 335 | R3-2 | correction_context("Вуз", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 336 | R3-2 | correction_context("егэ", ToEn, "", 0.0000) | None | None | **PASS** |
| 337 | R3-2 | correction_context("егэ", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 338 | R3-2 | correction_context("огэ", ToEn, "", 0.0000) | None | None | **PASS** |
| 339 | R3-2 | correction_context("огэ", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 340 | R3-2 | correction_context("гиа", ToEn, "", 0.0000) | None | None | **PASS** |
| 341 | R3-2 | correction_context("гиа", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 342 | R3-2 | correction_context("инн", ToEn, "", 0.0000) | None | None | **PASS** |
| 343 | R3-2 | correction_context("инн", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 344 | R3-2 | correction_context("снилс", ToEn, "", 0.0000) | None | None | **PASS** |
| 345 | R3-2 | correction_context("снилс", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 346 | R3-2 | correction_context("ооо", ToEn, "", 0.0000) | None | None | **PASS** |
| 347 | R3-2 | correction_context("ооо", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 348 | R3-2 | correction_context("мчс", ToEn, "", 0.0000) | None | None | **PASS** |
| 349 | R3-2 | correction_context("мчс", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 350 | R3-2 | correction_context("мвд", ToEn, "", 0.0000) | None | None | **PASS** |
| 351 | R3-2 | correction_context("мвд", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 352 | R3-2 | correction_context("фсб", ToEn, "", 0.0000) | None | None | **PASS** |
| 353 | R3-2 | correction_context("фсб", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 354 | R3-2 | correction_context("ржд", ToEn, "", 0.0000) | None | None | **PASS** |
| 355 | R3-2 | correction_context("ржд", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 356 | R3-2 | correction_context("вшэ", ToEn, "", 0.0000) | None | None | **PASS** |
| 357 | R3-2 | correction_context("вшэ", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 358 | R3-2 | correction_context("мфти", ToEn, "", 0.0000) | None | None | **PASS** |
| 359 | R3-2 | correction_context("мфти", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 360 | R3-2 | correction_context("мифи", ToEn, "", 0.0000) | None | None | **PASS** |
| 361 | R3-2 | correction_context("мифи", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 362 | R3-2 | correction_context("спбгу", ToEn, "", 0.0000) | None | None | **PASS** |
| 363 | R3-2 | correction_context("спбгу", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 364 | R3-2 | correction_context("кфу", ToEn, "", 0.0000) | None | None | **PASS** |
| 365 | R3-2 | correction_context("кфу", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 366 | R3-2 | correction_context("гибдд", ToEn, "", 0.0000) | None | None | **PASS** |
| 367 | R3-2 | correction_context("гибдд", ToEn, "The docs mention ", 0.0000) | None | None | **PASS** |
| 368 | R3-3 | correction_context("ghbdtn", ToRu, "(venv) user@host:~$ ", 0.0000) | None | None | **PASS** |
| 369 | R3-3 | correction_context("ghbdtn", ToRu, "(venv) user@host:~$ ls ", 0.0000) | None | None | **PASS** |
| 370 | R3-3 | correction_context("ghbdtn", ToRu, "~/projects$ ", 0.0000) | None | None | **PASS** |
| 371 | R3-3 | correction_context("ghbdtn", ToRu, "~/ $ ", 0.0000) | None | None | **PASS** |
| 372 | R3-3 | correction_context("ghbdtn", ToRu, ">>> ", 0.0000) | None | None | **PASS** |
| 373 | R3-3 | correction_context("ghbdtn", ToRu, ">>> print(", 0.0000) | None | None | **PASS** |
| 374 | R3-3 | correction_context("ghbdtn", ToRu, "λ ", 0.0000) | None | None | **PASS** |
| 375 | R3-3 | correction_context("ghbdtn", ToRu, "Мы запустили ssh ", 0.0000) | None | привет | **FAIL** |
| 376 | R3-3 | correction_context("ghbdtn", ToRu, "Выполни cat ", 0.0000) | None | привет | **FAIL** |
| 377 | R3-4 | correction_context("ghbdtn", ToRu, "The price is $5 and ", 0.0000) | привет | привет | **PASS** |
| 378 | R3-4 | correction_context("ghbdtn", ToRu, "Цена $5 и ", 0.0000) | привет | привет | **PASS** |
| 379 | R3-4 | correction_context("ghbdtn", ToRu, "// ", 0.0000) | привет | привет | **PASS** |
| 380 | R3-5 | correction_context("Иуде", ToEn, "", 0.0000) | None | None | **PASS** |
| 381 | R3-5 | correction_context("Иуду", ToEn, "", 0.0000) | None | None | **PASS** |
| 382 | R3-5 | correction_context("иуду", ToEn, "", 0.0000) | None | None | **PASS** |
| 383 | R3-5 | correction_context("иуде", ToEn, "Please make certain your seat ", 0.0000) | belt | belt | **PASS** |
| 384 | R3-5 | correction_context("аферу.", ToEn, "Они, ", 0.0000) | None | None | **PASS** |
| 385 | R3-5 | correction_context("Иуды,", ToEn, "Они, ", 0.0000) | None | None | **PASS** |
| 386 | R3-5 | correction_context("geek", ToRu, "I want to say ", 0.0000) | None | None | **PASS** |
| 387 | R3-5 | correction_context("Мы", ToEn, "I know. ", 0.0000) | None | None | **PASS** |
| 388 | R3-5 | correction_context("Ты", ToEn, "Hi!\\n", 0.0000) | None | None | **PASS** |
| 389 | R3-5 | correction_context("Не", ToEn, "Hello. ", 0.0000) | None | None | **PASS** |

