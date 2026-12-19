# LNG v9 — Independent Adversarial Review

Reviewer: Agent J (independent review; not involved in implementation)  
Date: 2026-12-18  
Repository: `lng` working tree (branch `feature/lng-v9-intelligent-correction`)  
Reviewed HEAD: `d7646d7` (`Add v9 performance/memory audit and finalize release-candidate docs`).  
Frozen source identity: `crates/lng-core/src/engine.rs` `89f8439b…`, `score.rs` `e3ffa95d…`, `context.rs` `f73b7992…`, `kazakh.rs` `bb9cf92a…`, `layout.rs` `3d826ca2…`, `translit.rs` `7f280af7…`, `tables.rs` `c866543d…`; tables `en.lex 9e840446…`, `ru.lex b19f76aa…`, `en.tri 96d94632…`, `ru.tri 0784a921…`. These match `docs/benchmarks/evaluation.md` and `docs/benchmarks/performance.md`. During review the release steward committed `b686302`, `b1086cc`, `d7646d7`; source files did not change after the freeze.

## 0. Scope, method, and limits

I reviewed the integrated implementation read-only: `crates/lng-core/src/{engine,score,context,layout,translit,kazakh,tables,lib}.rs`, `lng-eval`, all `src/*.rs` Windows modules, `examples/lng_npp.rs`, build/package scripts, CI workflow, tools/datasets, benchmarks, licenses/notices and release docs.

I built an independent probe harness outside the repository against a clean copy of the frozen core, plus a session/auto-path simulation (`src/bin/session_probe.rs`). I built `lng-eval` in a separate build directory outside the repository and reproduced all six DEV outputs byte-for-byte against `docs/benchmarks/v9-dev-*.txt` with binary SHA-256 `202e93f76faa616faf9dc43374ea21460f38d9c7c198b788ef089a2fc3a29e40` (the exact hash recorded in `evaluation.md`). I ran `cargo test -p lng-core --offline` (32/32 pass) and `cargo check --locked --offline --release --target x86_64-pc-windows-msvc --bin lng --example lng_npp` (passes; type-check only, no MSVC link/runtime).

I did **not** read or evaluate the raw sealed TSV answer data. I read the committed aggregate `docs/benchmarks/final-sealed-*.txt` outputs and `evaluation.md` only, as permitted. I did not run or tune on sealed data. I did not run Windows binaries, Windows tests, PowerShell scripts, CI, or interactive host tests; those remain unverified here (see §4).

## 1. Verdict

**Not ready for a stable release in its current form.** The portable core is well-constructed, the dev/sealed documentation is mostly honest and reproducible, the privacy/security design is unusually clean, and the focus/password/timer hardening is careful. However, adversarial testing found **systematic false positives and text corruption in realistic bilingual/prose/technical use**, including common Russian first words after an English sentence or newline, Russian words after URLs, punctuation/brackets/quotes/ellipsis, domains/file names, shell arguments, hardcoded-acronym gaps that already fail the sealed technical-target gate, and a Windows stale-run-count hazard.

The benchmark suites do not cover these classes; `evaluation.md`'s statement that remaining wrong changes are only punctuation-key ambiguity is true for its fixtures but does **not** generalize to the adversarial cases below. The engine's core promise — "a wrong rewrite costs the sentence; ambiguous cases are skipped" — is not currently met.

### Findings summary

| ID | Severity | Finding |
|---|---|---|
| C1 | Critical | Previous-sentence fallback + global session prior rewrite common Russian words at sentence/message/field start (ToEn) to nonsensical Latin, and request an English layout switch |
| C2 | Critical | Punctuation-key token boundaries replace quotes/brackets/semicolons and standalone ellipsis/punctuation with Cyrillic letters in auto-edit, practice, and plugin paths |
| H1 | High | URL/email fragments and unlexiconed English possessives dominate context and cause valid Russian/English words to be rewritten |
| H2 | High | Incomplete shell/code guard and TLD whitelist corrupt command arguments and real domains/file extensions (`.eu`, `.sql`, `.db`, …) |
| H3 | High | Acronym protection is a dev-fixture-derived hardcoded list; it fails sealed `ИНН`/`ОС` (1.961% subcategory FP) and rewrites many common Russian/English acronyms and punctuation/case variants |
| H4 | High | Unknown-word fallback overrides strong source-language context and rewrites valid Russian words to English nonsense (sealed `аферу.`/`Иуды,` FPs reproduced) |
| H5 | High | Windows auto-edit key-run count persists across mouse/caret moves inside the same control; a later Space can rewrite pre-existing text the user did not type in that run |
| H6 | Medium | "Kazakh/other non-Russian Cyrillic including shared-Cyrillic words are left alone" is false for shared-Cyrillic Kazakh/Ukrainian words (`ер`→`th`, `ви`→`db`, …) |
| M1 | Medium | Glass perishable-frame guarantees are violated by leading-strip TTL renewal; stationary fade is never scheduled; window move/show does not invalidate (docs overclaim) |
| M2 | Medium | Sequential evaluator session carry-over is a cross-row artifact used as the primary headline; fresh-session recall is 1.2–2.7 pp lower; v8.1 comparison is not state-matched |
| M3 | Medium | Windows integration residual risks: UIA worker can block shutdown/classification; `auto_edit::apply` can exceed the 80 ms hide window; browser tab-switch (H14) unaddressed; plugin tests not run in CI |
| L1 | Low | 1–33 character eligibility is false (33-letter tokens rejected); Unicode `…`/em-dash break correction |
| L2 | Low | Release docs contain stale pre-freeze numbers/counts/retry timings, scratch local paths, conflicting claims, and missing LICENSE/untracked synthetic "evidence" |

---

## 2. Detailed findings and reproduction evidence

Unless noted, probe outputs below are from the independent harness built against the frozen core. Harness input format: `tag<TAB>dir<TAB>token<TAB>context_before<TAB>prior`.

### C1 (Critical) — Sentence-start/session context converts common Russian words to Latin nonsense and switches layout

**Code**
- Previous-sentence fallback supplies previous-sentence language when the current sentence fragment has no words: `crates/lng-core/src/context.rs:237-276` (especially `245-257`; weight `0.5` at `262`).
- Known-known collisions accept target-language context support ≥0.30, with a "strong" override ≥0.65 that bypasses the frequency deficit: `crates/lng-core/src/engine.rs:387-413`; `effective_support` blends the session prior: `engine.rs:228-235`.
- `Session` is a single decaying f32: `engine.rs:194-225`. The Windows app keeps one **global** `SESSION` in memory (`src/auto_edit.rs:59-60`, `118-130`), never resets it on focus/app/document changes, and calls `observe` after every checked word even when no correction is made (`src/auto_edit.rs:526-560`). `auto_edit::cancel` resets only `LENGTH` and serial; `SESSION` is cleared only by `enable(false)` (`auto_edit.rs:132-144`).

