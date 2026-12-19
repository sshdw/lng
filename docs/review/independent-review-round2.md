# LNG v9 — Independent Review Round 2 (Post-Hardening Verification)

Reviewer: Agent J (independent; not involved in implementation)  
Date: 2026-12-18  
Repository: `lng` working tree (branch `feature/lng-v9-intelligent-correction`), HEAD `d7646d7` + uncommitted post-review hardening fixes.  
Reviewed source identity (working tree, snapshot with identical hashes): `engine.rs 13ac5bee…`, `context.rs c01d6266…`, `kazakh.rs c4dfed9b…`, `layout.rs d4bd0c4a…`, `tables.rs 510040e2…`, `score.rs e3ffa95d…`, `auto_edit.rs 2075dba3…`, `focus_track.rs 27cae997…`, `backdrop.rs e06c7191…`, `glass.rs fab3c8a0…`, `correction.rs 71c74748…`, `examples/lng_npp.rs 91566e39…`.

I did not edit source/config/test/docs other than adding this report. I did not read or evaluate sealed raw TSV files. I ran my own probe harness outside the repo (linked to a clean copy of the working-tree core), the worktree `lng-eval` release build (SHA-256 `2bf9a33d59c8aa31f50b60bc84b9c1f63e3d45bf263641923cc26e9323e230cb`, matching `evaluation.md`), `cargo test --manifest-path crates/lng-core/Cargo.toml --release` (**49/49 passed**), and `cargo check --locked --offline --release --target x86_64-pc-windows-msvc --bin lng --example lng_npp` (**passed, no warnings**; compile/type-check only, no Windows runtime).

Concurrent updates appeared during this review: `docs/benchmarks/evaluation.md`, `methodology.md`, `v9-dev-*`, `post-hardening-sealed-*` and `review-fixes-verification.md` were updated by Agent F/Steward. My independently produced DEV outputs with `--errors 50` are **byte-identical** (SHA-256) to the repo's `v9-dev-*.txt` files; post-hardening aggregate output hashes match `evaluation.md`. `README.md`, `V9.md`, `docs/V9-DEVLOG.md`, and `docs/release/v9.0-release-candidate.md` were **not** updated to the hardened results at review time.

## Verdict

**No-go for v9.0 RC in the current working tree (conditional path to readiness).** The first-round Critical C1/C2 headline reproducers are fixed, the first-round protection/context/glass/Windows changes are largely implemented and compile, and the updated evaluation is unusually honest about the non-blind sealed re-evaluation and the sealed-informal fresh recall target miss (94.88% < 95%). However, adversarial probes still find **real text corruption in the core punctuation-key path**, a **new empty-context single-letter false-positive regression**, and **over-broad guards that materially cut recall** (including breaking legitimate wrong-layout English recovery such as `рук`→`her` and `He`), plus residual H2/H3/H4 cases. The "152/152 probes" verification is a narrow subset, not evidence that the classes are closed.

---

## 1. First-round finding status

