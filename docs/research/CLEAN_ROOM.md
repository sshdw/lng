# LNG Clean-Room and Provenance Firewall

Date: 2026-12-19. Applies to every contributor, agent and reviewer working on
LNG v10 and later (code, data, benchmarks, research notes, packaging). This
document sets procedural rules; it is not legal advice. Outbound licensing is
unresolved (D5): no top-level `LICENSE` exists and none may be invented or
chosen without the owner. See `docs/research/REFERENCES.md`,
`docs/PROVENANCE.md`, `THIRD-PARTY-NOTICES.txt` and
`docs/benchmarks/NOTICE.md`.

## 1. Code firewall

### Allowed inputs for implementation

Implementers may work from:

1. LNG's own repository source, tests and documentation (including its git
   history), except that third-party-adapted portions remain governed by their
   own license and attribution (currently the MIT-licensed Switch Please v8.1
   baseline; see Section 4).
2. Public API documentation and platform contracts (for example Microsoft
   Learn pages for Win32/UIA/TSF/DPI/Direct2D/DirectComposition) — API facts,
   signatures and documented behavior only.
3. Behavioral requirements and specifications recorded in LNG docs
   (`SPEC.md`, `README.md`, `V9.md`, `docs/research/REFERENCES.md` summaries,
   benchmark methodology), expressed as what the application must do rather
   than how a competitor implements it.

### Prohibited sources and actions

Do **not** read, copy, paraphrase, translate, port, decompile or otherwise
derive LNG code, tables, models, assets or tests from:

- KeySwitch (GPL-3.0-or-later), Mahou (GPL-2.0), XNeur (GPL-2.0),
  FluentSwitcher (GPL-3.0), Ghbdtn (MPL-2.0), or any other GPL/AGPL/MPL/
  SSPL/proprietary project;
- Switcher (MIT) or any other MIT competitor without review, attribution and
  notice updates (its notices acknowledge Mahou GPL-2.0 ideas; do not copy it);
- Yandex Punto, AML Maple, Caramba Switcher or other closed-source products
  (no decompilation, disassembly, binary inspection, string/resource
  extraction, or asset/icon/screenshot copying);
- competitor dictionaries, word-frequency lists, trigram/n-gram tables,
  trained weights/ONNX/FTRL models, fixtures, benchmarks or test cases.

Also prohibited:

- Adding GPL/MPL/AGPL/SSPL/proprietary code, data, models or assets anywhere
  in the repository, build script, dependency set, generated artifact or test
  fixture.
- Running competitor binaries, installers or online services at build time,
  test time or runtime to generate LNG tables, word lists, tests, fixtures or
  "expected" outputs (behavioral observations in R1 are already recorded in
  `docs/research/REFERENCES.md`; do not mine competitor outputs).
- Copying page prose or code samples from vendor documentation into LNG;
  write original code against documented API behavior and check terms where
  reuse is intended.
- Hiding provenance, removing existing attribution, or adding an outbound
  `LICENSE`/package license field without the owner's decision.

### Clean-room workflow for new work

1. Write or update a behavioral specification (inputs, outputs, edge cases,
   safety/privacy constraints) without referencing competitor source.
2. Implement from LNG source + public API docs + that specification.
3. If an implementer has read prohibited source for a component, wall them off
   from implementing that component; use a separate implementer/reviewer.
4. Review for suspicious similarity (identifier names, comments, constants,
   tables, test vectors, layout/ordering) to prohibited or unreviewed sources.
5. Record the sources actually consulted in the PR/commit description.

## 2. Data firewall and provenance for future contributions

### Data classes

- **Allowed by default:** original LNG-authored work (slang lists, authored
  special/informal fixtures, original tests); Tatoeba CC BY 2.0 FR full
  exports (attribution Tatoeba Association and Tatoeba contributors, change
  notice, pinned hashes); Tatoeba CC0 exports (CC0 1.0).
- **Conditional (requires recorded license, notice, review):** CLDR (Unicode
  License v3), GitHub Docs (CC BY 4.0), other permissive data with complete
  attribution; CC BY-SA 4.0 (Wiktionary/Kaikki, Wikipedia, FrequencyWords,
  wordfreq) only with attribution + share-alike + change notice, isolation,
  and owner/legal review before training/shipping. **No CC BY-SA data is
  currently used.**
- **Behavioral only / prohibited as data:** all-rights-reserved sources
  (Gramota, ADS, Yandex/Punto, AML Maple, Apple, Microsoft Learn page text),
  Urban Dictionary scrapes, private chats/messages/logs, social-media scrapes,
  competitor lists/tables/models/tests, unlicensed or unversioned word lists,
  datasets with unclear provenance, user data or telemetry.

### Contribution requirements

Every new or modified data source, list, table, fixture, benchmark row or
committed benchmark excerpt must include a provenance record (in the PR and in
`docs/PROVENANCE.md` / `THIRD-PARTY-NOTICES.txt` / `docs/benchmarks/NOTICE.md`
as applicable):

1. Source title, URL, access date, snapshot/version and download hash
   (SHA-256 of source and derived artifacts).
2. License name/URL, full required notice/attribution lines, and allowed-use
   classification (behavioral only vs data-compatible vs prohibited).
3. Transformations and split rules (filtering, tokenization, hashing,
   truncation, dev/sealed partition) and change notice.
4. Clean-room attestation: source contains no competitor code/tables/models/
   tests and no private user data.
5. Reviewer sign-off and confirmation that existing LNG attribution is
   preserved.

Additional rules:

- Fresh v10 vocabulary must remain **original LNG work or behavioral** unless a
  data-compatible license is recorded and satisfied; do not lift entries from
  Wiktionary/Kaikki, Wikipedia, GitHub Docs, Gramota, ADS or product pages.
- Do not mix incompatible-license data in one artifact. Keep CC BY-SA data
  isolated and out of shipped models until reviewed.
- No new Rust/Python/Node dependency without a license audit (SPDX metadata,
  bundled license texts, NOTICE file if any, checksum, entry in
  `THIRD-PARTY-NOTICES.txt`). Python tools stay standard-library only unless
  reviewed.
- Benchmarks: main suite is Tatoeba CC BY 2.0 FR; special/informal are
  authored original work. Never copy Tatoeba sentences into authored suites.
  Committed outputs containing Tatoeba excerpts must carry
  `docs/benchmarks/NOTICE.md` attribution. Sealed files are frozen and
  non-blind; do not tune on them or add sealed rows to training data.
- **Release/data handling:** ship data only in versioned releases built from
  pinned sources; no background/runtime fetching, auto-download or updater;
  all embedded data must match recorded hashes. Future local personalization
  must stay local, bounded and user-controlled with **no raw logs**, no
  telemetry and no network upload by default; do not persist raw typed text or
  context.
- **Outbound license:** do not add `LICENSE`, select an SPDX outbound license,
  or present third-party notices as an LNG outbound license. Report any
  licensing ambiguity to the owner; project-wide outbound licensing remains an
  owner decision before stable distribution.

## 3. Approved existing third-party material

- **Switch Please (MIT, Copyright (c) 2026 Oleksii Ozerov):** v8.1 detector
  profiles, scoring and development corpus adapted and attributed in
  `THIRD-PARTY-NOTICES.txt`; preserved in `crates/lng-core/src/v81.rs`,
  `profiles_v81.rs`, `eng.bin`/`rus.bin` and legacy `src/correction/`. Do not
  extend with new copied Switch Please material without review; the v9/v10
  engine is an independent implementation.
- **Tatoeba CC BY 2.0 FR / CC0:** documented in `THIRD-PARTY-NOTICES.txt`,
  `docs/PROVENANCE.md`, `docs/benchmarks/NOTICE.md`.
- **Rust crates in `Cargo.lock`:** 15 registry crates; 14 are
  `MIT OR Apache-2.0` and `unicode-ident 1.0.27` is
  `(MIT OR Apache-2.0) AND Unicode-3.0`. Verified offline with full texts in
  `THIRD-PARTY-NOTICES.txt`. No crate ships a NOTICE file.
- **Original LNG material:** v9/v10 engine code, `tools/slang_en.txt`,
  `tools/slang_ru.txt`, authored special/informal benchmarks and docs.

## 4. Review instructions

Reviewers must check and record (commit SHA, files, commands, outcome):

### For code PRs

- [ ] Implementation inputs were only LNG source, public API docs and recorded
      behavioral requirements; PR states sources consulted.
- [ ] No copied/translated/ported code, tables, constants, comments, tests or
      assets from GPL/MPL/proprietary or unreviewed MIT competitors; look for
      suspicious parallel naming/ordering and large literal tables.
- [ ] No competitor binaries, installers, services or network calls in build,
      tests or runtime.
- [ ] No new dependency unless `Cargo.lock`, license texts/attribution and
      `THIRD-PARTY-NOTICES.txt` are updated; no new NOTICE file overlooked.
- [ ] Existing attribution untouched; no outbound `LICENSE` or license field
      added; no credentials/personal data added.
- [ ] Runtime privacy rules hold: local-only, no telemetry/network/updater,
      no raw logs/typing history, no clipboard, no competitor data.

### For data/benchmark PRs

- [ ] Provenance manifest complete (source URL/date/version/hash, license,
      attribution, transformations/splits, allowed-use class, attestation).
- [ ] License compatibility checked; CC BY-SA/AGPL/GPL/MPL/proprietary data
      absent unless explicitly owner/legal-approved and isolated.
- [ ] No copied usage-dictionary entries; vocabulary is original/behavioral
      unless licensed and attributed.
- [ ] No private chat/user data/scraped logs; no competitor lists/tables/tests.
- [ ] Hashes recomputed where feasible; `docs/PROVENANCE.md`,
      `THIRD-PARTY-NOTICES.txt` and `docs/benchmarks/NOTICE.md` updated.
- [ ] Train/dev/sealed split integrity: sealed never used for table building or
      tuning; committed Tatoeba excerpts carry the CC BY 2.0 FR notice.

### For research/doc PRs

- [ ] Every external claim/source has URL, access date, displayed license and
      allowed-use label (behavioral vs data-compatible); unverified URLs are
      flagged, never fabricated.
- [ ] No competitor code/data/assets/tests embedded in docs or examples.

### Escalation

Stop and escalate to the owner for: ambiguous or missing license, any
copyleft/share-alike/proprietary reuse proposal, CC BY-SA data ingestion,
new dependency/data without provenance, suspected copying, sealed-set
contamination, or any outbound-license question. Outbound licensing (D5) remains
unresolved and is not decided by this document or by
`THIRD-PARTY-NOTICES.txt`.

### Attestation template

> I confirm this contribution uses only LNG source, public API documentation,
> behavioral requirements and data whose provenance, license, attribution and
> hashes are recorded as required. I did not copy, translate or port
> competitor code, tables, models, assets or tests, did not use competitor
> binaries/services or private user data, and preserved existing LNG
> attribution.
