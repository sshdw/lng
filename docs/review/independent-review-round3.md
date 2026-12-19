# LNG v9 — Independent Review Round 3 (Final Hardening Verification)

Reviewer: Agent J3 (fresh independent reviewer; not involved in implementation)  
Date: 2026-12-18  
Repository: `lng` working tree (branch `feature/lng-v9-intelligent-correction`), HEAD `d7646d7` + uncommitted round-1/round-2 hardening fixes.  
Reviewed core identity (clean copy; unchanged during review): manifest SHA-256 `94accb33a3ba9294f17ef91636170467c6edbee0cbd571107d451394ec2ae609` (19 files), matching `evaluation.md`/`methodology.md`/`review-fixes-verification.md`. Key hashes: `engine.rs 40bcc543…`, `context.rs c01d6266…`, `kazakh.rs c4dfed9b…`, `layout.rs d4bd0c4a…`, `score.rs 09a410d7…`, `tables.rs efc39d91…`, `present.rs 433281db…`, `backdrop.rs d4be9796…`, `glass.rs fab3c8a0…`, `auto_edit.rs 2075dba3…`, `focus_track.rs 27cae997…`, `correction.rs 71c74748…`, `lng_npp.rs 91566e39…`.

I did not edit source/config/tests, and did not commit or push. I wrote only this report and temporary probes in a scratch directory outside the repository. I did **not** read or evaluate raw sealed TSV answer rows; I only verified committed sealed aggregate outputs and hashes.

## Verdict

**Ready for v9.0 release candidate with documented limitations** (not yet a stable-release sign-off until stale release docs are synced and Windows interactive/runtime verification is completed).

All required round-1 and round-2 probes now behave as expected (221/222 original probe expectations, with the one documented safe false negative), the 54 core tests pass, the locked evaluator hash matches, all six DEV outputs reproduce byte-identically, the updated benchmark docs are consistent and honest about fresh-primary/non-blind/pre-review FPs, and the N7 timer/wake fixes are present and covered by tests. Fresh adversarial probing still finds **residual edge-case defects** in the punctuation-key wrapper/partial-word path, lowercase/Title acronym variants, and a few shell/REPL prompt forms. These are real text-integrity/guard gaps and should be documented as known limitations (or fixed in a small post-RC hardening patch), but they are narrower than the round-1/round-2 blockers and do not invalidate the measured benchmark results or the required probe fixes.

---

## 1. Round-1 / Round-2 finding status