| Finding | Status | Evidence / notes |
|---|---|---|
| **C1** sentence-start/session collisions | **Resolved** | Required probes all `None`: `Я/Мы/Ты/Вы/Не` after `"I know. "`, `"Hi!\n"`, `"Hello. "`, `"ok\n"`, and empty context with prior `-0.8336`. Extended probes (17 English/URL/quote/newline previous contexts × 19 tokens; 15 mixed/quoted current contexts × 15 tokens; prior extremes `-1.0..+1.0`) produced no unexpected ToEn changes. Positives `z→я`, `vs→мы`, `lf→да`, `ytn→нет` with Russian context pass. ToRu single letters are suppressed in English current/previous context (`I like z`, `ok. z`→`None`). **New separate regression:** isolated/empty-context ToRu single letters are now allowed (see N2). |
| **C2** punctuation-key token corruption | **Partially resolved** | First-round exact cases fixed: `[ghbdtn]`, `ghbdtn;`, `'ghbdtn`, `` `ghbdtn ``, `"ghbdtn`, `ghbdtn]`, `ghbdtn\``, `.`/`,`/`;`/`~`/`...`/`....`, `**ghbdtn**`, `(ghbdtn)`, `<ghbdtn>`, `{ghbdtn}`, `ghbdtn:`, domains/files all `None`; extraction rejects pure punctuation in `auto_edit.rs:386-456`, `practice.rs:101-116`, `lng_npp.rs:127-131`. Positives `[jlzxbv→ходячим`, `gjcnb;tyb..→постижению.`, `[jhjij→хорошо`, `k.,k.→люблю`, `ghbdtn…/—` work. **Residual corruption:** unknown punctuation-key allowance still emits garbled/partial words and quote corruption (N1). |
| **H1** URL/possessive/single-letter context | **Resolved** | URL bias now Russian-positive; `с/и/мы/не/я` after URLs all `None`; `Kato's/Satoyama's/c` biases ≤0; `keys/geek` after possessives `None`; multiple URLs, emails, paths, markdown link, curly apostrophes, loanwords all no unexpected changes. |
| **H2** shell/domain guards | **Partially resolved** | First-round commands (`$ cat/curl/ls/grep/git commit -m`, `> rm`, `% make`, `# systemctl`, `$ git log`) now blocked; every tested domain/file extension including `.eu/.us/.au/.sql/.db/.cc/.gg/.zz/.docx/.xlsx/.mov/.mjs/.tsx` returns `None`; `$5` prose and `//` positives still work; `gk.c→плюс` preserved. **Residual:** `PS> `, `C:\> `, `user@host:~$ `, and `PS C:\...>` prompts are not recognized and still correct `ghbdtn` (N6). `# heading ` blocks prose correction (conservative side effect). |
| **H3** acronym overfit/all-caps | **Partially resolved** | All reviewed uppercase Cyrillic acronyms except `ПП` are now `None` in RU/EN/empty contexts; all reviewed uppercase Latin acronyms are `None`; `GHBDTN→ПРИВЕТ`, `РУДДЩ→HELLO`, `DTXTH→ВЕЧЕР`, `GHBDTN!/.`, `РУДДЩ,` work; `jq` protected, `Jq/Jq./Jq!,/Jq,`→`Ой/Ой./Ой!/Ой,` in prose, blocked after shell/code keywords. **Residual:** `ПП`→`GG` in English contexts; lowercase `рф`→`ha`, `Рф`→`Ha`, `огрн`→`juhy` in empty/English contexts (N4). New all-caps score gate causes recall loss on common Russian words (N3). |
| **H4** unknown fallback in source context | **Partially resolved** | `аферу.`, `Иуды,`, `geek` in strong Russian context now `None`; valid inflected words list, invented adverbs, all tested Latin loanwords (`docker`, `geek`, `deadline`, `meeting`, `feature`, `update`, `bugfix`, `backend`, `frontend`, `release`, etc.) mostly stay; stretched positives (`ghbdtttn→привееет`, `ghbddtn→приввет`, `руддщщщ→hellooo`, `k.,k.../..`) preserved; normalized non-word `пуул` no longer emitted. **Residual:** `Иуде` (valid dative of Иуда) → `Belt` in Russian context `"Они, "` and `"Я думаю, что "` (N5); lowercase technical abbreviations `xfce→часу`, `fps→азы`, `db→ви`, `gb→пи`, `hr→рк`, `kb→ли`, `jc→ос` still flip in Russian context. |
| **H5** stale key-run count / Windows hooks | **Resolved statically; Windows runtime unverified** | Added `WH_MOUSE_LL` hook resetting run/serial on button/wheel (`auto_edit.rs:164-224`), 1.5 s idle reset and 2 s Space freshness (`auto_edit.rs:48-50,150-179,254-305`), both hooks unhooked on disable/re-enable (`auto_edit.rs:192-216`), no coordinates/storage and callbacks return immediately. Pause manual path still independent (`0x13` at `auto_edit.rs:268-275`). `cargo check` Windows target passes. Residual: if mouse-hook installation fails, only idle timeout mitigates; thread-local reset assumes WinEvent callbacks run on installing UI thread (Windows behavior, unverified here). |
| **H6** shared-Cyrillic protection | **Resolved for protection; new recovery regression elsewhere** | First-round `ер`/`ви`/`ти`/`що`/`де` all `None`; extended Ukrainian/Kazakh shared-letter lists (~170 words × contexts) and sentences produced no changes; KAZAKH_WORDS sorted/lookup works. However the new short/collision guards break legitimate wrong-layout English recovery: `рук`→`her` (53 main-dev fresh misses), `Ру`→`He` (40), `ищи`→`Bob`, `ем`→`TV`, `here`→`руку`, `tv`→`ем` even in clear target-language context (N3). |
| **M1** glass per-column TTL / fade / invalidation | **Resolved statically; Windows runtime unverified** | Per-column `col_times` shifted on extend with old columns never renewed (`backdrop.rs:555-603`); `sample_at` rejects expired/touching columns and interpolates fade (`688-708`); stationary fade schedule wakes at fade start and 32 ms ticks and stops at expiry (tests `1291-1326`); `expire` advances frame clock; fail-closed display affinity (`194-196,429-437`); window-level move/show/hide root invalidation predicate `should_invalidate_backdrop` (`focus_track.rs:1122-1160`) and `mark_backdrop_invalidated` are wired. `cargo check` passes. Minor static residuals: `SetTimer` failure leaves no retry for a stationary frame; `next_wake` returns `Some(now)` if called on an all-expired frame (normally `expire` drops first); outer shadow/adaptive uses frame-max retention on partial-column expiry. |
| **M3** layout poll lifecycle / UIA shutdown / plugin session | **Partially resolved; Windows runtime unverified** | `update_layout_polling` starts on reveal and stops on arm_hide/on_focus/hide timer/drop_witness/shutdown (`focus_track.rs:308-345,479,719,793`); bounded UIA startup/shutdown with detach on timeout (`1437-1535`); plugin now observes session only after successful apply (`lng_npp.rs:306-316`). No new warnings; statics/serial handoffs look consistent. Residual: detached UIA thread may still be in `auto_edit::apply` (which does not check `STOPPED`) during process shutdown; UIA COM calls have no per-call timeout; plugin's 4 unit tests are still not run by CI (`cargo test --bin lng` excludes examples), and docs still quote 129/32 tests while working tree now has 139 bin + 49 core + 4 plugin tests. |
| **M2** benchmark reporting/docs | **Largely resolved in updated benchmarks; docs lag elsewhere** | `evaluation.md` now makes fresh-session primary, labels post-hardening sealed as **non-blind**, preserves pre-review blind outputs, discloses sealed informal fresh 94.88% target miss, and dev results/hashes match my independent reruns exactly. Sequential carry-over gap is now small (0.02–0.76 pts). **Still pending/stale:** `V9.md`/`README.md` still say "1–33 characters" and old claims; `docs/V9-DEVLOG.md` still quotes pre-hardening 99.88/99.84/99.37, 32 tests, `b686302` artifact; release checklist still records old metrics/32/129 tests/old artifact hashes; README/V9 not updated for hardened behavior. |
| **L1** 33-char/Unicode punctuation | **Partially resolved** | 32-char core accepted, 33 rejected, tests added; `ghbdtn…→привет…`, `ghbdtn—→привет—`, `—` alone `None`; `layout.rs:116` still max 32 core (`correction_context` accepts 33 chars incl. one suffix), which is fine if documented; **V9.md:22 / README.md:35 still say "Eligible words are 1–33 characters"**, inconsistent with code. |
| **L2** docs/packaging/hygiene | **Still open** | Scratch local paths remain in `short-word-context-analysis.md`/`performance.md`; release checklist still says interactive Windows evidence pending, old artifact hashes, missing LICENSE; untracked `v9-evidence/` contains synthetic offline previews (`tools/render_preview` docstring explicitly says no Windows capture/DirectWrite), not interactive evidence; `evaluation.md:16,326` and `review-fixes-verification.md` summarize 152/152 probes as "review fixes verified" but wider adversarial probes below still fail. |

