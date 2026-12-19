# LNG v9 — Independent Review Round 3 Addendum (Final Round-3 Micro-Fix Verification)

Reviewer: Agent J3 (fresh independent reviewer; not involved in implementation)  
Date: 2026-12-19  
Repository: `lng` working tree (branch `feature/lng-v9-intelligent-correction`), HEAD `d7646d7` + final round-1/2/3 fixes.  
Reviewed core identity: manifest SHA-256 `7f24eae0f52f365bf8091c192619012a6b376f57af0b61ed52795687f8ef6b4c` (19 files; matches refreshed `evaluation.md`/`methodology.md`/`review-fixes-verification.md`); changed from round-2 snapshot: `engine.rs 923e0e3c…`, `score.rs 5306638b…` (other core hashes unchanged).

I did not edit source/config/tests or existing docs, and did not read or evaluate sealed raw TSV. I wrote only this addendum and temporary probes in a scratch directory outside the repository.

## Verdict

**Final round-3 micro-fix verified: R3-1, R3-2 (required abbreviations), R3-3 prompts, R3-4, and R3-5 are resolved.** The two inline Russian shell-prose probes from R3-3 (`"Мы запустили ssh "`, `"Выполни cat "`) remain unguarded by design/known residual and are now correctly documented as the only 2 failures (387/389). **Previous verdict — Ready for v9.0 release candidate with documented limitations — still stands.** The refreshed evaluation honestly discloses that final round-3 sealed informal fresh-session recall is **94.93%** (below the ≥95% target; sequential 95.46% passes), 0 FPs, and that the sealed run is non-blind; release owner should explicitly accept that documented recall miss.

## R3 micro-fix status

| Item | Status | Independent evidence (current core copy in a temporary scratch directory outside the repository) |
|---|---|---|
| **R3-1** punctuation-key wrapper/partial/normalized corruption | **Resolved for reported cases; no regression found** | All 36 negatives (18 tokens × empty/Russian context) return `None`: `"[jhjij.`, `[[jhjij`, `'gjcnb;tybt`, `;yj`, `gjy;bvf.`, `((ghbdtn))`, `"'ghbdtn`, `..`, `[[jhji`, `'[jhjij.`, `"gjcnb;tybt`, `"nf,kbw`, `"gj;fkeqcn`, `[vty`, `[hf,j`, `gjv;bvf.`, `hf,,jnf`, `;fyf;jpty`. Additional variants (`((ghbdtn))`, `({[ghbdtn]})`, `''ghbdtn''`, `[[ghbdtn]]`, `ghb;dtn`, `gh'bdtn`, `ghbd'tn`, `((jhjij))`, `{{jhjij}}`, `<<jhjij>>`, `'jhjij'`, `"jhjij"`, `vk\``, `t\`\``, `t~~~`) return `None`. All 15 required positives pass: `[jlzxbv→ходячим`, `gjcnb;tyb..→постижению.`, `,f[dfkmcndf.→бахвальства.`, `:fyfjpty→Жанаозен`, `{hjvnfe→Хромтау`, `cgfcb,j→спасибо`, `k.,k.→люблю`, `[jhjij→хорошо`, `{jhjij.→Хорошо.`, `ghbdtn...→привет...`, `to\`→ещё`, `t\`→её`, plus `GHBDTN→ПРИВЕТ`, `РУДДЩ→HELLO`, `DTXTH→ВЕЧЕР`; `jq→None`. Suffix runs `ghbdtn??`/`ghbdtn!!` preserve punctuation (`привет??`/`привет!!`). |
| **R3-2** abbreviation variants | **Resolved for required cases; one minor pre-existing variant remains** | `ндфл/Ндфл/НДФЛ`, `рсфср/Рсфср/РСФСР`, `фз/Фз/ФЗ`, `мгу/Мгу/МГУ` all `None` in empty, English, and Russian contexts; broader 249-probe set 247 pass. Only lowercase/Title `пп`/`Пп` in English context still map to `gg`/`Gg` (empty/Russian `None`; uppercase `ПП` protected; identical in the old pre-micro-fix core, so not a regression and not in the R3-2 required list). |
| **R3-3** prompt/REPL guard | **Resolved for prompts; 2 documented inline gaps remain** | `(venv) user@host:~$ `, `(venv) user@host:~$ ls `, `~/projects$ `, `~/ $ `, `>>> `, `>>> print(`, `λ ` plus earlier `PS>`/`C:\>`/`user@host:~$`/`[user@host dir]$`/`PS C:\Users\foo>` all guard `ghbdtn` → `None` (12/12). Inline Russian shell prose `"Мы запустили ssh "` and `"Выполни cat "` still return `Some("привет")`; this matches the documented 2 failures and is a safe guard gap (no valid-word corruption, absent from benchmark suites). |
| **R3-4** `$5` probe / doc attribution | **Resolved and accurately described** | `correction_context("ghbdtn", ToRu, "The price is $5 and ", 0.0)` now returns `Some("привет")`; `"Цена $5 и "` and `"// "` still return `Some("привет")`. Refreshed docs list probe #65 (`$5`) PASS, R3-4 rows 377–379 PASS, probe totals 387/389, and describe the remaining two as the inline `ssh`/`cat` guard gaps; no stale “shell/currency guard” attribution remains. |
| **R3-5** `Иуде`/`Иуду` | **Resolved** | Empty-context `Иуде`, `Иуду`, `иуду` → `None`; contextual lowercase `"Please make certain your seat иуде"` → `Some("belt")` (Title `Иуде` in same context → `Belt` as capitalization dictates). H4/C1 protections remain: `аферу.` (RU context), `Иуды,`, `geek` in Russian context, and all C1 `Я/Мы/Ты/Вы/Не` sentence-start/prior probes `None`. |