| Finding | Status | Independent evidence (round 3) |
|---|---|---|
| **C1** sentence-start/session collisions | **Resolved** | `Я/Мы/Ты/Вы/Не` ToEn after `"I know. "`, `"Hi!\n"`, `"ok\n"`, `"Hello. "` and empty context with prior `-0.8336` all `None`; Session `Hello/world/today` prior = `-0.4500/-0.6975/-0.8336`; positives `z→я`, `vs→мы`, `lf→да`, `ytn→нет` with Russian context pass. |
| **C2** punctuation-key token corruption | **Resolved for listed probes; residual R3-1** | All 19 listed probes (`[ghbdtn]`, `ghbdtn;`, quotes/backtick/`]`, standalone `. , ; ~ ... ....`, positives `cgfcb,j`, `k.,k.`, `[jhjij`, `ghbdtn...`, `[jlzxbv`, `gjcnb;tyb..`) match. Fresh wrapper/partial/normalized-token probes still produce corruption (R3-1). |
| **H1** URL/possessive/single-letter context | **Resolved** | URL bias `+1.0`; `с/и/мы/не/я` ToEn after URL all `None`; `Kato's/Satoyama's/c` bias ≤ 0; `keys/geek` after possessives `None`. Extended check: 630 valid Russian tokens × 10 contexts (empty/English/Russian/URL/possessive/mixed) → 0 unexpected ToEn changes. |
| **H2** shell/domain guards | **Resolved for listed probes / N6 prompts** | All listed shell commands, TLD/extension tokens, `//` positive and `$5` behavior match; Windows/Unix prompts N6 all guard `ghbdtn`. Minor residual prompt variants in R3-3. |
| **H3** acronym/all-caps | **Resolved for listed probes; residual R3-2** | Listed uppercase Cyrillic/Latin acronyms, `GHBDTN→ПРИВЕТ`, `РУДДЩ→HELLO`, `DTXTH→ВЕЧЕР`, `jq` protection and `Jq,→Ой,` pass. Natural ALL-CAPS wrong-layout words (`GHBDTN`, `CGFCB<J`, `K><K>`, `{JHJIJ`, `NF<KBWF`, `HFPHF<JNXBR`, `GJL}TPL`, `YJXM>`, etc., 23/23) correct. Lowercase/Title acronym variants still flip (R3-2). |
| **H4** unknown fallback in source context | **Resolved for listed cases** | `аферу.`, `Иуды,`, `geek` in Russian context `None`; stretched positives `ghbdtttn→привееет`, `ghbddtn→приввет`, `руддщщщ→hellooo`, `k.,k.../.` preserved. |
| **H5** stale key-run count / Windows hooks | **Resolved statically; Windows runtime unverified** | Source unchanged from round-2 verified state (`auto_edit.rs` mouse hook, idle/Space freshness, cleanup); Windows-target `cargo check` of `lng` + `lng_npp` passes with no warnings. No Windows runtime available here. |
| **H6** shared-Cyrillic protection | **Resolved** | `ер/ви/ти/що/де` probes all `None`; extended valid Russian/Cyrillic phrase checks showed no unexpected ToEn changes. |
| **M1** glass TTL/fade/invalidation | **Resolved statically; Windows runtime unverified** | Per-column `col_times`, fade schedule, `has_live_columns`, window move/show/hide invalidation present and tested; N7 timer/wake fixes verified below. Cosmetic partial-column shadow retention remains (see §4). |
| **M2** benchmark reporting/docs | **Resolved in updated benchmark docs; stale elsewhere** | `evaluation.md`/`methodology.md`/`review-fixes-verification.md` match actual outputs and disclose fresh-primary, non-blind sealed run, preserved blind FPs, and 54 tests. Other docs still stale (see §5). |
| **M3** Windows integration / UIA / plugin | **Partially resolved statically; Windows runtime unverified** | Verified state from round-2 still present (bounded UIA startup/shutdown, polling lifecycle, plugin session after apply). Plugin's 4 tests are still not run by CI (`cargo test --bin lng` only); detached-UIA/per-call timeout residual unchanged. |
| **L1** length/Unicode punctuation | **Resolved in code/updated docs; stale wording elsewhere** | 32-char core map accepted, 33 rejected, `ghbdtn…→привет…`, `ghbdtn—→привет—`, `—→None`. `evaluation.md` §14 uses the correct “32-letter core + optional suffix” wording; `README.md`/`V9.md` still say 1–33. |
| **L2** docs/packaging/hygiene | **Still open (pre-release/steward items)** | Stale DEVLOG/README/V9/release checklist/performance/short-word docs; synthetic `v9-evidence/` + `tools/render_preview`; scratch local paths; no LICENSE; CI/artifact hashes are for pre-hardening `b686302`. |
| **N1** punctuation-key residual | **Resolved for 24 listed probes; residual R3-1** | `[ghbdt`, `ghb'dtn`, `"[jhjij`, `gjcnb;tyb`, `[fkkty[`, `c]`, `d]`, `c\`` all `None`; positives `[jlzxbv`, `gjcnb;tyb..`, `,f[dfkmcndf.`, `:fyfjpty`, `{hjvnfe`, `to\``, `TO~`, `GJL}TPL`, `HFPHF<JNXBR`, `NF<KBWF` pass. Adjacent wrapper/partial cases still corrupt (R3-1). |
| **N2** isolated single-letter ToRu FPs | **Resolved** | All 8 letters × empty context × prior `0.0`/`-1.0` → `None`; `c` after `"C "`/`"c "`, `c!` → `None`; `z` with Russian context → `я`. Extended contexts: neutral/English contexts all `None`; Russian contexts convert all 8 letters as intended (prior does not override current-evidence requirement). |
| **N3** recall guards | **Resolved for listed positives; tradeoff remains documented** | `рук→her`, `Ру→He`, `Ищи→Bob`, `ем→tv`, `here→руку`, `tv→ем`, `GJL}TPL→ПОДЪЕЗД`, `HFPHF<JNXBR→РАЗРАБОТЧИК`, `NF<KBWF→ТАБЛИЦА`, `to\`→ещё`, `TO~→ЕЩЁ`, `Лууз→Keep`, `Щр,→Oh,` pass; C1 probes still `None`. Remaining misses are safe abstentions; all target metrics now ≥95% recall, 0 FPs. |
| **N4** acronym variants | **Resolved for 9 listed probes; residual R3-2** | `ПП` (3 EN contexts), `рф`/`Рф`/`огрн` (empty/EN) all `None`. Other lowercase/Title Russian abbreviations still flip in empty/English context (R3-2). |
| **N5** `Иуде` / lowercase technical codes | **Resolved for listed probes; residual R3-5 (Low)** | `Иуде` in `"Они, "`/`"Я думаю, что "` → `None`; `xfce/fps/db/gb/hr/kb/jc` in Russian context → `None`, plus extended lowercase tech codes (`cpu/gpu/usb/vpn/pdf/png/jpg/mp3/mp4/wifi/dns/tcp/udp/ip/os/pc/ai/ml/ui/ux/qa/ci/cd/pr/mr/id/ok/an/to/in/on/it/is/be/do/go/no/so/up/or/if/my/me/we/us/by/at/of`) all `None` in Russian context (only intended ambiguous `vs→мы`, `tv→ем` remain). Empty-context `Иуде`→Belt / `Иуду`→Bele still flip (R3-5). |
| **N6** Windows shell prompts | **Resolved listed; residual R3-3** | `PS> `, `PS> dir `, `C:\> `, `C:\> dir `, `user@host:~$ `, `user@host:~$ ls `, `[user@host dir]$ `, `PS C:\Users\foo> ` all `None`; Russian prose `"Цена $5 и "` → `привет`. Prompt variants with venv/`~`/REPL not guarded (R3-3). |
| **N7** glass/timer residuals | **Resolved (functional items)** | See §3. Cosmetic partial-column shadow-frame retention unchanged (non-blocking). |
| **N8** docs/release-state consistency | **Resolved in the three updated docs; stale elsewhere** | See §5 for exact remaining items and minor wording fixes. |