---

## 2. New / remaining findings (ranked)

### N1 (High) — Residual C2: punctuation-key unknown path still emits garbled/partial words and corrupts wrappers

The first-round exact corruption cases are fixed, but `punct_key_unknown_allowed` (`engine.rs:119-158`) accepts unknown targets whose trigram average/local minimum are plausible. This admits truncated words, inserted punctuation-key letters, and leading quote/bracket wrappers as long as the stripped tail is not an exact lexicon word (`boundary_key_corrupts_known_word`, `engine.rs:94-110`).

Repros from the fuzz harness (`correction_context(..., ToRu, ...)`):
```
"[jhjij"   -> Some("Эхорошо")     # opening quote becomes Э; both empty and Russian context
'[jhjij    -> Some("эхорошо")
"c         (Russian context) -> Some("Эс")
[ghbdt     -> Some("хприве")      # partial стем accepted as unknown word
[ghbdtnk   -> Some("хприветл")
[gjcnb;tyb -> Some("хпостижени")  # missing final ю accepted
gjcnb;tyb  -> Some("постижени")   # non-word accepted with empty context too
ghb'dtn    -> Some("приэвет")     # inserted apostrophe -> misspelled output
cgf'cb,j   -> Some("спаэсибо")
[ghbdt[    -> Some("хпривех")
[fkkty[    -> Some("халленх")
c]         -> Some("съ")  (Russian context)   # punctuation key converted
d]         -> Some("въ")  (Russian context)
c`         -> Some("сё")  (Russian context)
c!         -> Some("с!")  (empty context, from N2 single-letter change)
```
`ghbdtn]`, `ghbdtn\``, `[ghbdtn]`, `"ghbdtn` now correctly return `None`; `[ghbdtn` is rejected only because stripped `привет` is exact, while `[ghbdt` slips through. Auto-edit/practice/plugin token extraction still pass letter-containing wrapper/partial tokens (e.g., `[ghbdt`, `"[ghbdt`) to the engine, so these can reach the UI; edit replacements preserve width and are not blocked by pure-punctuation rejection (`auto_edit.rs:386-456`, `practice.rs:101-116`, `lng_npp.rs:127-131`). Note `word_evidence`/context is not involved here.