**Reproduction (fresh prior unless stated)**
```
correction_context("Я",  ToEn, "I know. ",   0.0) -> Some("Z")
correction_context("Мы", ToEn, "I know. ",   0.0) -> Some("Vs")
correction_context("Ты", ToEn, "Hi!\n",      0.0) -> Some("Ns")
correction_context("Вы", ToEn, "ok\n",       0.0) -> Some("Ds")
correction_context("Не", ToEn, "Hello. ",    0.0) -> Some("Yt")
```
(`bias` for "I know. " is −0.94, confidence 0.63; previous sentence is used at reduced weight but still reaches strong support for ToEn.)

Global-session reproduction (`session_probe`):
```
Session::observe("", "Hello");            prior=-0.4500
Session::observe("Hello ", "world");      prior=-0.6975
Session::observe("Hello world ", "today"); prior=-0.8336
correction_context("Мы", ToEn, "", -0.8336) -> Some("Vs")
correction_context("Ты", ToEn, "", -0.8336) -> Some("Ns")
correction_context("Вы", ToEn, "", -0.8336) -> Some("Ds")
correction_context("Не", ToEn, "", -0.8336) -> Some("Yt")
```

**Why this matters.** A bilingual user writes "Hello." or "ok" in an English-layout app, switches to Russian layout, and starts a new Russian sentence or a new field with `Не`, `Мы`, `Ты`, `Вы`, or starts after a newline in the same field. On Space/Pause, auto-edit replaces the word with Latin letters (`Yt`, `Vs`, `Ns`, `Ds`) and then posts `WM_INPUTLANGCHANGEREQUEST` to switch the keyboard to English (`auto_edit.rs:455-464`). This is common use, not an adversarial string. The existing tests only assert the symmetric safe direction (`correction_context("yt", ToRu, "Я знаю. ")` and `correction_context("yt", ToRu, "I know. ")`), never ToEn sentence-start or empty-context with a negative session prior (`engine.rs:1107-1121`).

**Recommended fix.** Do not allow previous-sentence or session-only evidence to satisfy collision/strong-context thresholds for ToEn (or at all); require current-sentence evidence or explicit user action for known-known collisions. Scope `Session` to the focused input/document and reset on foreground/focus/document change; never let the prior alone make `strong_target` true. Add regressions for the probes above.

---

### C2 (Critical) — Token boundaries and punctuation keys corrupt quotes, brackets, semicolons, and standalone punctuation