---

## 2. New / residual findings (ranked)

### R3-1 (Medium) — Residual C2/N1: punctuation-key wrapper, partial-word and normalized paths still corrupt text

The listed N1 cases are fixed, but the same class re-appears with combined wrappers, trailing punctuation, stripped words not in the exact lexicon, and normalized targets. Reproductions via the public `correction_context(..., ToRu, ctx, 0.0)` (empty and `"Я хочу сказать "` contexts give identical results where noted):

```
"[jhjij.        -> Some("Эхорошою")     # quote + хорошо. (leading quote and final dot become letters)
'[jhjij.        -> Some("эхорошою")
[[jhjij         -> Some("ххорошо")       # double bracket -> doubled х (normalized known target bypass)
[[jhji          -> Some("ххорош")
'gjcnb;tybt     -> Some("эпостижение")   # apostrophe + full word постижение (not exact-entry)
"gjcnb;tybt     -> Some("Эпостижение")
"nf,kbw         -> Some("Этаблиц")       # quote + truncated таблица
"gj;fkeqcn      -> Some("Эпожалуйст")    # quote + truncated пожалуйста
[vty            -> Some("хмен")          # bracket + truncated меня
[hf,j           -> Some("храбо")         # bracket + truncated работа
;yj             -> Some("жно")           # short garbage from punctuation-key token
gjy;bvf.        -> Some("понжима.")      # inserted punctuation key -> misspelled output
gjv;bvf.        -> Some("помжима.")
hf,,jnf         -> Some("раббота")
;fyf;jpty       -> Some("жанажозен")
```