**Fix direction:** require the unknown punctuation-key target to be a complete plausible word, reject mapping when the result differs from a known word only by a prefix/suffix or has inserted punctuation-key characters mid-word, and reject leading quote/bracket keys unless the whole token is a known punctuation-key word (`[jhjij`, `k.,k.`, `[jlzxbv` positive can remain via stronger lexicon/inflection checks). Add fuzz/property tests over wrappers and truncated stems.

### N2 (High) — New false-positive regression: isolated ToRu single Latin letters (8 of 26) convert with empty/neutral context and ignore negative prior

`evaluate` now allows ToRu single-letter conversions from `d/r/c/e/f/b/j/z` whenever `info.current_words` is false and `info.confidence < 0.2`, regardless of session prior; and treats a single Latin letter context (`"c "`) as neutral `current_words=true, current_bias=0`. Repro:
```
correction_context("z", ToRu, "", 0.0)        -> Some("я")
correction_context("z", ToRu, "", -1.0)       -> Some("я")   # English prior ignored
correction_context("d", ToRu, "", 0.0)        -> Some("в")
correction_context("c", ToRu, "C ", 0.0)      -> Some("с")
correction_context("c", ToRu, "c ", 0.0)      -> Some("с")
correction_context("c!", ToRu, "", 0.0)       -> Some("с!")
```
Code: `engine.rs:466-481` (`single_toru_word_letter` and `english_previous` uses `info.confidence >= 0.2`, not `effective_support`/prior). The new unit test `single_character_direction_rules` explicitly asserts `correction("z", ToRu) == Some("я")` and empty-context single letters; the first-round engine abstained without context. In auto-edit, typing a single Latin letter (`z`, `c`, `d`, `f`, ...) followed by Space at document/field start (or after a one-letter context) now replaces it with Cyrillic and requests the Russian layout. This is a new corruption/false-positive class for valid English single-letter tokens (answers, grades, variable names). The requirement was `z→я` with **current Russian context**; it did not require neutral/empty conversion. Require positive current-Russian support (or positive session prior from Russian context) and never blank a strongly negative prior.