## Probe / build results

- **Core unit tests:** `cargo test --locked --offline --manifest-path crates/lng-core/Cargo.toml --release` → **60 passed, 0 failed**.
- **Manifest:** recomputed sorted `sha256  path` manifest over 19 files = `7f24eae0…f8ef6b4c`, matching docs.
- **Prior 222 probes:** re-ran all round-1/round-2 rows against the current core; every documented expectation matches. The only behavioral change is H2 `$5` now `Some("привет")` instead of `None` (intended R3-4 fix). C1 15/15, C2 19/19, H1 12/12, H2 20/20, H3 71/71, H4 4/4, H6 6/6, L1 5/5, N1 24/24, N2 20/20, N4 9/9, N5 9/9, N6 8/8.
- **Fresh variants:** wrapper/quote/partial variants all `None`; no new corruption or FP introduced. Pre-existing (identical in old core, not micro-fix regressions): `пп`/`Пп` in English context → `gg`/`Gg`; bare `jhjij` → `орошо`; `;f[hjvfnf` → `жахромата`; `vtyz..` → `меняю.` (trailing-punctuation ambiguity).
- **Docs consistency:** refreshed `evaluation.md`/`methodology.md`/`review-fixes-verification.md` agree with the micro-fix (60 tests, manifest `7f24eae0…`, 387/389 breakdown 152/152 + 70/70 + 165/167, R3-1 51+6, R3-2 88, R3-3 7/9 with 2 failures, R3-4 3/3, R3-5 10/10, fresh-primary/non-blind labels, 32-letter-core wording, sealed informal fresh 94.93% disclosed). Per-probe table rows 65 and 377–389 are PASS.

## Remaining items

- Two R3-3 inline Russian shell-prose probes (`"Мы запустили ssh "`, `"Выполни cat "`) still correct `ghbdtn`; documented safe guard gaps (non-blocking, no benchmark coverage).
- Minor pre-existing lowercase/Title `пп`/`Пп` English-context variant (`gg`/`Gg`); uppercase `ПП` safe.
- Sealed informal fresh-session recall 94.93% <95% target (non-blind sealed; 0 FPs; sequential 95.46% passes) — explicitly flagged in refreshed docs; release owner should accept/document.
- Release Steward items from round-3 §5 remain applicable if not already completed by concurrent doc/CI updates: stale README/V9 1–33 & glass wording, DEVLOG/release-checklist `b686302` metrics/tests/artifacts, performance/short-word historical labels and local scratch paths, synthetic `v9-evidence/` labeling, missing top-level `LICENSE`, CI/artifact rerun, Windows interactive evidence.

**Bottom line:** The final micro-fix closes the substantive round-3 findings without regressions in the prior probe sets or core tests; with the refreshed, honest documentation and the remaining known/documented limitations, the candidate remains **ready for v9.0 release candidate** progression (not yet an unconditional stable release).