**Why it happens (static):**
- `punct_key_unknown_allowed` (`engine.rs:169-215`) validates only when `!alt.known`; the caller (`engine.rs:532-539`) skips validation when a punctuation-key target is `alt.known` via normalized matching. `[[jhjij` maps to `ххорошо`, which normalizes to known `хорошо` and is accepted by the normalized branch (`engine.rs:610-621`) without wrapper/boundary checks.
- `wrapper_strips_to_known_word` (`engine.rs:127-163`) checks leading-only and trailing-only wrapper stripping separately and requires the stripped mapping to be an **exact** lexicon word. A combined wrapper (`"[jhjij.`), or a stripped word that is known only as a non-exact inflection/unknown (`gjcnb;tybt` → постижение), bypasses it. `boundary_key_corrupts_known_word` only checks the single stripped span of the whole alt, not nested wrappers.
- `gjv;bvf.`/`hf,,jnf` succeed through the `suffix_rescue` path with internal punctuation keys and plausible-but-misspelled trigrams; `;yj` reaches an accepted short target.

**Reachability:** `auto_edit::token_has_letter` (`auto_edit.rs:386-388`), `practice::token_from_suffix` (`practice.rs:101-103`) and plugin `token_from_bytes` (`lng_npp.rs:127-131`) all pass these letter-containing tokens to the engine. UTF-16 widths match (`"[jhjij.` 8 → `Эхорошою` 8; `[[jhjij` 7 → `ххорошо` 7; `'gjcnb;tybt` 11 → `эпостижение` 11; `;yj` 3 → `жно` 3), so `corrected_word`/replacement width checks accept them. `"[jhjij.` is the most realistic case (quoted wrong-layout word at sentence end).

**Recommended:** reject any punctuation-key target that is `normalized` unless it is exact; apply wrapper/boundary checks before the `alt.known` branch; strip all leading/trailing wrappers jointly and test the inner mapping against `known` as well as `exact`; require at least one boundary key (not only `suffix_rescue`) to come from a genuine known target; add these cases to fuzz/regression tests.

### R3-2 (Medium) — Residual N4: lowercase/Title Russian abbreviations still flip in empty/English context

The listed N4 probes pass, and uppercase acronyms are protected, but lower/Title variants of other common Russian abbreviations still map to Latin gibberish when the current context is empty or English (`correction_context(..., ToEn, "The docs mention " / "", 0.0)`):

```
ндфл / Ндфл   -> ylak / Ylak          рсфср / Рсфср -> hcach / Hcach
сср / Сср     -> cch / Cch            фз / Фз       -> ap / Ap
гк / Гк       -> ur / Ur              ук / Ук       -> er / Er
мгу / Мгу     -> vue / Vue            Мфц           -> Vaw
```

(Uppercase `НДФЛ`, `РСФСР`, `ФЗ`, `ГК`, `УК`, `МГУ` and Russian-context variants return `None`.) The protection is effectively case-dependent and tuned to the listed words rather than general. Same class as N4: valid abbreviations in mixed/English technical text get rewritten.

### R3-3 (Low) — Residual N6/H2: additional prompt and inline shell contexts unguarded

`line_starts_shell_prompt` (`engine.rs:272-313`) recognizes `PS…>`, `C:\…>`, `user@host…$` and `[user@host dir]$`, but not common variants:

```
"(venv) user@host:~$ " + ghbdtn -> Some("привет")
"~/projects$ "         + ghbdtn -> Some("привет")
"~/ $ "                + ghbdtn -> Some("привет")
">>> "                 + ghbdtn -> Some("привет")   # Python REPL
"λ "                   + ghbdtn -> Some("привет")
"Мы запустили ssh "    + ghbdtn -> Some("привет")   # inline code in Russian prose
"Выполни cat "         + ghbdtn -> Some("привет")
```

The first token for a venv-prefixed prompt is `(venv)`, so the `@`/`$` check misses it; `~/...$`, REPL prompts and inline command arguments after Russian context are not covered. Lower severity than N6's fixed Windows/Unix prompts; document or extend the prompt/command matcher.

### R3-4 (Low) — Doc precision issues in the updated benchmark files