### N3 (High/Medium) — Hardening guards cause large recall regressions and break legitimate wrong-layout English recovery

The collision guard added at `engine.rs:530-542`:
```
source_protected = raw.score >= alt.score || (dir == ToEn && raw_common && n <= 3);
if source_protected || !(enough_ctx && freq_ok) { return None; }
```
(plus removal of the prior strong-context `freq_ok` override) blocks common wrong-layout tokens even in clear target-language context:
- `wrong_ru_to_en`: `рук`→`her` (53 main-dev fresh misses; 46 with non-empty English context), `Ру`→`He` (40), `ищи`→`Bob`, `ем`→`TV`, `Лууз`→`Keep`, `Щр,`→`Oh,`.
- `wrong_en_to_ru` with context: `here`→`руку`, `tv`/`tv,`→`ем`, `here.`→`руку.`; long punctuation-key inflections (`jujhxf.cm,`→`огорчаюсь,`, `kblbhe.oe.`→`лидирующую`, `Cbylp.re.`→`Синдзюку.`) are rejected by `has_structural_punct`/unknown punctuation strictness (`engine.rs:73-92,434-440`).

Measured with my build vs the pre-hardening binary (DEV, `--fresh-session`, errors recount):
- main: fresh 97.34% → **98.49%** overall (single-letter empty gain masks losses), but context-bearing misses rose ToRu 30→122 and ToEn 3→98; sequential 99.88% → **98.50%** (misses 22→683).
- special: fresh 98.68% → 98.55%; sequential 99.84% → **98.73%**; capitalization misses 15 from all-caps gate (`GJL}TPL`→ПОДЪЕЗД, `HFPHF<JNXBR`→РАЗРАБОТЧИК, `NF<KBWF`→ТАБЛИЦА) and `to\``/`TO~` (empty/neutral context n=3 margin; works with Russian context).
- informal: fresh 96.69% → **95.06%**; sequential 99.37% → **95.56%**; all-caps words (`ФИКС`, `ПИЗДЕЦ`, `КРИНЖ`, `ЛОЛ`) and short slang (`uj→го`, `ofc→щас`, `vble→миду`, `[p→хз`, `of→ща`) missed.

Updated `evaluation.md` correctly discloses the resulting sealed-informal **fresh 94.88% < 95% target** (line 361) and calls many misses "safe abstentions" (line 319). That is honest reporting, but the over-broad `raw_common && n<=3` ToEn rule and low all-caps score gate (`ALLCAPS_COMMON_TARGET_SCORE = -5.0`, `ALLCAPS_LONG_COMMON_TARGET_SCORE = -5.5`, `engine.rs:40-42,496-511`) are not limited to rare/acronym targets: they block very common English words (`her`, `He`, `Bob`, `TV`, `Keep`) and common Russian all-caps nouns/adjectives whose lexicon score is just below -5.5 (`подъезд -6.02`, `разработчик -6.21`, `таблица -5.93`). A narrower condition (e.g., protect only when target is rarer/slang-like relative to source or when current target context is weak; distinguish all-caps punctuation-key words from acronyms) would preserve the safety gains without sacrificing these. At minimum, this is a documented product recall tradeoff the release owner must accept.

### N4 (Medium) — Residual H3 acronym variants

- `ПП` (common Russian abbreviation) in English contexts: `"The docs mention "` / `"I think "` / `"The word "` → `Some("GG")` (not in the 152-probe set). Empty context returns `None`.
- Lowercase/Title variants in empty/English context: `рф`→`ha`, `Рф`→`Ha`; `огрн`→`juhy` (empty and English). First-review exact probe `рф` still fails; `Огрн`, `Инн`, `Ос`, `ос`, `инн`, `СССР`, `РФ.` etc now pass. All-caps English/Russian valid words tested (`OK`, `HELLO`, `ПРИВЕТ`, etc.) are preserved (not rewritten).