**Code**
- `layout::map_core` accepts every physical punctuation key as a letter and returns an all-letter mapping (`[`→`х`, `]`→`ъ`, `;`→`ж`, `'`/`"`→`э`/`Э`, `` ` ``→`ё`, `.`→`ю`, `,`→`б`): `crates/lng-core/src/layout.rs:60-148`.
- `engine::token_candidates` only peels trailing `. , ! ?` as punctuation suffix (`engine.rs:569-595`); all other punctuation keys are mapped as letters and accepted by the known/unknown branches. Single-character ToRu punctuation is exempted from the single-letter whitelist because `punct_keys` is true (`engine.rs:356-357`).
- The Windows hook counts OEM punctuation keys in the run: `src/auto_edit.rs:199-203` (`0xba..=0xc0`, `0xdb..=0xde`). `split_auto` takes the last `count` arbitrary non-whitespace characters (`auto_edit.rs:305-333`); `split_manual` takes the last whitespace-delimited chunk (`auto_edit.rs:335-354`). `practice::boundary` does the same (`src/practice.rs:99-115`). `lng-core::Run` accepts the same punctuation-key characters (`engine.rs:666-703`), so the plugin and practice paths feed them too.

**Reproduction**
```
correction_context("[ghbdtn]", ToRu, "", 0.0)                 -> Some("хприветъ")
correction_context("ghbdtn;",  ToRu, "", 0.0)                 -> Some("приветж")
correction_context("'ghbdtn",  ToRu, "", 0.0)                 -> Some("эпривет")
correction_context("`ghbdtn",  ToRu, "", 0.0)                 -> Some("ёпривет")
correction_context("\"ghbdtn", ToRu, "", 0.0)                 -> Some("Эпривет")
correction_context("ghbdtn]",  ToRu, "", 0.0)                 -> Some("приветъ")
correction_context("ghbdtn`",  ToRu, "", 0.0)                 -> Some("приветё")
correction_context("...", ToRu, "Я хочу сказать ", 0.0)      -> Some("ю..")
correction_context(".",   ToRu, "Я хочу сказать ", 0.0)      -> Some("ю")
correction_context("....",ToRu, "Я хочу сказать ", 0.0)      -> Some("ю...")
correction_context(",",   ToRu, "Я хочу сказать ", 0.0)      -> Some("б")
correction_context(";",   ToRu, "Я хочу сказать ", 0.0)      -> Some("ж")
correction_context("~",   ToRu, "Я хочу сказать ", 0.0)      -> Some("Ё")
```

**Why this matters.** This is the product's primary correction scenario (Russian typed with English layout active). Markdown/link brackets, quoted words, tags, semicolons in notes/code, and spaced ellipses get their punctuation replaced by letters. For auto-edit, entering `Я хочу сказать ... ` with three dots (count 3, previous char whitespace) makes `split_auto` return `word="..."`, and `corrected_word` accepts `"ю.."` because UTF-16 widths match (3 = 3); the same holds in practice and the plugin (`Run` count 3, token `"..."`). Typing `[ghbdtn]` followed by Space, or pressing Pause at the end of it, replaces the string with `хприветъ`.

**Recommended fix.** Treat token boundaries by letter classes plus only the supported trailing punctuation `.,!?`; never treat a pure punctuation token as a word. For punctuation-key tokens (period, comma, semicolon, brackets, apostrophe, backtick, double quote, tilde, braces, colon, angle brackets), require an exact lexicon target (not normalized/unknown) and require at least one letter key; treat unmatched leading/trailing punctuation as punctuation, not as target letters. Add tests at the engine and `auto_edit`/`practice`/plugin token-extraction layers.

---

### H1 (High) — URL fragments and unlexiconed English possessives corrupt context language

**Code**
- `context_words` splits whitespace chunks and treats URL path/host fragments as ordinary English words: `crates/lng-core/src/context.rs:137-173`; no URL/email/handle filtering exists. `word_evidence` treats a Latin word whose trigram is unscorable/absent as Russian evidence when its physical flip looks better: `context.rs:34-115`; possessives such as `Kato's`/`Satoyama's` are not in the EN lexicon, contain an apostrophe (unscorable trigram), and their physical flip into Cyrillic scores positively.
- `last_sentence_boundary` handles dots between letters but not decimals/abbreviations/URLs structurally: `context.rs:179-234`.

**Reproduction**
```
analyze_context("Открой https://example.com/page ") -> bias=-0.804 conf=2.736
correction_context("с",  ToEn, "Открой https://example.com/page ", 0.0) -> Some("c")
correction_context("и",  ToEn, "Открой https://example.com/page ", 0.0) -> Some("b")
correction_context("мы", ToEn, "Открой https://example.com/page ", 0.0) -> Some("vs")
correction_context("не", ToEn, "Открой https://example.com/page ", 0.0) -> Some("yt")
correction_context("я",  ToEn, "Открой https://example.com/page ", 0.0) -> Some("z")

analyze_context("Kato's ")   -> bias=+0.700 conf=1.000
analyze_context("Satoyama's ") -> bias=+0.527 conf=1.000
correction_context("keys", ToRu, "Satoyama's ", 0.0) -> Some("луны")
correction_context("geek", ToRu, "Kato's ", 0.0)      -> Some("пуул")
```

**Why this matters.** A Russian message like `Открой https://example.com/page и посмотри` has its conjunction `и` replaced by `b` and switches to English layout. An English sentence using a name absent from the lexicon (`Kato's keys`) changes a valid English word `keys` to `луны`. These issues were already described in `docs/benchmarks/short-word-context-analysis.md §3.2` but were not integrated into the frozen engine; `evaluation.md` does not flag them.

**Fix.** Skip URL/email/path/handle chunks before evidence; normalize curly apostrophes; handle English `'s` using the possessive stem/scoped rules (as Agent C tested) and downweight capitalized Latin names/loanwords in Cyrillic-dominant contexts. Add regressions for the examples above.

---

### H2 (High) — Shell/code protection and domain/file guards are incomplete and corrupt real tokens

**Code**
- `CODE_KEYWORDS` is a short hardcoded list and the keyword check only inspects the last word, only for ToRu: `crates/lng-core/src/engine.rs:90-171`, `644-646`. It recognizes bare `$ `, `> `, `const `, `echo `, `git `, `sudo `, etc., but not command positions after `cat`, `ls`, `curl`, `wget`, `grep`, `ssh`, `npm run`, `docker run`, `kubectl get`, etc.
- `looks_like_identifier` protects only a hardcoded TLD/extension list (`engine.rs:53-77`); every `.` is otherwise a physical `ю` key in `map_core` (`layout.rs:77-115`) and can be accepted by the unknown-target branch.

**Reproduction**
```
correction_context("ghbdtn", ToRu, "$ cat ", 0.0)   -> Some("привет")
correction_context("ghbdtn", ToRu, "$ curl ", 0.0)  -> Some("привет")
correction_context("ghbdtn", ToRu, "$ ls ", 0.0)    -> Some("привет")
correction_context("ghbdtn", ToRu, "$ grep ", 0.0)  -> Some("привет")
correction_context("ghbdtn", ToRu, "$ git commit -m ", 0.0) -> Some("привет")

correction_context("ghbdtn.eu",  ToRu, "", 0.0) -> Some("приветюуг")
correction_context("ghbdtn.us",  ToRu, "", 0.0) -> Some("приветюгы")
correction_context("ghbdtn.au",  ToRu, "", 0.0) -> Some("приветюфг")
correction_context("ghbdtn.sql", ToRu, "", 0.0) -> Some("приветюыйд")
correction_context("ghbdtn.db",  ToRu, "", 0.0) -> Some("приветюви")
correction_context("ghbdtn.cc",  ToRu, "", 0.0) -> Some("приветюсс")
correction_context("ghbdtn.gg",  ToRu, "", 0.0) -> Some("приветюпп")
```
(`$ `, `$ echo `, `const `, `Let ` are guarded; common command names are not. `.eu`, `.us`, `.au`, `.sql`, `.db`, `.cc`, `.gg` are real TLDs/extensions missing from `DOMAIN_TLDS`.)

**Why this matters.** In notes, chat, code editors, and the Notepad++ plugin (`examples/lng_npp.rs`), `$ cat ghbdtn`/`ghbdtn.eu`/`report.sql` typed in the wrong layout gets rewritten as Russian with the dot turned into `ю`. The user guide (`V9.md:30`, `README.md:39`) promises URLs/domains/paths/technical terms are left alone.

**Fix.** Make any internal dot with an alphabetic tail a domain/file guard regardless of TLD list (only treat a single trailing dot as sentence punctuation), and broaden/robustify the code/shell guard (or turn it off conservatively in the presence of shell/code context). Add tests for all cases above.

---

### H3 (High) — Acronym protection is dev-overfit, fails sealed, and rewrites many acronyms/punctuation variants

**Code and evidence**
- `PROTECTED_UPPER_ACRONYMS` (`engine.rs:79-84`) contains exactly the 15 uppercase Cyrillic acronyms used in dev `special_dev.tsv` `valid_technical_ru` (`БД, ВТБ, ИП, ИТ, МЧС, НИИ, ОГРН, ОГЭ, ООО, ПК, ПО, РИА, ТУ, ФИО, ФСБ`). The sealed suite contains `ИНН` and `ОС`, which are absent; `final-sealed-special.txt` and `evaluation.md:15,273,300-305` show 6 FPs (`ИНН`→`BYY` ×3, `ОС`→`JC` ×3), a **1.961%** subcategory FP rate, violating the stated per-subcategory `<0.1%` target (`evaluation.md:348`).
- Protection is checked on the raw token before lowercasing/punctuation stripping (`engine.rs:628-643`), so variants bypass it. The all-caps rule only requires `alt.known` (`engine.rs:344-349`), and the expanded slang lexicons make acronym-like strings known (`BYY`, `JC`, `HA`, `CCCH`, `LNG`, …). Probe outputs:

```
ТУ. -> NE.        ПК. -> GR.        ПО. -> GJ.        ИНН. -> BYY.
ОС. -> JC.        РФ. -> HA.        СССР. -> CCCH.    ДТП. -> LNG.
Огрн -> Juhy (empty context)        Инн -> Byy        ос -> jc
ДТП [The docs mention ] -> LNG      РФ -> HA         СССР -> CCCH
ГК -> UR          УК -> ER          ФЗ -> AP          ПФ -> GA
VS [Мы используем ] -> МЫ           TV -> ЕМ           US -> ГЫ
RU -> КГ          KZ -> ЛЯ          NPP -> ТЗЗ        FPS -> АЗЫ
DB -> ВИ          GB -> ПИ          HR -> РК          KB -> ЛИ
NS -> ТЫ          ECC -> УСС        KZ (empty context) -> ЛЯ
```
- Fixture conflict: dev main expects `Jq,`→`Ой,` (special-cased at `engine.rs:335-342,636-640`), dev special expects lowercase `jq` unchanged, and sealed `short_isolated` expects `jq`→`ой` (counted as a miss in `evaluation.md:321`). This is a cross-suite contradiction, not a generalizable protection rule.

**Fix.** Replace the dev-mined uppercase list with a general rule (e.g., all-caps tokens whose flip is not a high-frequency exact target word stay; exclude low-prior slang entries from the "known" proof used for all-caps; protect 2–4-letter uppercase tokens unless the target is a common word and context strongly supports it). Normalize case/punctuation before checking protections. Rebuild the technical fixtures independently of the protection list.

---

### H4 (High) — Unknown-word fallback overrides strong source context; valid Russian words become English nonsense

**Code**
- Unknown-target branch (`engine.rs:491-566`) accepts a target when its trigram is much better than the source even if target-language support is negative; the only negative-support guard is `support < -0.35 && diff_avg < need_avg + 0.30` (`engine.rs:544-546`). Floors were lowered using dev-special tokens (`engine.rs:28-47`, comments literally name `axolotl/duckdb/vmware/кедр`, `Frnfe -> Актау`, `qemu`).
- Normalized target hits (`score.rs:51-88`) can accept a non-word spelling as "known" and output the non-word (e.g., `geek` in Russian context → `пуул`, normalized from `пул`).

**Reproduction**
```
correction_context("аферу.", ToEn, "Насколько мне известно, он не был втянут в эту ", 0.0)
  -> Some("fathe.")
correction_context("Иуды,", ToEn, "Они, ", 0.0)
  -> Some("Bels,")
correction_context("geek", ToRu, "Я хочу сказать ", 0.0)
  -> Some("пуул")
```
The first two are exactly the sealed main `valid_ru` FPs listed in `final-sealed-main.txt` and `evaluation.md:15,296-297`; the second was not even in English context (context is Russian `Они, `). The user guide says "Valid source words ... are left alone."

**Fix.** Require non-negative (or explicit threshold) target context support for unknown-target conversions unless the target is an exact high-frequency lexicon word; never override strong source-language context on trigram difference alone. Do not treat normalized target forms as `known` for collision conversions unless the output itself is a lexicon word or the source is a stretched unknown (preserve the intended stretch case). Add valid-inflection/name tests in source context.

---

### H5 (High) — Auto-edit's key-run count is stale across mouse/caret moves within a control

**Code**
- `LENGTH` is updated only by keydowns in the low-level keyboard hook; there is no timestamp, mouse hook, or caret-move reset (`src/auto_edit.rs:158-217`). `on_key` uses whatever count is stored when Space arrives (`auto_edit.rs:185-191`).
- `auto_edit::cancel()` (which resets `LENGTH` and bumps serial) is called only from `enable` (`auto_edit.rs:132-144`) and on `EVENT_SYSTEM_FOREGROUND`/`EVENT_OBJECT_FOCUS` in `focus_track::hook_proc` (`src/focus_track.rs:1146-1147`). Mouse clicks, caret moves, and same-control selection changes do not call it; `EVENT_OBJECT_LOCATIONCHANGE` is only used for pill movement and witness checks (`focus_track.rs:1184-1212`).
- `attempt` trusts the stored count and takes the last `count` characters before the typed space (`auto_edit.rs:305-333,519-525`).

**Failure scenario (static code path; Windows runtime not available here).** Type any 6-character word (`abcdef`), then click at the end of a pre-existing `ghbdtn` word in the same Edit/RichEdit/browser field (a click within the already-focused control normally moves the caret via `EVENT_OBJECT_LOCATIONCHANGE`, which does not call `auto_edit::cancel`; `LENGTH` remains 6), then press Space. The Space hook queues count=6; the app inserts the space; `split_auto` sees last 6 chars `ghbdtn` preceded by whitespace; the engine returns `привет`; the pre-existing word plus the new space is replaced with `привет ` and the layout switches. The same happens after a mouse-driven paste or context-menu paste that does not bump `LENGTH`.

**Fix.** Reset `LENGTH` on `EVENT_OBJECT_LOCATIONCHANGE` for the focused input (caret moves), on any mouse click in the target process/thread, or use a bounded time window and verify the typed run started after the last focus/caret change. Add a Windows regression test for click-between-typing and space.

---

### H6 (Medium) — Kazakh/other-Cyrillic protection is only partial for shared-Cyrillic words/sentences

**Code**
- `is_specific_char` only detects Cyrillic letters outside the Russian alphabet (`crates/lng-core/src/kazakh.rs:7-17`); `context_is_kazakh` checks only the current sentence fragment (`kazakh.rs:19-31`); `is_protected_word` is a finite 340-word list (`kazakh.rs:33-381`).
- `correction_context` returns `None` only if `context_is_kazakh` or `contains_specific(token)` (`engine.rs:631-633`). A Kazakh word made only of shared Cyrillic letters and absent from the list is processed normally.

**Reproduction**
```
correction_context("ер", ToEn, "", 0.0)      -> Some("th")
correction_context("ер", ToEn, "Ол ", 0.0)   -> Some("th")
correction_context("ви", ToEn, "I think ", 0.0) -> Some("db")
correction_context("ти", ToEn, "I think ", 0.0) -> Some("nb")
correction_context("що", ToEn, "I think ", 0.0) -> Some("oj")
correction_context("де", ToEn, "I think ", 0.0) -> Some("lt")
```
`ер` is the ordinary Kazakh word for "man" and appears here in pure Kazakh context; the user guide explicitly claims "Kazakh text and other non-Russian Cyrillic text (including shared-Cyrillic words and sentence context) are left alone" (`V9.md:30`, `README.md:35,39`). For Ukrainian, only words containing `і/ї/є/ґ` trigger the guard; shared-letter words in mixed/bilingual lines can be rewritten.

**Fix.** For ToEn, require positive Russian target evidence (not just absence of specific letters) before changing source-Cyrillic tokens, and expand the shared-Cyrillic protection/lexicon (or abstain on unknown shared-Cyrillic words in ambiguous context). Test `Ол ер`, shared-letter Ukrainian/Kazakh phrases, and mixed-language carriers.

---

### M1 (Medium) — Glass freshness: TTL renewal, fade scheduling, and missing invalidation vs documentation

**Code**
- `Backdrop::extend` resets `captured_at = now` and `retention = 1.0` for the entire frame on every leading-strip refresh (`src/backdrop.rs:454-496`, specifically `492-493`). `next_deadline` is `captured_at + 480 ms` (`backdrop.rs:229-234`), and `present::sync_backdrop_timer` re-arms the one-shot timer to that deadline after each move (`src/present.rs:1659-1692`). Old cells that remain inside the map therefore receive a new 480 ms lifetime on every extension; continuous/slow movement that triggers strips more often than every 480 ms can keep video/canvas pixels stale longer than the advertised lifetime. Existing test `backdrop.rs:1098` asserts `captured_at` is updated by `extend`.
- On a stationary pill, no animation timer runs once settled (`present.rs:1638-1657`); the backdrop timer is armed at `captured_at + 480` (`1659-1683`), not at `384 ms`. `retention` is only recomputed inside `draw_once`/`prepare` (`backdrop.rs:289-299`), so the "fades its baked contribution during the final 96 ms" claim (`V9.md:42`, `README.md:47`) is false on a stationary pill: it stays at retention 1.0 and jumps to live material when the 480 ms timer fires. (`frame_retention` itself is correct at `backdrop.rs:156-164`.)
- The docs claim "Foreground, window move/hide/show and scroll/content-scroll events invalidate the map earlier" (`V9.md:42`, `README.md:47`). In code, invalidation is queued only for scroll/content-scrolled events (`focus_track.rs:1058-1060,1150-1168`) and foreground (`focus_track.rs:1216-1218`); ordinary active-window moves/show are not routed to `present::invalidate_backdrop()` (location-change handling at `focus_track.rs:1184-1212` only tracks caret/witness).
- Minor: `leading_strip` adds a 4-cell margin and shifts the map ahead of the viewport by that amount, leaving up to ~4 cells of live fallback at the trailing edge during motion (`backdrop.rs:429-452`).

**What is good.** Stationary stale pixels are dropped at 480 ms; frame capture checks own-overlay overlap, monitor containment, display affinity, and rechecks foreground after read (`backdrop.rs:367-414`); GDI/DIB handles are released on all paths (`read_map`/`layered_update`); a failure path hides rather than leaving stale pixels (`present.rs:332-348`); premultiplied alpha `over()` and `channel <= alpha` invariants are covered by tests (`glass.rs:204-244,470-513,615-686`); ULW suppression publishes hit metadata only after `UpdateLayeredWindow` succeeds (`present.rs:1490-1535`); timers are killed on hide/release (`present.rs:1259-1287,1661-1696`).

**Fix.** Track per-cell capture generation/time or never refresh old cells' timestamps; schedule a 384 ms fade-start wake that redraws fade frames (or drop the 96 ms fade claim for stationary pills); add window-move/show invalidation; correct docs.

---

### M2 (Medium) — Benchmark reporting: sequential session carry-over as primary, stale/contradictory documentation

**Verified benchmark integrity facts**
- `special_dev.tsv` counts: 12,601 rows, 0 duplicate rows/content keys; `informal_dev.tsv` 4,425 rows, 0 duplicate row keys, 4 duplicate context triples; `eval_dev.tsv` 88,000 rows (12 duplicate full rows / 1,153 duplicate context triples — disclosed in `evaluation.md:330`).
- Dev duplicate/content overlap across main/special/informal is 0 (content key `dir,token,expected,before,after`).
- Special dev unknown categories have 0 lexicon leaks; transliteration dev has 0 known-EN tokens and 0 physical-flip RU lexicon hits (independent FNV-1a/lex checks). Source exports, train lexicon hashes match notices/methodology. Dev outputs reproduced byte-identically (sequential and fresh) with a binary whose SHA-256 matches `evaluation.md`.
- Final-sealed aggregate files are internally consistent with `evaluation.md` (main 28/39/2, special 4/8/6, informal 9/4/0 sequential). I did not inspect sealed raw rows or the run transcript; sealed isolation relies on the freeze hashes/docs and git history (source unchanged since `b686302`).

**Concerns**
1. **Session carry-over is an evaluator artifact.** `lng-eval` keeps one `Session` for the whole file (`crates/lng-core/src/bin/lng-eval.rs:93-116,202,224-227`) and updates it after every row; the suites are grouped by category/language. Sequential vs fresh-session results differ materially (`evaluation.md:281-288`):
   - main dev 99.88% vs 97.34% recall; sealed 99.86% vs 97.21%
   - special dev 99.84% vs 98.68%; sealed 99.72% vs 98.37%
   - informal dev 99.37% vs 96.69%; sealed 99.42% vs 97.04%
   - main dev len-1 recall 99.97% seq vs 78.10% fresh (devlog:32-34); sealed len-1 99.88% vs 75.87% (`evaluation.md:143`).
   `evaluation.md:9,39` labels sequential as primary; v8.1 has no session prior, so headline improvement includes cross-row state. Fresh-session is the defensible independent-row metric and should be primary, with sequential reported only as an ordering-sensitive simulation (and production's cross-app session is itself a source of FPs, C1).
2. **Dev-specific tuning/overfit.** Engine comments cite dev-special tokens (`engine.rs:29-39`), engine unit tests hardcode the same dev unknown pairs (`engine.rs:1135-1151`), and the dev technical acronym list exactly matches `PROTECTED_UPPER_ACRONYMS` (H3). Dev tuning is disclosed, but the resulting 0-FP dev special is not evidence of generalization.
3. **Stale/inconsistent docs.** `docs/benchmarks/methodology.md:346-370` still reports 22 tests and the pre-freeze `special_dev` 40-FP / 99.35% result as "current build", contradicting its own §9 and `evaluation.md`. `docs/V9-DEVLOG.md:24` still quotes the pre-fix 12,987-row / 49.78% special baseline next to updated totals; `:86` says 22 tests; `:90` says retries 10/30/50 ms (code is `[4,12,24]`, `auto_edit.rs:35`); `:133` says "No final v9 recall/precision/FP numbers yet". `README.md` and `V9.md` contain overclaims listed in C2/H2/H6/M1/L1.
4. Evaluator metric formulas themselves are correct (recall = correct/targets, precision = correct/changed including FPs, FP rate = fp/valid; verified from `lng-eval.rs:27-59,227-260` and independent recount on dev). No measurement fraud found.

**Fix.** Make `--fresh-session` (or per-document reset) the primary benchmark number, label sequential as an order-dependent ablation, reconcile v8.1 comparisons, remove stale sections/duplicate obsolete tables, and regenerate docs from the frozen outputs.

---

### M3 (Medium) — Windows integration residual risks and test gaps

**Verified strengths (static + Windows-target check)**
- **No clipboard/Enter/network/logging/history**: no `OpenClipboard`/`SetClipboardData`, no network APIs, no text logging or persistence; hook always calls `CallNextHookEx` and passes input through; SendInput batch uses only Shift+Left and Unicode units (`auto_edit.rs:634-657`); native path uses `EM_REPLACESEL` (`auto_edit.rs:593-618`). `main.rs` manifest is `asInvoker` PerMonitorV2 (`assets/lng.manifest`).
- **Password/read-only/KZ guards**: layout pair accepts only standard 0x409/0x419 and verifies key maps via `ToUnicodeEx` (`src/correction.rs:30-106`); `apply` rejects native read-only/password styles, console/Cascadia/Scintilla/practice classes (`auto_edit.rs:427-444`); `attempt` requires explicit non-password and explicit editable evidence (`auto_edit.rs:470-503,563-568`); `editable(None,None)` is false; focus/range/selection/text re-verified immediately before replacement (`auto_edit.rs:532-545`); practice and NPP check read-only/UTF-8/doc/caret/anchor before edit (`practice.rs:117-220`, `examples/lng_npp.rs:209-320`).
- **Manual Pause**: `VK_PAUSE` with no modifiers, opt-in preference check, manual bit `1<<(usize::BITS-1)` round-trip tested; `Check.valid` checks serial, 500 ms age, foreground/input/layout, and held mouse/modifier keys (`auto_edit.rs:27-31,44-56,220-269`); Pause passes through. Manual replacement preserves width and omits appended space. No serial collision found (base serial masked; manual flag separate).
- **Focus/positioning**: cursor fallback removal, anchor plausibility/containment/freshness checks (`pill_geom.rs:423-552`, `focus_track.rs:913-943`), virtual-child reclassify, stale timestamp/foreign-event guards, sticky hysteresis, overflow-safe placement (`pill_geom.rs:125-211`), display-change validation (`present.rs:277-299`) and tray-menu hide-before-menu (`tray.rs:274-325`) all look implemented and tested. `WM_NCHITTEST` uses 32-bit `GetCursorPos` first (`present.rs:2418-2436`).
- **No unsafe/thread-safety defect found** in the statics reviewed: `SERIAL`/`PENDING`/session use atomics/mutex; hook thread vs UIA worker mailboxes are mutex/serial checked; `HIT` snapshot is UI-thread-only with acquire/release; COM/UIA objects are RAII; `SafeArrayDestroy`/`Unlock` balanced; `Hook`/`Timer` cleanup paths reviewed.

**Residual concerns**
1. **F3/C2 and H5** are Windows-side corruption paths in the auto/practice/plugin token pipeline.
2. **UIA worker blocking**: `wake_uia`/`join_uia` (`focus_track.rs:1313-1362`) posts and joins with no timeout; COM/UIA provider calls in `resolve`/`classify`/`attempt` have no overall deadline (Scintilla queries use 12 ms `SendMessageTimeout`, native edit messages 30 ms each, but UIA COM calls can hang on a bad provider). A hung provider can stall classification and block application exit in `join_uia`. `auto_edit::apply` still sleeps 4+12+24 ms on the UIA message loop (`auto_edit.rs:450-468`) and can issue several 30 ms native messages; worst case exceeds the 80 ms hide timer (noted as residual in `docs/V9-DEVLOG.md:114`). Make correction/retries stepwise and add a bounded shutdown/timeout strategy.
3. **Replacement race (acknowledged)**: UIA native/SendInput path verifies selection/text/focus before sending but cannot atomically verify after `SendInput`; provider mishandling or a focus change between final check and input dispatch can misplace the edit. Docs disclose this (`V9.md:27`). Consider a post-edit selection/text verification and rollback/abort where provider permits.
4. **Browser tab-switch (H14)** remains unaddressed (`focus_track.rs` has no tab-switch/Alt+Tab revalidation beyond focus/foreground events; devlog acknowledges it).
5. **Plugin tests unexecuted**: `examples/lng_npp.rs` has 3 tests; CI runs only `--bin lng` (129 tests), so plugin logic is compiled but its unit tests never run. Plugin also updates `SESSION` before final verification/replacement succeeds (`examples/lng_npp.rs:279-280`), and relies on Scintilla-specific constants/undo handling with no automated behavioral test.
6. **Wakeup leak**: a `V_MAYBE` classification with no positive native caret calls `arm_hide(true)` (`focus_track.rs:268-275,738-754`), which keeps the witness and leaves the 24 ms `TIMER_LAYOUT` polling running while `TEXT_KNOWN` is false; `stop_watching` only runs in `drop_witness`/shutdown (`switch_layout.rs:244-249`). The performance report's statement that the poll runs only while a text field is authorized is therefore not strictly true for retained-witness uncertain fields.

---

### L1 (Low) — Eligibility/length and Unicode punctuation inconsistencies

- V9/README say "Eligible words are 1–33 characters" (`V9.md:22`, `README.md:35`), `Run`/hooks allow 33 (`engine.rs:683`, `auto_edit.rs:28`), but `layout::map_core` rejects `len > 32` (`layout.rs:116`). Probe: 32-char wrong-layout word → corrected; 33-char → `None`. Also `correction_context` accepts token char count ≤33 before suffix handling (`engine.rs:625`).
- Unicode ellipsis `…` and em dash `—` are not in `PUNCT_SUFFIX` (`engine.rs:569`), so `ghbdtn…`/`ghbdtn—` are not corrected (safe miss, but docs imply punctuation preservation; consider supporting them as suffixes).
- Single-letter ToRu `punct_keys` path currently allows `.`→`ю` etc.; C2 fix should include a 33-char consistency test.

---

### L2 (Low) — Docs, provenance, packaging, and legal hygiene

- Stale/inconsistent docs listed in M2; `docs/benchmarks/short-word-context-analysis.md` and `docs/benchmarks/performance.md` contain local scratch paths (flagged in release checklist:90; more than the three cited). `docs/V9-DEVLOG.md:137` says no v9 evidence directory exists, while untracked `v9-evidence/` (5 PNGs) and `tools/render_preview/` appeared during review; the tool's own docstring says these are **synthetic offline previews**, not Windows desktop/DirectWrite capture, so they are not interactive Windows evidence. Release checklist:40/89 still lists interactive Windows verification as pending.
- `docs/release/v9.0-release-candidate.md:44-70` records CI run `50389346930`, 129 Windows + 32 core tests, archive sizes/SHA-256; I could not independently verify CI/artifact hashes from this Linux workspace (no artifact present). Workflow YAML and scripts look consistent (`--locked`, tests, build, package, checksum verification, absolute-path remap check, pinned action SHAs).
- No top-level `LICENSE`; project-owner decision pending (checklist:41). Notices attribution and crate versions match `Cargo.lock`; source hashes in notices/methodology match the data files I hashed; data table sizes/entries match `build_stats.txt`.
- `THIRD-PARTY-NOTICES.txt` credits Tatoeba/CC0/Switch Please/crates appropriately; no secrets or non-doc absolute paths found. `tools/build_*` are stdlib-only; no runtime Python/Node needed; `lng-eval` and tools are not packaged.

---

## 3. Explicit answers to the requested focus questions

- **False positives (engine):** Not under control outside the suites. Critical: sentence-start/session ToEn collisions (C1); High: URL/possessive context (H1), brackets/quotes/semicolon/ellipsis (C2), domains/shell args (H2), acronyms (H3), unknown fallback in strong source context (H4), shared-Cyrillic Kazakh/Ukrainian (H6). On the benchmark's natural Tatoeba dev distribution, FPs are 0/main and 0/special dev; sealed has 8 FPs (2 main valid_ru + 6 technical_ru), which matches the committed outputs. The user-facing "valid source words are left alone" claim is only true for the tested token set.
- **Short-word ambiguity:** Internally consistent thresholds, but ambiguous by construction: isolated 1–2-char collisions abstain without context; fresh-session len-1 recall is ~76–78% (vs 99.9% sequential); with context, common short words correct (e.g., `z`→`я` in Russian context). The asymmetry is that valid short Russian collisions are aggressively flipped by previous-sentence/URL/session context (C1/H1) and valid English words after possessive contexts (H1). Single-letter Latin `c/d/e/...` as context is scored +0.5 Russian (`context.rs:84-96`; probe `analyze_context("c ") = +0.50`), another context-quality defect.
- **Slang / informal:** Dev/sealed informal suites show 0 FPs and ~99% recall, but overlap disclosure is honest: ~69.9%/69.6% dev and 65.7%/66.5% sealed expected words come from training slang lists (evaluation.md:338). Outside the lists, code-switch false positives occur: 44 of 2,152 unique EN slang entries flipped under the single Russian carrier `Я хочу сказать ` (e.g., `geek`→`пуул`, `keys`→`луны`, `xfce`→`часу`, `reels`→`кууды`, `ofc`→`щас`), and 32 of 4,833 unique RU slang entries flipped under `I want to say ` (e.g., `щас`→`ofc`, `еще`→`tot`, `ок`→`jr`). Some are inherent code-switch ambiguity, but outputs like `пуул` are normalized non-words (H4).
- **Leakage / dataset integrity:** Dev/special/informal dev structural checks pass: 0 special duplicates; 0 unknown lexicon leaks; 0 transliteration lexicon/flip leaks; 0 content overlap among main/special/informal dev; source/train-lexicon hashes match notices. Main dev has 12 duplicate rows / 1,153 duplicate context triples (disclosed in `evaluation.md:335`). Sealed raw data was not opened; committed aggregate sealed outputs match the report. The main integrity concern is not sealed leakage but **evaluation state leakage**: sequential `Session` carry-over inflates primary recall and is not matched by v8.1 (M2), and dev-overfit hardcoded acronym protections (H3).
- **Text corruption:** Critical via C2 (quotes `"ghbdtn`→`Эпривет`, `[ghbdtn]`→`хприветъ`, `ghbdtn;`→`приветж`, `...`→`ю..`), C1 (common Russian words → `Yt`/`Vs`/`Z`), H2 (`ghbdtn.eu`→`приветюуг`, `$ cat ghbdtn`→`привет`), and Windows H5 (Space after click can rewrite pre-existing text). Width/UTF-16 invariance for accepted outputs is correctly enforced (`auto_edit.rs:294-303,519-525`; practice replacement; plugin char-count/byte-target); case handling is mostly correct except punctuation being treated as caseable letters. No clipboard/Enter injection.
- **Races / unsafe:** Static review found no obvious data race in atomics/mutexes, and hook/UIA/timer/serial handoffs are well structured. Residual: pre-`SendInput` check-to-dispatch window (documented), UIA COM blocking/join without timeout (M3), retry sleeps on UIA worker (M3), stale `LENGTH` across mouse/caret (H5), and `auto_edit::apply` first sleeps before attempting (4/16/40 ms total) which is a latency/flash risk. No `unsafe` UB found in reviewed code; `Drop`/handle cleanup paths look balanced.
- **Resource leaks:** Static checks indicate proper cleanup: hooks unhooked (`auto_edit.rs:146-154`, `focus_track.rs:1101-1122`), timers killed on hide/release (`present.rs:1259-1287,1638-1712`, `focus_track.rs:738-762`), GDI DIB/DC/brush releases (`backdrop.rs:404-409,559-648`; `present.rs:2145-2200`), COM/UIA/WIC/D2D RAII, SafeArray destroy/unaccess, tray/WM_DESTROY/shutdown ordering, Presenter Drop stops timers and removes UISettings handler. Residual wakeup issue: 24 ms layout poll during retained-witness `V_MAYBE` (M3); UIA provider call hangs can block shutdown. `practice::open` error path can leave root window alive until process exit (process terminates immediately; cosmetic).
- **Frozen glass:** Partially fixed, not fully as documented. Stationary pill drops stale pixels at 480 ms via one-shot timer and hides on redraw failure; own-overlay/monitor/affinity checks and premultiplied compositing are sound; ULW suppression/hit publication order is sound. Violations: stationary last-96 ms fade is never rendered (M1), leading-strip extension renews the whole frame's 480 ms lifetime allowing older-than-TTL pixels while moving (M1), and window move/show do not invalidate (M1). Capture grid/cell cap (~1 MiB), display-affinity block, one-monitor restriction, and handle cleanup are implemented.
- **Positioning:** Pure geometry is strong: i64/saturating placement, empty/negative/oversized work handling, sticky hysteresis with clearance, overflow-safe anchor validation, monitor/host containment, freshness checks, cursor fallback removed, 32-bit `GetCursorPos` hit-testing with signed 16-bit fallback, display-change validation, tray-menu hide. Remaining: browser tab-switch/Alt+Tab revalidation absent (devlog acknowledges), H5/TTL invalidation gaps affect visual anchor freshness, no interactive multi-monitor/DPI runtime evidence.
- **Compatibility / Windows:** `cargo check` for `x86_64-pc-windows-msvc` passes; standard 0x409/0x419 pairing verified at runtime only in CI claim; KZ explicitly skipped; password/read-only/nonstandard classes skipped. Multiple layouts with same low word (e.g., two Russian variants 0x0419) cause `correction::pair` to return `None` because it requires a unique counterpart (`correction.rs:74-88`) — conservative but a real compatibility limitation for multi-variant installs. No interactive verification of Edit/RichEdit/Edge/Qt/Notepad++ on Windows in the repo (pending checklist).
- **Privacy/security:** Clean overall: no clipboard, no network, no typing-history storage, no logs, transient context, only f32 session prior, registry limited to `HKCU\Software\LngPill` dwords and optional `Run\Lng` autostart path, no elevation (`asInvoker`), password/read-only checks conservative, plugin checks UTF-8/read-only/tray-enabled. Caveats: session prior is global across apps/docs (correctness + cross-app state; C1); `GetWindowDisplayAffinity` failure fails open in capture (`backdrop.rs:400-403`); screen color map is in memory only (not written); UIA text ranges read transiently but not scrubbed from process memory; no telemetry.
- **Test completeness:** 164 `#[test]` functions exist: core 32 (engine 17, context 5, score 4, layout 2, kazakh 2, translit 1, tables 1); root bin 129 (present 22, pill_geom 20, backdrop 15, focus_track 15, correction 12, auto_edit 10, layout_codes 10, switch_layout 10, glass 6, render_proof 3, tray 3, accent 2, practice 1); plugin 3 (not run by CI). Missing critical regression tests: (1) ToEn sentence-start after English/newline and empty-context negative session prior; session reset on focus/doc; (2) URL/email/possessive/loanword context; (3) punctuation/bracket/quote/ellipsis tokens end-to-end in auto_edit/practice/plugin token extraction; (4) shell/code command variants and real-TLD/extension guard; (5) acronyms with punctuation/case/unseen Russian and Latin technical acronyms in Russian context; (6) shared-Cyrillic Kazakh/Ukrainian; (7) unknown fallback in source-language context + normalized target non-word; (8) auto `LENGTH` reset after mouse/caret move; (9) leading-strip TTL renewal, stationary 384 ms fade wake, window move/show invalidation; (10) plugin tests in CI and Windows runtime tests for Pause/selection/UIA paths.

## 4. Verified vs unverified

**Independently verified**
- Frozen source hashes/tables; core 32/32 tests; Windows-target `cargo check` compiles `lng` + `lng_npp`; `lng-eval` release binary hash matches recorded `202e93…`.
- All six DEV evaluation outputs reproduced byte-for-byte with exact repo hashes; dev row counts/categories/duplicates; unknown/transliteration lexicon filters; cross-suite dev content overlap; dataset/source hashes; notices crate versions; packaging/CI scripts read; manifest asInvoker; privacy static checks; core probe findings C1–C2/H1–H4/H6/L1 and session simulation.
- Final-sealed aggregate output consistency with `evaluation.md` (not raw sealed rows).

**Not verified**
- Raw sealed TSV contents and the claim that no sealed data influenced pre-freeze tuning (relies on hashes/git history/Agent F report; source unchanged since freeze commit).
- Any live Windows behavior: hook/UIA/replacement/Pause, password/read-only runtime, glass rendering/DPI/multi-monitor, practice/plugin in Notepad++, CI run `50389346930`/artifact bytes/checksums, real Windows latency/memory/handle numbers, interactive evidence (only synthetic untracked PNGs exist).
- PowerShell scripts execution, top-level licensing decision.

## 5. Prioritized recommendations

**Must-fix before stable release**
1. **C1:** stop previous-sentence/session-only evidence from satisfying ToEn collisions; scope/reset session by focus/document; add regressions for the exact probes.
2. **C2:** fix token boundaries/punctuation-key acceptance across engine + auto_edit + practice + plugin; reject pure-punctuation tokens and punctuation-key unknown outputs; preserve quotes/brackets/semicolons/ellipsis; add end-to-end tests.
3. **H1/H2:** URL/email/handle/possessive context handling; structural domain/file-extension guard (all TLDs) and robust shell/code context guard.
4. **H3:** remove dev-fixture-derived acronym whitelist dependence; general all-caps/technical/acronym rule; exclude slang from acronym-known proof; resolve `jq` cross-suite conflict.
5. **H4:** require target-language support for unknown-target conversions; do not let unknown fallback rewrite valid source-context words; ensure outputs are real words.
6. **H5:** reset auto-edit run count on mouse/caret changes or time/position-validate; Windows regression test.
7. **H6:** protect shared-Cyrillic Kazakh/Ukrainian words/sentences (require positive Russian target context; expand coverage).
8. **M1:** fix leading-strip TTL semantics, schedule stationary fade wake or remove fade claim, add window move/show invalidation.
9. **M2:** make fresh-session primary, reconcile docs/stale numbers/retry timings/claims; regenerate authoritative docs from frozen outputs.

**Nice-to-have / after fixes**
- M3 UIA timeouts/stepwise retries/shutdown bounds; browser tab-switch revalidation; run plugin tests in CI; multi-layout-variant compatibility; 33-char consistency/Unicode ellipsis; `GetWindowDisplayAffinity` fail-closed; remove scratch paths; add LICENSE decision; record true interactive Windows evidence and validate CI artifact/hashes; add adversarial fixtures to the permanent suites without tuning on sealed data.

## 6. Overall verdict

**Conditional no-go for a stable v9.0 release until the Critical/High engine and auto-edit corruption findings are fixed (or explicitly accepted with matching user-facing warnings and rollback).** The release candidate is much stronger than 8.1 on the curated benchmarks, the evaluation is reproducible and mostly transparent about residual dev/sealed failures, and privacy/focus/timer engineering is commendable. But the independent probes demonstrate realistic false rewrites of ordinary Russian/English prose, punctuation, URLs, domains, commands, and acronyms that the held-out suites do not catch, and the Windows stale-run-count and punctuation-key paths would amplify them in real editors. Treat the current state as an RC for further hardening, not a "wrong rewrite costs the sentence, so we are conservative" release claim.