- `evaluation.md:289` and `review-fixes-verification.md:29` attribute the `$5` probe result (`correction_context("ghbdtn", ToRu, "The price is $5 and ", 0.0) == None`) to a “shell/currency guard”. It is not that: `line_starts_shell_prompt`/`in_code_or_shell_context` are false for this line. The cause is the unknown-source→known-target English-context guard at `engine.rs:657` (`info.current_words && current_support < -0.2`): `"The price is and "`, `"The price is 5 and "`, `"Hello world "` and `"It costs $5 "` also return `None`, while Russian prose `"Цена $5 и "` returns `Some("привет")`. Reword as an English-context-guard false negative (or note the general behavior).
- `evaluation.md:15` says “Residual wrong changes are only trailing punctuation/stretch ambiguity”; that is true of the benchmark output files, but should be scoped “within the evaluation suites” given R3-1 outside the suites.
- In `review-fixes-verification.md`/`evaluation.md:302`, the six N3 recovery positives are folded into the “N1 24” count (N1 rows 153-176). Counts total correctly, but labeling can be clarified as N1 18 + N3 6.

### R3-5 (Low) — Residual N5: empty-context `Иуде`/`Иуду` still flip

`Иуде` and `Иуду` in clear Russian context are now `None`, but with empty context they still return `Some("Belt")` and `Some("Bele")` (`correction_context(..., ToEn, "", 0.0)`). Proper-name inflections without context remain a small valid-source corruption; consider abstaining on these or treating them as known inflections.

### Cosmetic N7 leftover

`glass.rs:282,303` still uses frame-level `frame.retention()` for outer shadow/adaptive busy (the round-2 N7 cosmetic partial-column note). Per-column sampling handles the lens. Non-blocking.

---

## 3. Independently verified artifacts and static checks