### N5 (Medium) — Residual H4: valid proper-name inflection and lowercase technical abbreviations

- `Иуде` (valid Russian dative of Иуда) in clear Russian contexts `"Они, "` / `"Я думаю, что "` → `Some("Belt")`; `Иуду` in empty context → `Some("Bele")`. `Иуды,` with `"Они, "` is fixed (`None`), and `аферу.`/`geek` are fixed.
- Valid Latin technical abbreviations in Russian context still flip to Russian words: `xfce`→`часу`, `fps`→`азы`, `db`→`ви`, `gb`→`пи`, `hr`→`рк`, `kb`→`ли`, `jc`→`ос` (`h4_loan` long loanword list stayed; these short codes did not). Uppercase `FPS/DB/GB/HR/KB` are now protected; lowercase variants are not. Consider applying the same technical/acronym protection case-insensitively to known short codes.

### N6 (Medium) — Residual H2: Windows shell prompts still unguarded

`in_code_or_shell_context` (`engine.rs:210-260`) only recognizes line-start `$ `, `> `, `% `, `# ` and keywords after whitespace. Verified still-corrected commands:
```
"PS> "            + ghbdtn -> привет
"PS> dir "        + ghbdtn -> привет
"C:\\> "          + ghbdtn -> привет
"C:\\> dir "      + ghbdtn -> привет
"user@host:~$ "   + ghbdtn -> привет
"user@host:~$ ls "+ ghbdtn -> привет
```
(first-round `$ cat/curl/ls/grep/git commit -m`, `> rm`, `% make`, `# systemctl` are fixed). Recognize PowerShell (`PS ...>`), cmd (`C:\...>`/`X:\>`), and user@host prompts, plus typical Windows Terminal prompts. `# heading ` now blocks prose correction for markdown headings; acceptable conservative side effect, note in docs if intentional.

### N7 (Low) — Glass/timer static residuals

- If `SetTimer` fails inside `sync_backdrop_timer` (`present.rs:1665-1699`), the frame deadline is not recorded and a stationary pill has no future wake; TTL expiry would rely on another redraw. Add a fallback/retry or expire on next event.
- `Backdrop::next_wake(now)` returns `Some(now)` when a frame exists with no live columns (`backdrop.rs:259-262,493-516`); normal `prepare`/`expire` drops first, but a direct caller could arm a 1 ms loop. Prefer `None` or drop immediately.
- Partial-column expiry: `glass.rs:282,303` uses frame-max retention for outer shadow/adaptive busy; expired-column regions inside the lens fall back per-sample, but the outside shadow can remain tuned to stale busy stats until all columns expire. Cosmetic.

### N8 (Low/Medium) — Documentation/release-state consistency

- Updated `evaluation.md` is consistent with my independent DEV hashes and post-hardening sealed aggregate hashes, labels sealed as non-blind, makes fresh primary, and honestly flags sealed-informal fresh 94.88% (line 361). Keep this framing.
- `README.md:35,39,47`, `V9.md:22,30,42,44` still contain pre-hardening wording (1–33 chars, blanket "valid source words ... left alone", full glass claims) that does not match the hardened code/known residual cases (N1/N2/N5; code itself is mostly fixed for glass).
- `docs/V9-DEVLOG.md:10,32-36,41,135,143` and `docs/release/v9.0-release-candidate.md:10,27-28,51-57` still show pre-hardening metrics (99.88/99.84/99.37), 32/129 tests, and `b686302` artifact/CI evidence; the hardened tree has 49 core + 139 bin + 4 plugin tests and uncommitted changes, so CI/artifacts must be rerun and records updated. `evaluation.md:16,326` and `review-fixes-verification.md` say "152/152 pass"/"all review probes" but omit the N1/N2/N3/N4/N5 cases above; phrase as "152 selected probes" rather than complete verification.
- Scratch local paths remain in `short-word-context-analysis.md`/`performance.md`; `v9-evidence/` untracked synthetic previews are not Windows interactive evidence; top-level `LICENSE` still missing; Windows interactive verification still pending (checklist:40,89).

