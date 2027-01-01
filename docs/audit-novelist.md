# E6 Novelist register audit

Scope: 147 original register rows in `implementation-register.jsonl`. IDs below are immutable register IDs. Each row inherits its module/test/gap key. Tests name relevant coverage, not a claim that every acceptance clause ran. Paths in keys are relative to `crates/` unless prefixed by `sdk/`, `docs/` or `target/`. Some grouped paths omit the `.rs` suffix.

## Evidence and limits

`target/p5-rc/rc-test.log` records the locked workspace test run. `target/p5-final/ignored-summary` records explicit ignored-test runs; neither proves interactive acceptance on its own. `target/p5-final/novelist/` contains isolated desktop captures and check script. [P2 acceptance and baseline](desktop-parity-restoration.md) and [UX evidence](novelist-writing-workspace-ux.md) distinguish observed behavior from source inspection. Preserve open items when the tested scope is narrower than the requirement.

## Module and evidence keys

**G1 · N1–N3b**
- Owners: qt-novel/src/package.rs; qt-app/src/desktop/project/packages.rs; qt-app/src/layouts.rs; qt-extensions/src/registration.rs
- Checks: qt-extensions tests; sdk/check-layout-migration.py
- Limits: Package identity and grants are separate from editor ownership. CLI revocation and provider substitution require explicit live checks.

**G2 · N4–N4c**
- Owners: qt-novel/src/story/bible.rs, entities.rs, continuity.rs; qt-novel/src/package/{bible,compare,feedback}.rs; qt-app/src/manuscript/{bible,editions.rs,preview}.
- Checks: qt-novel/tests/{bible,feedback,variants}.rs; sdk/check-passage-review.py
- Limits: P2a/P2c initial desktop exposed missing alternate open, line diff, comment export and reopen; subsequent P2a/c runs verified those restored actions on disposable copies.

**G3 · N5–N5c**
- Owners: qt-novel/src/reader/{routes,playtest}.rs; qt-novel/src/structure/{paths,rules}.rs; qt-novel/src/package/{formats,twee}.rs; qt-novel/src/publish.rs
- Checks: qt-novel/tests/{playtests,publication_boundary,conditional}.rs
- Limits: Reader projection and author data must remain separate; P2d records the current-route and map checks on Legacy Coast.

**G4 · N6–N6**
- Owners: qt-app/src/layouts.rs; qt-app/src/desktop/project/packages.rs; qt-app/src/files/navigator.rs
- Checks: sdk/check-layout-migration.py; target/p5-final/novelist/
- Limits: Dock snapshots cover a subset of presets and widths; keyboard and draft return need separate evidence.

**G5 · N7–N7c**
- Owners: qt-novel/src/{writer_profile,writer_metrics.rs}; qt-app/src/files/context.rs; qt-app/src/manuscript/preview.rs
- Checks: qt-novel/tests/{style_exports,review}.rs
- Limits: Citation identity and source drift are separate from model quality; no general style-quality claim.

**G6 · N8–N8a.4c**
- Owners: qt-novel/src/story_context.rs; qt-novel/src/story_context/{expansion,route,related}.rs; qt-app/src/files/context.rs
- Checks: qt-novel/tests/{story_context,route_context}.rs; sdk/check-memory-desktop.py
- Limits: Only approved and scoped evidence can enter a reviewed request; model and embedding execution require explicit approval.

**G7 · N8a.5–N8b.2j**
- Owners: qt-novel/src/story_ledger.rs; qt-novel/src/story_ledger/{passages,decisions,impact,evidence}.rs; qt-novel/src/book/project_history.rs; qt-app/src/files/context/impact.rs
- Checks: qt-novel/tests/{story_ledger,corrections}.rs
- Limits: History and derived evidence invalidation need both snapshot paths and legacy recovery checks; tests are not a substitute for live reopen.