- **Probe harness:** clean copy of `crates/lng-core` in a temporary scratch directory outside the repository, separate probe crate linking the public APIs (`correction`, `correction_context`, `analyze_context`, `map_core`, `Session`). I re-ran all 222 rows of `review-fixes-verification.md`: all 221 passing expectations reproduce; the single H2 `$5` row returns `None` as documented (safe false negative). This includes C1 15/15, C2 19/19, H1 12/12, H2 19/20 (+1 documented FN), H3 71/71, H4 4/4, H6 6/6, L1 5/5, N1 24/24, N2 20/20, N4 9/9, N5 9/9, N6 8/8.
- **Extended probes:** 1,958 wrapper/partial cases, 630 valid-RU ToEn context cases, 477 valid-EN ToRu context cases, acronym/tech variants, prompt/URL/possessive contexts, single-letter context/prior matrix, bilingual sentences, identifiers, trailing punctuation, natural ALL-CAPS words. Results: no unexpected valid-word FPs in the listed suites/context sets; residual findings R3-1/R3-2/R3-3/R3-5 above. (Intended Russian-context wrong-layout recoveries `keys→луны`, `here→руку`, `vs→мы`, `tv→ем` are not FPs.)
- **Core tests:** `CARGO_TARGET_DIR=<scratch>/target-coretest cargo test --locked --offline --manifest-path crates/lng-core/Cargo.toml --release` → **54 passed, 0 failed** (unit tests; 0 doc tests). Current test function counts: 54 core, 141 root `lng` bin, 4 plugin (`examples/lng_npp.rs`; still not run by CI's `--bin lng`).
- **Windows target check:** `cargo check --locked --offline --release --target x86_64-pc-windows-msvc --bin lng --example lng_npp` → **passed, no warnings** (compile/type-check only; no MSVC link or Windows runtime).
- **Evaluator and DEV reproduction:** locked offline release `lng-eval` built into `<scratch>/target-eval`: 1,643,240 bytes, SHA-256 `6b096a6744a61f2e5c511b73d7dd2344835417f168fc59d081a7a84ebcd19fa8` (matches `evaluation.md`). Re-ran all six DEV outputs with `--errors 50`; **byte-identical** to `docs/benchmarks/v9-dev-*.txt` (hashes `ab69549e…`, `4e22920a…`, `3a2e4443…` ×2, `19f402a5…`, `9ee69db5…`). DEV dataset hashes match `methodology.md`.
- **Sealed outputs (not raw TSV):** committed `final-hardened2-sealed-*.txt` hashes match the table in `evaluation.md` (`33b5c59f…`, `48ef69f0…`, `b9b6d9c2…`, `28c7d83e…`) and their OVERALL lines match the reported numbers (main 96.70/99.92/0 FP; special 97.11/99.81/0; informal fresh 95.20/99.81/0, seq 95.78/99.81/0). Pre-review blind `final-sealed-*` and round-1 `post-hardening-sealed-*` files still exist with matching historical hashes and preserve the 8 pre-review FPs (2 main `valid_ru` `аферу.`/`Иуды,`, 6 special `ИНН`/`ОС`). I did not run the evaluator on sealed TSV files.
- **N7 static check:**
  - `present.rs:1665-1723`: `sync_backdrop_timer` clears hidden state, expires/composes missed expired frames, and on null pill HWND or `SetTimer` returning 0 calls `on_backdrop_timer_failure()`, which clears the deadline, invalidates/drops the captured frame, redraws live once, and hides if redraw fails. Covered by `backdrop_timer_failure_drops_frame_and_hides_if_redraw_fails` and scheduling tests (`present.rs:3270-3335`).
  - `backdrop.rs:261-286`: `next_wake` and `next_expiry_wake` check `has_live_columns` (which rejects `cols==0`, `rows==0`, or `col_times.len()!=cols` as well as all-expired columns), call `drop_frame()` and return `None`; tests `expired_frame_wake_queries_drop_and_never_loop` and `expired_frame_uses_clean_live_material…` cover expired, zero-column and mismatched `col_times` cases (`backdrop.rs:1348-1383`). Live frames always return strictly future wakes.
- **Docs consistency in updated files:** `evaluation.md`/`methodology.md`/`review-fixes-verification.md` agree with actual output numbers, fresh-primary labeling, non-blind sealed disclosure, preserved pre-review blind FPs, 54 core tests, 221/222 probe split (151/152 + 70/70), and 32-letter-core wording (`evaluation.md:334`, `methodology.md:534-536`). Manifest hash formula (sorted `sha256  path` lines over the 19 files) reproduces `94accb33…`.

---

## 4. Unverified / residual Windows items

- Windows runtime behavior of H5 mouse-hook reset/idle/Space freshness and hook cleanup; mouse-hook installation-failure fallback.
- Per-column glass rendering/fade timer schedule, `SetTimer` failure path, DPI/multi-monitor/display-affinity behavior, window move/show/hide invalidation; cosmetic partial-column shadow busy retention.
- UIA worker startup/join/detach behavior, shutdown during a detached apply, per-call UIA timeouts, layout-poll lifecycle, replacement races; Pause/manual path in live editors.
- Practice window and Notepad++ plugin in a Windows host; plugin's 4 unit tests not run by CI.
- Root bin tests (141) not executed on Linux here (Windows-only module/API targets); CI run/artifact/checksums are for old `b686302` and must be rerun on the final commit; PowerShell packaging scripts not executed.
- Interactive Windows evidence (Pause/context/short words/glass/DPI/host matrix) still pending; `v9-evidence/` contains synthetic offline previews from `tools/render_preview`, not Windows capture evidence.

---

## 5. Documentation sync items for Release Steward (outside the three updated benchmark docs)

The three refreshed files (`evaluation.md`, `methodology.md`, `review-fixes-verification.md`) are current and consistent; minor wording fixes are listed in R3-4. Remaining stale items elsewhere:

1. **`README.md`**
   - Line 35: “Eligible words are 1–33 characters” → “32-letter word core plus optional trailing punctuation/Unicode suffix”; qualify “without rewriting ordinary valid words” with the measured fresh-primary results/limitations (R3-1/R3-2/R3-5) or link to evaluation limitations; include final fresh-primary numbers or point clearly to evaluation as current.
   - Line 47: update glass wording from “a frame is used for at most 480 ms” to per-column lifetime/fade/invalidation wording matching `backdrop.rs`.
   - Line 39: “Valid source words … left alone” is still an overclaim given residual adversarial cases; add “tested valid source words/within benchmark suites” caveat and link to limitations.
2. **`V9.md`**
   - Lines 20/22: reconcile “word over 33 UTF-16 units”/“Eligible words are 1–33 characters” with the 32-letter-core+optional-suffix engine limit (auto-edit may still read up to 33 typed keys).
   - Line 22/30: qualify blanket valid-source-word/unknown-word claims with the documented residual limitations; line 42 glass paragraph should use per-column TTL/fade wording.
3. **`docs/V9-DEVLOG.md`**
   - Line 10: replace “verified for `b686302` / interactive verification, independent review pending” with final working-tree round-1/2/3 hardening state; note reviews complete and CI/artifact need rerun on final commit.
   - Lines 32-36: replace pre-review DEV table (99.88/99.84/99.37 seq; 97.34/98.68/96.69 fresh) with final round-2 fresh-primary 96.81/97.62/95.60 and seq 96.81/97.62/95.92, 0 FPs; add sealed final 96.70/97.11/95.20 fresh (96.70/97.11/95.78 seq), non-blind disclosure and preserved blind 8-FP results.
   - Lines 38-53: CI run `50389346930`, 129 Windows/32 core tests, archive sizes/hashes are for `b686302`; update after rerun on final commit (current tests: 54 core, 141 bin, 4 plugin; plugin still not run in CI).
   - Lines 69, 72-77, 115, 117, 135-137, 143, 184-185: update agent statuses/“32 core tests”, pending review/interactive/evidence text, `b686302` references, and commit table.
   - Line 90: “1-33 typed key positions” and “retries at 10/30/50 ms” are stale; code is max 33 keys and `RETRY_MS = [4, 12, 24]` (`auto_edit.rs:37`); update manual/auto wording.
4. **`docs/release/v9.0-release-candidate.md`**
   - Lines 3, 10: status/RC commit `b686302` → final commit after hardening; rerun CI and package; update artifact/checksum/size table (lines 44-70) and recorded metrics to final fresh-primary numbers; update test counts to 54 core + current bin/plugin counts; replace independent-review checkbox line 39/pending line 88 with links to all three review reports; update interactive Windows evidence/licensing/scratch-path pending items (lines 40, 86-91). Keep it draft until Windows evidence and sync complete.
5. **`docs/benchmarks/performance.md`**
   - Snapshot/audit is explicitly `b686302` with pre-hardening hashes/source hashes and old sequential metric 99.88% (lines 9, 131, 738); label as historical pre-review snapshot or refresh for the final candidate; line 338 uses old “token ≤33 chars” wording; remove local scratch paths (lines 77-121).
6. **`docs/benchmarks/short-word-context-analysis.md`**
   - Historical 99.88% table (lines 45, 487) is pre-hardening; label as historical or refresh; remove local scratch paths (lines 12, 24, 607).
7. **Evidence/hygiene:** decide whether to keep/remove untracked `v9-evidence/` + `tools/render_preview/`; if kept, label clearly as synthetic offline previews, not interactive Windows evidence. Resolve missing top-level `LICENSE`. After editing `V9.md`/`README.md`/notices, rerun packaging and update all recorded archive hashes; update `THIRD-PARTY-NOTICES`/artifact records only after Windows CI passes on the final commit.

---

## 6. Bottom line

The required round-1 and round-2 hardening is substantively complete and independently reproducible: all requested probes pass, 54/54 core tests pass, the locked evaluator and DEV outputs match the documented hashes, the updated evaluation is honest about fresh-session primacy and non-blind sealed re-evaluation, and N7's timer/wake behavior is fixed and tested. Fresh adversarial probing still finds residual text-corruption edge cases in the punctuation-key path (R3-1), lowercase/Title acronym variants (R3-2), minor prompt-guard gaps (R3-3), and small doc/empty-context leftovers (R3-4/R3-5). These should be added to the documented limitations or addressed in a post-RC patch; with the stale docs synced and Windows runtime/interactive evidence completed, the candidate is suitable for v9.0 release-candidate progression, not yet an unconditional stable release.
