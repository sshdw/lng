# Changelog

All notable changes to LNG are recorded here. Version `10.0.0-rc.1` is a **pre-release**; [v9.0.1](https://github.com/sshdw/lng/releases/tag/v9.0.1) remains the latest stable release. Baseline for this release: `768e670cda236d718dcb90c4c6985c7c8dd33bf5` (v9.0.1).

## 10.0.0-rc.1 — 2026-12-19 (pre-release)

Scope is correction safety, bounded local personalization groundwork, transactional auto-edit/cue, Liquid Glass correctness, packaging/CI hardening and documentation/evidence. No new third-party dependencies, installer, auto-updater, network access or telemetry were added.

### Added

- **Structured v10 correction decision API:** `decide_context`/`Decision` with action, output, trigger, confidence, reason and feature vector; legacy `correction_context` routes through the same decision path.
- **Context-aware short-word and typo handling:** bounded one-edit typo search with literal fallback under strong context (e.g. `ghvdtn` → `привет` strong / literal `прмвет` or abstain weak); casual-context override for `cfg` → `сап` with lexical casual cues; fixes for `'n` → `эт`, `[p` → `хз`, `ye`/`Ye` → `ну`/`Ну`, `рш` → `hi`, `jr` → `ок`; mixed-language and structural context guards; short slang/dev/gaming lexicon additions (`чд*`, `бл*`, `эт*` and 173 other original entries).
- **Public acceptance suite:** `tests/v10_acceptance.tsv` + `crates/lng-core/tests/v10_acceptance.rs`, 293 independently authored rows with metadata, positive/negative twins, isolated adjudication and sequential session groups (293/293 passing).
- **Bounded local personalization core and Windows host (engine wiring deferred):** schema v3 keyed store (`personal.dat`), DPAPI user-scope key (`personal.key`), SipHash-2-4 keyed IDs, coarse context buckets, 512-entry bound, 30-day half-life/180-day expiry, replay high-water mark, atomic writes, quarantine/recovery and non-destructive wrong-key handling; explicit-feedback snapshots bound to hashed UIA element identity and pre-write barrier epoch; tray **Learn my corrections locally** and **Reset learned corrections**. Learning is effectively enabled by default when Auto-correct is on. **Learned events do not yet change correction output.**
- **Transactional auto-edit safety seams and default-deny surface policy:** `edit_guard` pure module for surface/ownership admission, UIA editability evidence, session quarantine (bounded, no text), bounded readback (4/12/24 ms, 64 ms budget), bounded single-flight layout confirmation (4/12/24/48 ms, 100 ms budget), verified-edit cue gate/state/geometry and quota-safe identity; default-deny for terminals/consoles/shells, IDEs/code editors, Explorer/Search/dialog/secret hosts and unknown process evidence.
- **Verified-edit cue:** one-shot ~1 s in-pill `EN → RU` / `RU → EN` slot, displayed only after verified automatic text replacement and confirmed target layout; never activates the pill, never overlaps labels, never cues manual edits, clears on typing/focus/layout/expiry, respects reduced motion and high contrast.
- **Liquid Glass v10 optics and lifecycle:** retention-weighted `Frame::stats_at`, live-neighbour interpolation at column expiry, power/session/lock invalidation (`WM_POWERBROADCAST`, `WM_WTSSESSION_CHANGE`, best-effort `WTSRegisterSessionNotification`), subtle radial 3-channel dispersion, near-neutral shell/idle ink, bounded adaptive highlight/capsule gradient, analytic edge coverage, physical-pixel line floors, production-matched supersampling in previews.
- **v10 synthetic offline evidence:** reproducible `v10-evidence/` panels (refraction, v8.1/v9 comparisons, colorful/patterned backdrops, DPI edges, TTL fallback) with pinned `v8.1`/`v9.0.1` comparisons, determinism/non-zero assertions, rendered contrast and memory/timing measurements.
- **Documentation and provenance:** `V10.md` user guide, v10 evaluation report, this changelog, RC release checklist, surface test matrix, Windows manual verification matrix and safe fixture probe; updated data provenance and third-party notices for v10 tables/slang additions; verification of full third-party license texts/attribution records.
- **Packaging/CI hardening:** strict SemVer prerelease support in `scripts/package.ps1`, major-10 guide routing to `V10.md`, exact archive entry-set assertions, dual checksum verification, `SOURCE-COMMIT.txt` binding, `scripts/verify_package.ps1`, workflow preflight for exact checked-out commit/version/lockfile/guide/manifest, separate artifact download-and-reverify job.

### Changed

- Workspace versions and lockfile updated to `10.0.0-rc.1`; manifest assembly identity `10.0.0.0`; packaging output `LNG-v10.0.0-rc.1-Windows-x64.zip` + `.sha256`.
- Embedded lexicons rebuilt with original v10 slang additions: `en.lex` 46,076 entries (45,000 corpus + 1,076 slang), `ru.lex` 78,658 entries (75,000 + 3,658); trigrams and raw Tatoeba source hashes unchanged.
- Focus/pill re-show policy hardened (`explicit_password: Option<bool>` canonical representation, explicit non-password required for external/hidden re-show, bounded UIA transient retry, witness/element identity checks).
- Auto-edit flow changed from blind single-write to capability gate → pre-check → single write → bounded readback → layout request → bounded layout confirmation → cue; layout confirmation decoupled from the UIA worker.
- Evaluation and docs label validation vs final holdout honestly: `sealed_v10` is non-blind development; `final_v10` is reserved and untouched at draft time.

### Fixed

- `cfg` in casual Russian context now converts to `сап` only with lexical casual cues; protected English/code/config/identifier/uppercase uses remain unchanged.
- Short punctuation-key/apostrophe tokens (`'n`, `[p`) and short slang/context collisions (`ye`/`Ye`, `рш`, `jr`) corrected/guarded consistently; `ghvdtn` typo completion requires strong context.
- Typo/guard regressions closed (punctuation typo handling, short lexical targets, shell/URL/code/config guards); engine invariants updated for lexicon-backed short slang targets.
- Personalization integrity/replay bugs fixed: global stamp replay floor persists across prune/conflict/eviction, wrong-key loads are non-destructive, atomic replacement failures clean temp files, UIA runtime-id SAFEARRAY parsing hardened, feedback bound to focused element identity.
- Glass: expired columns no longer contaminate frame statistics or seam interpolation; stationary fade/timer scheduling corrected; preview baseline pinned to `v8.1` (no longer compares `main` to v9 HEAD); 200% production supersampling mismatch removed from previews.
- Packaging: prerelease SemVer accepted, numeric/`System.Version` casts removed, stale dist artifacts cleaned safely, build paths rejected in binaries, archive/file/manifest checks fail closed.

### Security

- Default-deny surface policy for terminals/consoles/shells, code editors/IDEs, dialogs, Explorer/Search and secret stores; fail-closed on missing/incomplete process evidence; password/read-only denial precedes class/process checks; bounded, text-free quarantine.
- No network, telemetry, clipboard or logs. Personalization stores only keyed identifiers/counters/stamps in DPAPI-protected custody with atomic writes and quarantine; feedback snapshot is memory-only and bounded.
- Packaging hygiene rejects leaked local build/account paths in PE files; archive extraction rejects unsafe paths/duplicates/unexpected entries; artifact verification binds exact commit/version.

### Docs

- Rewrote `README.md` as a v10.0.0-rc.1 pre-release overview (v9.0.1 remains stable); added `V10.md`; kept `V9.md`/`V81.md` as historical/rollback guides.
- Added `docs/benchmarks/v10-evaluation.md`, `docs/testing/V10-TEST-MATRIX.md`, `docs/release/v10.0-release-candidate.md` and `docs/CHANGELOG.md`.
- Updated `docs/PROVENANCE.md` and `THIRD-PARTY-NOTICES.txt` with v10 table hashes/counts, slang provenance, derived artifact hashes and v10 evaluation data provenance while preserving third-party license texts and attributions.
- Outbound project license remains unresolved (**D5**); no root `LICENSE` added.

### Tests

- Linux aarch64 (2026-12-19): `lng-core` 68 library + 28 personalization core + 11 engine invariants + public acceptance 293/293; `edit_guard` 24 pure; `personal_host` 20 pure; `render_preview` 7/7 Python and 36 stub glass/backdrop tests.
- Windows-target `cargo check --locked --target x86_64-pc-windows-msvc --tests` passes (compile-only).
- **Pending at draft time:** Windows-native CI build/tests/package/artifact re-verification, interactive Windows verification (manual sections A–F), the local probe script, native Windows performance/memory measurements and the reserved `final_v10` holdout evaluation.

### Release

- Draft release identity: `v10.0.0-rc.1` (pre-release; v9.0.1 stays Latest), archive `LNG-v10.0.0-rc.1-Windows-x64.zip` with sidecar `.sha256`, guide `V10.md`.
- CI run links, exact final commit/tag target, artifact hashes and final-holdout metrics are **to be filled in the final release notes follow-up**; nothing is invented here.

### Known limitations in 10.0.0-rc.1

- Validation targets for ordinary recall (92.26% vs ≥99%), 1–2/3–5 letter recall, slang (72.95% vs ≥97%), mixed-language target recall (68.95%; token accuracy 97.01%), typo exact spelling (37.92%) and high-risk code/identifier FP (6.25%) are **unmet**; overall validation FP rate 0.036% meets ≤0.1% but final holdout is pending.
- Personalization host is not wired to engine scoring and has no live Windows verification.
- No live Windows v10 verification exists for UIA/hooks/SendInput/layout confirmation/undo/cue/glass/power-session/personalization; `v10-evidence/` is synthetic offline output. Glass body refraction is TTL-bound. Outbound license unresolved (D5). See [docs/benchmarks/v10-evaluation.md](benchmarks/v10-evaluation.md) and [docs/testing/V10-TEST-MATRIX.md](testing/V10-TEST-MATRIX.md).