**G8 · N8c–N8c.7**
- Owners: qt-novel/src/reader/{routes,contracts,facts,variants}.rs; qt-novel/src/reader/routes/; qt-novel/src/story/condition.rs
- Checks: qt-novel/tests/{route_context,contracts,conditional,conditional_canon}.rs
- Limits: Repeated visits and disclosure depend on exact route replay; raw author state remains private.

**G9 · N8d–N8d.9**
- Owners: qt-novel/src/reader/{playtest,coverage,threads}.rs; qt-app/src/manuscript/preview/{playtest,model_reader,threads,variant}.rs
- Checks: qt-novel/tests/{playtests,review,corrections,story_threads}.rs
- Limits: Deterministic playtests do not establish human reader quality or external model behavior.

**G10 · N8e–N8e.5**
- Owners: qt-novel/src/story_context/{editorial,route}.rs; qt-novel/src/reader/facts.rs; qt-novel/src/package/; qt-app/src/files/context/routes.rs
- Checks: qt-novel/tests/{route_context,publication_boundary,review}.rs
- Limits: Author and reader projections have different authority; verify exclusions at publication and at each scoped request.

**G11 · N9–N9a.5**
- Owners: qt-novel/src/twine.rs; qt-novel/src/twine/{source,parts,harlowe}.rs; qt-app/src/manuscript/sugarcube.rs
- Checks: qt-novel/tests/{twine_native,twine_harlowe}.rs
- Limits: Source-backed constructs remain editable; static analysis is deliberately incomplete.

**G12 · N9b–N9c.8**
- Owners: qt-novel/src/twine/{edit,reimport,recovery,archive,arrange}.rs; qt-novel/src/sugarcube/; qt-app/src/manuscript/sugarcube/
- Checks: qt-novel/tests/{twine_reimport,twine_recovery,twine_archive,twine_arrange,sugarcube_state}.rs
- Limits: Stable IDs and reviewed source revisions matter; static fixtures alone cannot establish native runtime equivalence.