---

## 3. Verified vs unverified

**Independently verified:** current working-tree core hashes; 49/49 core unit tests; Windows-target `cargo check` of bin + plugin; clean release `lng-eval` binary hash match; byte-identical reproduction of all six DEV outputs against repo files; all C1/H1/C2-first-round/H2-first-round/H3-uppercase/H4-specific/H6-first-round/L1 tests; extensive adversarial probes and fuzz described above; updated `evaluation.md`/post-hardening aggregate output hashes; static review of H5/M1/M3 code and new tests; no clipboard/network/typing-history/logging regressions; no compile warnings.

**Not verified:** raw sealed TSV data or sealed tuning history (post-hardening sealed is explicitly non-blind; I read only committed aggregate outputs as permitted); Windows runtime behavior for mouse hook, idle timeout, hook cleanup, UIA shutdown/detach, layout polling lifecycle, glass per-column rendering/timers/DPI/multi-monitor, Pause/Practice/Notepad++; Windows unit tests (139 bin + 4 plugin) — CI not rerun on working tree; PowerShell packaging/checksums; interactive Windows evidence; project LICENSE.

## 4. Remaining must-fix before v9.0 RC

1. **C2 residual (N1):** tighten unknown punctuation-key acceptance; reject partial/inserted-key/wrapper garbage (`[ghbdt`, `ghb'dtn`, `"[jhjij`, `gjcnb;tyb`, `c]`/`c\`` in context); add fuzz/property tests.
2. **N2:** remove empty/neutral-context conversion of isolated ToRu single letters (`z/d/r/c/e/f/b/j`), honor negative session prior, and add tests for `"C "`/`""`/prior `-1.0`; require actual current Russian evidence.
3. **N3:** narrow collision/all-caps/punctuation-key guards so clear target-language wrong-layout English/Russian words (`рук→her`, `Ру→He`, `ищи→Bob`, `ем→TV`, `here→руку`, `to\``/`TO~`, common all-caps words like `GJL}TPL`→`ПОДЪЕЗД`) recover, or explicitly document/accept the recall tradeoff and address sealed-informal fresh <95% (currently 94.88%, line 361).
4. **N4/N5/N6:** fix `ПП`/lowercase `рф`/`огрн`; fix `Иуде` proper-name inflection and lowercase technical codes; recognize PowerShell/cmd/user@host prompts.
5. **Docs/CI:** update README/V9/DEVLOG/release checklist to hardened metrics/tests/artifact state; rerun CI and Windows interactive verification; reconcile the 1–33 wording with the 32-core+punctuation limit; address scratch paths/LICENSE; phrase the 152-probe verification as a selected subset.

**Nice-to-have:** M1 timer failure retry / expired-frame `next_wake` guard / partial shadow stats; detached UIA worker STOPPED check in `auto_edit::apply`; per-call UIA timeout; run plugin tests in CI; clean up synthetic evidence or label it clearly as offline preview; add adversarial fuzz/regression cases to permanent tests.

## 5. Bottom line

The hardening fixed the dominant first-round critical class (C1 sentence-start/session collisions), the URL/possessive context corruption, the original shell/domain cases, the dev-mined uppercase acronym FPs, the specific unknown-fallback FPs, and the protected shared-Cyrillic list; M1/H5/M3 received substantive, well-structured fixes and compile cleanly. The remaining **C2 punctuation-key garbage/partial-word acceptance** and the **new empty-context single-letter FP** are concrete core correctness defects in the product's primary correction path, and the **aggressive recall guards** materially reduce performance (including breaking legitimate English wrong-layout recovery and leaving sealed informal fresh recall below its 95% target). These, plus stale release docs and unverified Windows runtime, justify **no-go for v9.0 RC until the must-fix list is addressed (or explicitly accepted by the release owner with accurate docs)**.