**G13 · N9d–N9e.2**
- Owners: qt-novel/src/twine/{playable,theme}.rs; qt-app/src/manuscript/sugarcube/player/
- Checks: qt-novel/tests/{twine_publish,twine_theme,sugarcube}.rs; sdk/check-sugarcube.cjs
- Limits: The N9e matrix covers tested features only. Linux author playback and nine native Windows browser cases passed. A supported Chrome or Chromium installation is required. The [macOS source and module checks](novelist-sugarcube-roundtrip.md#macos-private-player) share the Unix launcher. Packaged Windows and native macOS author playback remain open.

**G14 · N9f–N9f.4z**
- Owners: qt-novel/src/twine/{harlowe,playable,theme}.rs; qt-app/src/manuscript/sugarcube/player/{browser.rs,harlowe.js,route.rs}; qt-app/src/manuscript/sugarcube/
- Checks: qt-novel/tests/twine_harlowe.rs; sdk/check-harlowe.cjs; sdk/check-harlowe-compatibility.cjs
- Limits: Bracken and Glass Observatory stock/Qt traces and reviewed media were independently exercised. Native source is preserved; structured coverage is partial. Relative media packaging is bounded, static and reviewed. No macOS/Windows player parity established.

**G15 · N10–N10b.3**
- Owners: qt-novel/src/{outline,outline.rs}; qt-app/src/files/{outline,outline.rs}; qt-novel/src/outline/incremental.rs
- Checks: sdk/check-writer-page.py; qt-novel/src/outline/incremental/
- Limits: Live outline and parser qualification cover the documented fixtures; wider parser use remains scoped to the measured workloads.

**G16 · N10c–N10c.3c**
- Owners: qt-novel/src/story/symbols.rs; qt-app/src/files/outline/{story,probe}.rs; qt-app/src/manuscript/bible/records.rs
- Checks: qt-novel/tests/bible.rs; sdk/check-writer-page.py
- Limits: Unconfirmed or ambiguous names and unverified routes must remain withheld.

**G17 · N10d–N10e**
- Owners: qt-novel/src/story/continuity.rs; qt-novel/src/story_context/editorial.rs; qt-app/src/files/writer/corrections.rs
- Checks: qt-novel/tests/{corrections,story_context}.rs
- Owner154 checked the optional Rhai grant and bounded active heading projection with `sdk/check-navigation-page.py`. Only the host resolves an anchor. No Wasm or native script bridge was tested for navigation.
- Owner156 checked grouped edits in Source and Page using `sdk/check-group-alias.py`. Two drafts, cancel, group undo/redo, prior edits, external disk changes and grant revocation were exercised. Disk persistence is per file. See [N10e checks](novelist-manuscript-outline.md#reviewing-several-drafts-together).

**G18 · N11–N11d**
- Owners: qt-app/src/files/draft_preview.rs; qt-app/src/viewport.rs
- Checks: docs/novelist-vello-preview-plan.md
- Limits: Open: no paired Vello qualification established by the release logs; GPU, scale, shaping, memory and benchmark decisions require separate evidence.

**G19 · N12–N12b**
- Owners: qt-app/src/files/{page,logical,syntax}.rs and qt-novel/src/page.rs, page/{emphasis,table}.rs
- Checks include sdk/check-writer-page.py, sdk/check-editor-accessibility.py [soft-line formatting](novelist-writing-workspace-ux.md#formatting-across-a-line-break) with sdk/check-partial-emphasis.py --soft-lines, and the [caret, emphasis and table scenarios](novelist-writing-workspace-ux.md#keeping-the-caret-with-the-prose).
- Limits: Formatted editing is limited to supported structures. Wider IME, accessibility and cross-platform fidelity require qualification.

**In-page illustration check**. On isolated Linux `75854d1cd4ac`, run `python3 sdk/check-page-illustration.py QT OUT CLI --inline` and repeat with `--jpeg`. The [image and description](novelist-writing-workspace-ux.md#show-an-illustration-on-the-page) appeared between the two text lines. The PNG measured 64 × 32 and the oriented JPEG 32 × 64. Hiding and reopening retained the position of the preceding line. Click and clipboard checks hit the correct preceding, following and description lines. Editing the description cleared the image. Save and undo restored the exact document and unchanged asset. No novel metadata or model calls were needed. Separate modal checks on `f9b01803` also refused missing and symlinked images. The picture is explicitly loaded and cached until dismissed or invalidated. With `--inline --wrapped`, a [three-line caption](workspace-examples/compose-wrapped-illustration.png) preserved the hit targets, first word edit and undo. Deleting the local asset kept the pinned snapshot, reopening displayed an error and restoring the asset allowed a fresh load. Platform accessibility still needs qualification.

**G20 · N13–N13d**
- Owners: qt-app/src/manuscript/sugarcube/; qt-app/src/files/{navigator,draft_preview}.rs; qt-app/src/manuscript/preview.rs
- Checks: docs/novelist-writing-workspace-ux.md; sdk/check-passage-review.py
- Limits: Central story editing, direct tests, resume and review have scoped desktop evidence; active-story breadcrumb and pinned context were tracked separately.

## Register index

| Register ID | Requirement | Key |
|---|---|---|
| `a5cadce4e4eb` | N1 | G1 |
| `c8a9c2033f6e` | N2 | G1 |
| `55d12c272002` | N3 | G1 |
| `90061770bdb5` | N3a | G1 |
| `114d5348266d` | N3b | G1 |
| `7df0f5d77a05` | N4 | G2 |
| `8980ee3aae3a` | N4a | G2 |
| `7e7b77a2195d` | N4b | G2 |
| `d10ca0bd6f01` | N4c | G2 |
| `6076e427f10b` | N5 | G3 |
| `092e2b91fd21` | N5a | G3 |
| `f48985c7764a` | N5b | G3 |
| `a67613505a96` | N5c | G3 |
| `dba42eabab0d` | N6 | G4 |
| `523236d45319` | N7 | G5 |
| `fd272b45f017` | N7a | G5 |
| `6903791f5cab` | N7b | G5 |
| `e5509df39a22` | N7c | G5 |
| `0f296badc9f5` | N8 | G6 |
| `6a135ed8bb3b` | N8a | G6 |
| `22c60d246229` | N8a.1 | G6 |
| `ec54d5731bbb` | N8a.2 | G6 |
| `773aac8f3929` | N8a.3 | G6 |
| `1a23fbb518bd` | N8a.4 | G6 |
| `63923551c628` | N8a.4a | G6 |
| `6cbcfd150dad` | N8a.4b | G6 |
| `b5507a0f2b3a` | N8a.4c | G6 |
| `60faf1b58cc2` | N8a.5 | G7 |
| `68b8f56f410e` | N8b | G7 |
| `7d876a5a671d` | N8b.1 | G7 |
| `b05020a81476` | N8b.2 | G7 |
| `bfa1fe81e1ce` | N8b.2a | G7 |
| `d7975aa592c3` | N8b.2b | G7 |
| `97cb5f7b9108` | N8b.2c | G7 |
| `4f1621d0319f` | N8b.2d | G7 |
| `ca416873c832` | N8b.2e | G7 |
| `4e694aa543a5` | N8b.2f | G7 |
| `7040368661f7` | N8b.2g | G7 |
| `bbe2b0c24e57` | N8b.2h | G7 |
| `20c498ac6292` | N8b.2i | G7 |
| `03e1da5f79c3` | N8b.2j | G7 |
| `a689284fde1c` | N8c | G8 |
| `c0f08b9a0653` | N8c.1 | G8 |
| `e85ac0997fc3` | N8c.1a | G8 |
| `a0626a54a0cd` | N8c.2 | G8 |
| `d988f12700b4` | N8c.3 | G8 |
| `71cfcdaa8d70` | N8c.4 | G8 |
| `7eebab6d4271` | N8c.5 | G8 |
| `12486293dd85` | N8c.6 | G8 |
| `67f703779915` | N8c.7 | G8 |
| `4b5e268b71bf` | N8d | G9 |
| `6536c4032ba7` | N8d.1 | G9 |
| `73867146035c` | N8d.2 | G9 |
| `c38ed23f60c3` | N8d.3 | G9 |
| `01098c8ff9a0` | N8d.4 | G9 |
| `96976675ef5d` | N8d.5 | G9 |
| `310e10d9b4c7` | N8d.6 | G9 |
| `6cdac32e56de` | N8d.7 | G9 |
| `7c1dcd2f0b95` | N8d.8 | G9 |
| `5819b47e8104` | N8d.9 | G9 |
| `13f43b166938` | N8e | G10 |
| `482fec10806b` | N8e.1 | G10 |
| `c9b8a95d5b64` | N8e.2 | G10 |
| `bdadafe6f59c` | N8e.3 | G10 |
| `0bf0a7dcd9f2` | N8e.4 | G10 |
| `58c19ae6b9d0` | N8e.5 | G10 |
| `bb71525fcd4c` | N9 | G11 |
| `05190f561a9a` | N9a | G11 |
| `0208f31a8537` | N9a.1 | G11 |
| `fa4dc0ac23c3` | N9a.2 | G11 |
| `89a6494e8bf2` | N9a.3 | G11 |
| `650c5c08095a` | N9a.4 | G11 |
| `8fc2c6470d56` | N9a.5 | G11 |
| `a71300a15594` | N9b | G12 |
| `90fcfb944442` | N9b.1 | G12 |
| `c7447ae0bbe5` | N9b.2 | G12 |
| `a10445e65576` | N9c | G12 |
| `6f65ca76c5c5` | N9c.1 | G12 |
| `5dce72d037f9` | N9c.2 | G12 |
| `79a81a13b3c8` | N9c.3 | G12 |
| `9739b4912ecb` | N9c.4 | G12 |
| `52f47f4e11b3` | N9c.5 | G12 |
| `57a674b52e7a` | N9c.6 | G12 |
| `7fcd91ff50d9` | N9c.7 | G12 |
| `92870eedc916` | N9c.8 | G12 |
| `e45bb2747d85` | N9d | G13 |
| `29fb26c65e13` | N9d.1 | G13 |
| `e76f32f4cd69` | N9d.2 | G13 |
| `1172441d91e9` | N9d.3 | G13 |
| `28fe398f2068` | N9d.4 | G13 |
| `2c632cf1a07f` | N9d.4a | G13 |
| `06ceaf7df501` | N9e | G13 |
| `52546cfcb573` | N9e.1 | G13 |
| `d7016d63deec` | N9e.2 | G13 |
| `a9060694c7eb` | N9f | G14 |
| `02b3e2c2890b` | N9f.1 | G14 |
| `40aa8fa9e2d4` | N9f.1a | G14 |
| `92afe723fb1b` | N9f.1b | G14 |
| `f533c4083646` | N9f.2 | G14 |
| `cb6ee81eb40a` | N9f.2a | G14 |
| `229d7203066f` | N9f.2b | G14 |
| `10a67aaed2b8` | N9f.2c | G14 |
| `6e50cc83095d` | N9f.3 | G14 |
| `07144eccb56b` | N9f.3 | G14 |
| `c49561173fa1` | N9f.4 | G14 |
| `6e65f98c5157` | N9f.4a | G14 |
| `c28a4e40f4bb` | N9f.4b | G14 |
| `cdc778dac51f` | N9f.4c | G14 |
| `8bbde419a426` | N9f.4d | G14 |
| `4eb751bfd7c8` | N9f.4e | G14 |
| `70347995aac9` | N9f.4f | G14 |
| `704de10d2ee3` | N9f.4g | G14 |
| `cc316dd84c6e` | N9f.4h | G14 |
| `f71ec8439474` | N9f.4 | G14 |
| `65b81ab5b4ff` | N9f.4 | G14 |
| `2c05f857e296` | N10 | G15 |
| `b87ac66264cf` | N10a | G15 |
| `2d103f16f354` | N10a.1 | G15 |
| `1f01fb028c7a` | N10b | G15 |
| `a3431471fca9` | N10b.1 | G15 |
| `fd23bca84b26` | N10b.2 | G15 |
| `542649ee54a1` | N10b.3 | G15 |
| `374d923593a8` | N10c | G16 |
| `766b43abab16` | N10c.1 | G16 |
| `a20b708285f0` | N10c.2 | G16 |
| `1a5a2f00f62f` | N10c.3 | G16 |
| `950c167eeb7c` | N10c.3a | G16 |
| `ca1b90433829` | N10c.3b | G16 |
| `9a01abae1090` | N10c.3c | G16 |
| `98e90a1e6f99` | N9 | G11 |
| `c594073e63cc` | N12 | G19 |
| `81258aa0f8b5` | N12a | G19 |
| `8953f2a46051` | N12b | G19 |
| `48b22477f719` | N10d | G17 |
| `e6f90c48e600` | N10e | G17 |
| `d4f386abf4f8` | N11 | G18 |
| `34d4cad1c325` | N11a | G18 |
| `0c41b523752c` | N11b | G18 |
| `f363c5477770` | N11c | G18 |
| `afb7dad6543d` | N11d | G18 |
| `07f25780ed83` | N13 | G20 |
| `37d8fbdd59ec` | N13a | G20 |
| `65b7c404ae72` | N13b | G20 |
| `bcfd48545de5` | N13c | G20 |
| `e7d9426c83b4` | N13c | G20 |
| `1328b5b3f741` | N13c | G20 |
| `c292dff0720b` | N13d | G20 |

## Release qualification

The register was generated with pending states. Treat this as an evidence index, not a bulk completion decision. P2 requires the complete disposable existing-book journey, including exact edits, reopen and original-byte checks. N11 remains open pending the specified paired rendering benchmark. Native Harlowe source editing and a bounded runtime trace do not imply complete structured macro support. Platform, provider, packaging and accessibility claims require their own evidence.
