# Test Evidence → Multi-Language Porting Matrix

Verification output from running `cargo test` on **Linux (`x86_64`)** for `rustport` v0.1.2, covering library unit tests (`src/lib.rs`) and CLI integration suites ([tests/cli_instrumentation.rs](../tests/cli_instrumentation.rs), [tests/porting_matrix.rs](../tests/porting_matrix.rs), and [tests/fixture_corpus.rs](../tests/fixture_corpus.rs)).

Every case runs three end-to-end steps against a temporary fixture under `target/rustport-matrix/` (cleaned up after each run; avoids macOS `/var/folders` hitting the `/var` safety block):

1. `rustport scan --source <dir> --json` (read-only stack detection & framework recommendations)
2. `rustport port --dry-run --copy-assets --json` (asserts exit `0` and **zero** files written)
3. `rustport port --copy-assets --json` (asserts `Cargo.toml`, `src/main.rs`, `PORTING_MANIFEST.json`, `PORTING_STATE.json`, `PORTING_PLAN.md`, and `src/converted/*.rs` when applicable)

## Supported Language & Stack Matrix

| # | Case ID | Fixture Files | Detected Stack | Recommended Target | Ported To | Auto HTML Convert | Result |
|---|---|---|---|---|---|---|---|
| 1 | `html_static` | `index.html`, `styles.css` | `Static HTML/CSS/JS (Web)` | `dioxus` | `dioxus` | Yes (`src/converted/index.rs`) | PASS |
| 2 | `react_vite` | `package.json`, `index.html`, `src/App.tsx` | `React (Web)` | `dioxus` | `dioxus` | Yes (`index.rs`, `app.rs` from JSX) | PASS |
| 3 | `nextjs` | `package.json`, `src/app/page.tsx` | `Next.js (Web)` | `leptos` | `leptos` | Yes (`page.rs` from JSX) | PASS |
| 4 | `vue` | `package.json`, `index.html`, `src/App.vue` | `Vue (Web)` | `yew` | `yew` | Yes (`index.rs`, `app.rs` from SFC) | PASS |
| 5 | `svelte` | `package.json`, `index.html`, `src/App.svelte` | `Svelte (Web)` | `dioxus` | `dioxus` | Yes (`index.rs`, `app.rs` from SFC) | PASS |
| 6 | `electron_desktop` | `package.json`, `index.html`, `main.js` | `Electron (Desktop)` | `tauri` | `tauri` | No (keeps Web UI) | PASS |
| 7 | `nodejs_backend` | `package.json`, `server.js` | `Node.js Backend` | `axum` | `axum` | No | PASS |
| 8 | `python_desktop` | `requirements.txt`, `app.py` | `Python Desktop (Qt/Tk)` | `egui` | `egui` | No | PASS |
| 9 | `python_web_backend` | `requirements.txt`, `main.py` | `Python Web Backend` | `axum` | `axum` | No | PASS |
| 10 | `go_backend` | `go.mod`, `main.go` | `Go` | `axum` | `axum` | No | PASS |
| 11 | `cpp_desktop` | `CMakeLists.txt`, `src/main.cpp` | `C/C++` | `slint` | `slint` | No | PASS |
| 12 | `csharp_dotnet` | `Program.cs` | `C#/.NET` | `iced` | `iced` | No | PASS |

*(Additional source extensions classified into `code_files_pending_port` during scan: `.java`, `.kt`, `.php`, `.rb`, `.rs`, `.js`, `.jsx`, `.ts`, `.tsx`, `.mjs`, `.cjs`, `.vue`, `.svelte`, `.py`, `.go`, `.c`, `.h`, `.cpp`, `.cc`, `.hpp`, `.cs`.)*

## HTML/JSX/SFC Markup Conversion & Safety Verification

- `convert_html_supports_all_markup_targets`: PASS (`dioxus` outputs `rsx!` with `view_box`, `leptos` outputs `view!`, `yew` outputs `html!` with snake_case `pub fn sample_page() -> Html`).
- `port_files_only_generates_only_rs_files`: PASS (`--files-only` writes only `<page>.rs` for HTML targets or `<pkg_name>.rs` for non-HTML targets with no `Cargo.toml`/`src/`/manifest/plan; `--files-only --dry-run` writes nothing; `--files-only --copy-assets` exits `2`).
- `enforces_safety_blocks_with_exit_code_2`: PASS (`--output` overlapping `--source` and `../unsafe-out` traversal both exit `2`).
- JSX conversion: PASS (`convert-jsx` fragments/components/`className` mapping, expression placeholders, generics/comparisons/strings ignored; scanner detects Angular/Astro/Nuxt/SvelteKit).
- `doctor --json`: PASS (catalog, blocked system dir, source overlap, symlinked parent, dry-run no-writes; exit `0`).
- `completions` for bash/zsh/fish/PowerShell: PASS (all commands and flags present; unknown shell exits `2`).
- Bounded convert input: PASS (input over 8 MiB exits `2` for all convert commands).
- Port honesty: PASS (`truncated` + `skipped_with_reason` in port JSON; invalid UTF-8 accounted; handwritten converted modules not claimed in `PORTING_STATE.json`).
- JSX converter audit fixes: PASS (explicit void close keeps wrapper, regex literals opaque, line comments in tags, `yield`/`await`, SVG camelCase attrs, boolean attrs, depth-cap comment).
- Scanner audit fixes: PASS (dependency-key parsing, keywords/scripts false positives rejected, extension/monorepo/`src-tauri` fallbacks, nofollow config checks).
- SFC conversion: PASS (Vue directives/nested template, Svelte `{#if}`/`{#each}`/events, Astro frontmatter; script/style noted as placeholders; porter converts `.vue`/`.svelte`, non-HTML targets account SFC as `framework_no_html_target`).
- Resume mode: PASS (done modules untouched with `already_done`, skipped retried after cap raised, new sources converted, dry-run plans only; malformed/traversal/wrong-framework state exits `2` with state untouched).
- CSS pipeline: PASS (copied CSS recorded in state `styles` with `used_by`, plan Styles section, module header comments; no-CSS projects unchanged; uncopied CSS keeps `copy_assets_not_requested` accounting).
- Fixture corpus: PASS (6 hand-written project trees under `tests/fixtures/` scan with expected stacks; dry-run port accounts every HTML/JSX/SFC/CSS/asset file with zero skips and zero writes; one real port writes non-empty modules).
- Converter fuzz: PASS (seeded LCG mutation, 2,400 cases each for JSX and SFC converters across dioxus/leptos/yew; no panic, output always produced).
- Semantic JSX conversion: PASS (`useState` -> dioxus `use_signal` / leptos `signal` / yew `use_state`, DOM handlers -> target handler syntax with TODO body, `.map` -> dioxus `for` / leptos `For` with key closure / yew iterator `html!`, `&&`/ternary -> dioxus `if`/`else` / leptos `Show`+fallback / yew `if` expression, identifier children as expressions; complex conditions keep structure with a TODO and `true` placeholder).
- Deep JSX expressions (beta02): PASS (`useEffect` -> dioxus `use_effect` / leptos `Effect::new` / yew `use_effect`+`use_effect_with` with body TODO and deps mapped or named, `useRef` -> dioxus `use_signal` placeholder / leptos `NodeRef` comment / yew `use_node_ref` with React type and initial value named, `{children}` -> target children prop + signature, spread props on DOM and components -> TODO naming the spread, conditional class ternary/`&&` -> target conditional class with complex conditions as TODO; per-pattern tests for all three targets, fuzz seeds extended with the new patterns).
- Stable JSON schema (beta02): PASS (`schema_version: 1` first key on scan/port/doctor/frameworks JSON, manifest/state files, and MCP `structuredContent`; exact key-set snapshot test on the Vite React TS fixture for scan and port dry-run plus doctor/frameworks, so schema drift fails tests; fields/types/exit codes in [JSON_SCHEMA.md](JSON_SCHEMA.md)).
- MCP server mode: PASS (stdio JSON-RPC `initialize`/`ping`/`tools/list`/`tools/call` for 7 tools, `structuredContent` for JSON results, malformed line -> `-32700`, unknown method -> `-32601`, notifications silent, `port` write refused without `dry_run: false` + `confirm: true`).

## Dogfood: Two Real Projects (v0.1.2-beta01)

Read-only `scan --json` and `port --dry-run --json` (dioxus + leptos) against
two real React/Vite projects, plus real ports into a temp output for output
inspection. Sources were never modified.

| Project | Files | Stacks | Converted | Copied (css+assets) | Skipped w/ reason | Truncated |
|---|---|---|---|---|---|---|
| Portfolio site (React 19 + Vite + Tailwind) | 39 | React, Vite | 13 | 9 | 0 | no |
| Gamelan analysis frontend (React 18 + Vite) | 34 | React, Vite | 10 | 16 | 0 | no |

Findings fixed in beta01:

- Public videos (`.mp4`/`.webm`, 10 files), `robots.txt`, `sitemap.xml`,
  `public/index.md`, and lottie JSON under `src/assets/` were in no scan
  bucket: not copied, not pending, not skipped. Media/text extensions are
  now assets, data files under `public/`/`assets/` are assets, and every
  remaining file is listed in scan `other_files` and `PORTING_STATE.json`
  pending as `unclassified`. Both projects now account for every file.
- Component/module/prop names were flattened (`ScrollReveal.tsx` ->
  `scrollreveal.rs` / `Scrollreveal`, `currentTheme` -> `currenttheme`).
  Names now keep word boundaries (`scroll_reveal.rs` / `ScrollReveal`,
  `current_theme`).
- Ternary/`&&` JSX branches (mobile nav, theme icons) collapsed into
  truncated placeholder comments, losing whole subtrees. They now render
  as target conditional structure (see semantic conversion above).
- HTML `<title>` vanished with `<head>`; it now surfaces as a
  port-to-head comment. JSX `ref` attributes became invalid `ref:` attrs;
  they are TODO comments on dioxus/leptos now.
- `useState(null)` produced invalid `signal(null)`; it maps to `None`.
  `onDragEnter`/`onDragLeave` and leptos plain-element `key` attrs are
  handled instead of leaking camelCase attribute names.

Scoped down (honest limits, not fixed):

- Expression attributes (template-literal `className`, `aria-label={...}`)
  and complex child expressions (chained `.map` with block bodies,
  `useEffect`/`useRef` logic, custom hooks) remain visible placeholders;
  placeholder comments dropped from 16 to 7 in the portfolio port and the
  remaining ones are genuinely non-trivial logic.
- `index.html` conversion keeps body markup only (plus the title comment);
  meta tags, preloads, and the module script tag need manual head wiring.
- Generated components are scaffolds: state declarations and handler
  signatures exist, but handler bodies, effects, and data flow are TODOs
  for the porter. No claim that generated code compiles unedited.

## Dogfood Re-Run: Portfolio Project (v0.1.2-beta02)

Same method as beta01: release binary, real port of the React/Vite
portfolio project into a temp output (`--framework dioxus --copy-assets`,
source read-only), then count placeholder lines in generated `.rs` files
under `src/` with `grep -r`.

- `rustport-expr` placeholder comments: 7 -> 6. The resolved one is
  `{children}` in `ScrollReveal`, which now renders through a dioxus
  `children: Element` prop. The remaining 6 are genuinely non-trivial
  expressions (block-body `.map`, template-literal ternaries, optional
  chaining).
- Total placeholder/TODO lines (`TODO|rustport:|rustport-expr`): 63 -> 71.
  The increase is surfacing, not regression: 6 `useEffect` bodies and 3
  `useRef` declarations that beta01 dropped silently now appear as target
  hook skeletons with TODO comments (+9), minus the resolved `{children}`
  placeholder (-1).
- Port accounting unchanged: 13 converted (2 HTML + 11 JSX), 9 copied
  assets, 0 skipped with reason, not truncated.

Scoped down (honest limits, not fixed):

- Template-literal `className` with interpolated ternaries, style objects,
  and chained/block-body `.map` expressions remain visible placeholders;
  only plain ternary/`&&` string-literal classes map semantically.
- Effect bodies, cleanup functions, custom hooks, and DOM ref wiring are
  TODO comments on target hook skeletons, not translated logic. Value refs
  (`useRef(0)`) get the same placeholder shape as DOM refs, with the
  initial value named.
- Generated components are still scaffolds; no claim that generated code
  compiles unedited.

## Publish Rehearsal (v0.1.2-beta02, no publish)

Run on the committed tree (clean working tree), no publish performed:

- `cargo publish --dry-run`: PASS (exit 0). Packaged 77 files, 500.3 KiB
  (116.5 KiB compressed), verification build of the packaged crate
  succeeded, upload aborted due to dry run as expected. No metadata
  findings to fix.
- `cargo package --list`: PASS (77 files). Includes `src/`, `tests/`
  with fixtures, `README.md`, `LICENSE`, `CHANGELOG.md`, `AGENTS.md`,
  `CONTEXT.md`, `llms.txt`, and agent plugin manifests. Excluded as
  configured in `Cargo.toml`: `.github/**`, `_tools/**`, `assets/**`,
  `docs/**` (so this file and `JSON_SCHEMA.md` are repo-only). No
  `target/` or stray files in the package.
- `cargo install --path . --root /tmp/rustport-install-test` (root removed
  first): PASS. Installed binary reports `rustport v0.1.2-beta02` and
  `scan --source tests/fixtures/vite-react-ts --json` returns
  `schema_version: 1`, stacks React + Vite, 7 files, not truncated.
- crates.io name check: `curl https://crates.io/api/v1/crates/rustport`
  without a User-Agent returns HTTP 403 (crates.io API requires one);
  with a User-Agent it returns HTTP 404, "crate `rustport` does not
  exist", so the name is likely free at rehearsal time. Availability is
  only guaranteed by actually publishing, which was not done.

## Cross-Platform Paths, Config, Assets, Security Audit (v0.1.2-beta03)

- Portable generated names: PASS (reserved names with any extension,
  invalid/control characters, trailing dots/spaces, component cap,
  case-insensitive file/dir dedupe; simulated Windows/APFS rules on
  Linux plus cfg-gated live tests for Windows/macOS CI).
- Windows paths on any host: PASS (any-drive system dirs, drive
  roots, UNC share roots, root-relative forms, backslash traversal
  in output, safe-join, config exclude, and resume state).
- `rustport.toml`: PASS (all four keys, multiline exclude array,
  unknown-key/section warnings in output, CLI-over-config precedence
  including `--no-copy-assets` and `--max-files`, `--no-config`,
  malformed/hostile config exits `2`, excluded files reported in
  scan/port/state and not copied).
- Asset pipeline: PASS (referenced `/logo.png` and relative img copied
  with structure preserved, reference rewritten in generated module,
  CSS `url(...)` font recorded with `referenced_by`, unreferenced
  public asset copied, `CON.png`/case-collision/trailing-dot names
  sanitized and deduped on disk).
- Security audit regressions: PASS (doctor exclusive temp dir,
  case-insensitive overlap helper, unified byte budget with bounded
  copy, JSON duplicate keys/strict numbers/node cap, MCP unknown
  arguments + batch cap, convert symlink refusal, limit ranges).
  Full findings: [SECURITY_AUDIT.md](SECURITY_AUDIT.md).
- Example: `examples/ported-react-app/` generated by the release
  binary (`--framework dioxus --copy-assets`), asset reference
  rewritten to `assets/public/logo.svg`, excluded from the crate
  package via `Cargo.toml` `exclude`.
- Test count: 119 unit + 22 integration = 141 (baseline beta02: 118).

## Raw `cargo test` Summary

```text
     Running unittests src/lib.rs
running 119 tests
test result: ok. 119 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.47s

     Running tests/cli_instrumentation.rs
running 16 tests
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s

     Running tests/fixture_corpus.rs
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

     Running tests/porting_matrix.rs
running 4 tests
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
```

*(Tests in `tests/cli_instrumentation.rs` cover `--version`/`--help`, invalid usage/limits, JSON `schema_version: 1` exact key-set snapshots, stdin sanitization, symlink guards, bounded convert input, `doctor`, `completions`, MCP stdio protocol, and malicious project-name escaping.)*

## Reproduce Locally

```bash
cargo test
cargo test --test porting_matrix
```

## v0.2.0 Verification Refresh (v0.2.0)

Full release-candidate verification across local Windows (`x86_64`) and
GitHub Actions multi-OS CI + 7-platform release matrix (`v0.2.0-rc01` run):

- **Test totals (`cargo test --locked`):** **152 passed, 0 failed**
  - `src/lib.rs` unit tests: **123 passed** (includes JSX props/dynamic attrs, security sentinel/URL/raw-HTML sink regressions, SFC raw-HTML parity, seeded-LCG mutation fuzzing)
  - `tests/cli_instrumentation.rs`: **15 passed** (includes `v020_cli_and_mcp_security_and_props_end_to_end`)
  - `tests/fixture_corpus.rs`: **4 passed** (6 starter fixtures x 3 markup targets with balanced-syntax guardrail)
  - `tests/porting_matrix.rs`: **4 passed** (12 stacks/languages + `--files-only` + exit-code `2` safety blocks)
  - `tests/real_world_cases.rs`: **6 passed** (E-Commerce Checkout TSX, SaaS untrusted XSS/security, Vue 3/SvelteKit/Astro SFCs, monorepo cross-OS portability + `egui` non-HTML accounting, deep-nesting >140-level Unicode/regex stress, full-cycle `port` -> `resume` idempotency)
- **Lint:** `cargo clippy --all-targets --locked -- -D warnings` -> **0 warnings, 0 errors** (MSRV `1.70` verified via CI matrix).
- **Manifest & doc sync:** `python _tools/sync_check.py` -> `OK` (11 manifests, 22 modules, 8 frameworks).
- **Cross-platform CI & release binaries (verified on `v0.2.0-rc01`):** Linux (`x86_64`, `aarch64`), Windows (`x86_64`, `aarch64`), macOS (`x86_64`, `aarch64`), and Android (`aarch64`, NDK API 24) all built and passed cleanly.
## v0.2.1 Release Verification (v0.2.1)

Full verification of all `v0.2.1` milestones (Vue/Svelte SFC semantic parity,
CSS & Tailwind wiring, file-based page-to-route wiring, MITNC-1.0 license,
Android NDK r30 / API 37 release workflow, security & MCP hardening, crate rustdoc parity, SvelteKit + Tailwind v4 example, and cross-platform Windows `shell: bash` fix):

- **Test totals (`cargo test --locked`):** **166 passed, 0 failed**
  - `src/lib.rs` unit tests: **133 passed** (includes Vue/Svelte SFC parity & forged-token defense, CSS/Tailwind wiring, file-based router extraction & stub generation, HTML attr/Markdown escaping, seeded-LCG mutation fuzzing)
  - `tests/cli_instrumentation.rs`: **16 passed** (includes `v021_cli_and_mcp_sfc_tailwind_and_routing_end_to_end`)
  - `tests/fixture_corpus.rs`: **4 passed**
  - `tests/porting_matrix.rs`: **4 passed**
  - `tests/real_world_cases.rs`: **9 passed** (includes `v021_e2e_sveltekit_tailwind_and_file_routing_across_web_targets`, `v021_e2e_vue_tailwind_v3_and_adversarial_route_hardening`, and `v021_beta02_security_hardening_regressions`)
- **Lint & MSRV (`1.70`):** `cargo clippy --all-targets --locked -- -D warnings` -> **0 warnings, 0 errors**.
- **Manifest & doc sync:** `python _tools/sync_check.py` -> `OK` (11 manifests, 23 modules, 8 frameworks).
- **Security & hygiene invariants:** 0 UTF-8 BOMs in `src/`, 0 `unsafe` blocks, 0 `std::process::Command` in `src/`, 0 external crates in `Cargo.lock`, and 0 `${{ ... }}` interpolations inside workflow `run:` blocks.
- **Rustdoc & crate packaging:** `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` -> **0 warnings**; `cargo publish --dry-run --locked` -> **passed** (89 packaged files, 188.7 KiB compressed).
- **Cross-platform CI & 7-platform release matrix (verified on `v0.2.1-rc.3`):** CI Gate (4/4), Linux (`x86_64`, `aarch64`), Windows (`x86_64`, `aarch64`), macOS (`x86_64`, `aarch64`), and Android (`aarch64`, NDK r30 `30.0.16248370` / API 37) all built cleanly with 15/15 release assets uploaded.

## v0.2.3 Release Verification (v0.2.3)

Full verification of all `v0.2.3` milestones (Axum 0.8 backend route extractor,
Electron -> Tauri v2 IPC command stub extractor, interactive CLI wizard with
asset confirmation & dry-run preview, automatic router dependency sync, all 8
framework examples with visual previews, and `beta02` adversarial hardening):

- **Test totals (`cargo test --locked`):** **203 passed, 0 failed**
  - `src/lib.rs` unit tests: **162 passed** (includes Axum 0.8 route extraction/normalization & trie canonicalization, Tauri v2 IPC extraction & collision guards, interactive wizard & ANSI echo sanitization, seeded-LCG mutation fuzz tests for HTML, JSX, SFC, backend routes, and Tauri IPC)
  - `tests/cli_instrumentation.rs`: **22 passed** (includes `v023_beta01_axum_tauri_wizard_and_router_deps_e2e`)
  - `tests/fixture_corpus.rs`: **4 passed**
  - `tests/porting_matrix.rs`: **4 passed**
  - `tests/real_world_cases.rs`: **11 passed** (includes `v023_beta02_security_and_regression_suite`)
- **Lint & MSRV (`1.70`):** `cargo clippy --all-targets --locked -- -D warnings` -> **0 warnings, 0 errors**.
- **Rustdoc:** `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` -> **0 warnings**.
- **Manifest & doc sync:** `python _tools/sync_check.py` -> `OK` (`version=0.2.3, 11 manifests, 27 modules, 8 frameworks`).
- **Security & hygiene invariants:** 0 UTF-8 BOMs in `src/`, 0 `unsafe` blocks, 0 `std::process::Command` in `src/`, and 0 external crates in `Cargo.lock`.

## v0.2.4 Release Verification (v0.2.4)

Stabilization, update confirmation UX, and adversarial regression/fuzz expansion
built on the `v0.2.3` baseline (`Cargo.toml` and all 11 manifests bumped to `0.2.4` on `release/v0.2.4`):

- **Test totals (`cargo test --locked`):** **214 passed, 0 failed**
  - `src/lib.rs` unit tests: **168 passed** (adds CLI TTY update confirmation & ANSI/BiDi echo sanitization, multi-line JS/Go backtick lexing in `strip_c_comments_line`, BiDi/C1/zero-width path neutralization, plus seeded-LCG fuzz suites across **9** core surfaces: HTML, JSX, SFC, backend routes, Tauri IPC, glob/exclude ReDoS, `PORTING_STATE.json`, file-based routes, and cross-OS path sanitization)
  - `src/main.rs` unit tests: **1 passed** (`should_prompt_update_matrix`)
  - `tests/cli_instrumentation.rs`: **23 passed** (adds `v024_alpha01_update_confirm_and_no_prompt_e2e`)
  - `tests/fixture_corpus.rs`: **6 passed** (6 web starter fixtures + `express-api` -> Axum 0.8 + `electron-app` -> Tauri v2 with Rust balanced-syntax guardrail and `read_port_status` verification)
  - `tests/porting_matrix.rs`: **4 passed**
  - `tests/real_world_cases.rs`: **12 passed** (adds `v024_beta01_stabilization_edge_cases` covering TS generic arrow JSX, Vue 3 `<script setup lang="ts">`, Svelte 5 runes, Astro frontmatter, and BiDi Trojan filenames)
- **Lint & MSRV (`1.70`):** `cargo clippy --all-targets --locked -- -D warnings` -> **0 warnings, 0 errors**.
- **Rustdoc:** `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` -> **0 warnings**.
- **Manifest & doc sync:** `python _tools/sync_check.py` -> **OK** (`version=0.2.4, 11 manifests, 27 modules, 8 frameworks`).
- **Crate packaging (`cargo publish --dry-run --locked`):** passed (**101 files, 1.1 MiB (255.0 KiB compressed)**; includes the 6 new `express-api` & `electron-app` fixture files).
- **RC hardening (`rc01`–`rc03`):** `U+2800` + remaining Unicode `Cf` / Default Ignorable & Plane 14 (`U+E0000..=U+E0FFF`) path neutralization; lazy `should_prompt_update<F>` TTY probe; JS/TS template-literal `${...}` depth tracking (`MAX_TPL_DEPTH = 256`), single-line literal preservation, and unclosed tail truncation; DCS/APC/PM/SOS (7-bit & C1 ST) and charset-designation escape stripping with symmetric `current`/`latest` prompt sanitization; CLI/MCP upgrade instruction parity (`format_upgrade_instructions`).
- **Security & hygiene invariants:** 0 UTF-8 BOMs, 0 `unsafe` blocks, 0 `std::process::Command` in `src/`, and 0 external crates in `Cargo.lock`.

## v0.2.5 Release Verification (v0.2.5)

First-run interactive TTY onboarding, project-first `rustport setup` UX (with
`-g`/`--global`, optional `--mcp`/`--plugin`/`--skip-mcp`/`--skip-plugin`,
dedicated `--copy` vs canonical `--symlink` skill store `.agents/skills/rustport`
with interactive wizard prompt and Windows privilege-error copy fallback,
7 agent targets including `Cursor` and `Antigravity`, bare `rustport` auto-setup
wizard + post-wizard help hint, and shell value completions), cumulative EGM
Goldfish review hardening (`dde3489`, `c045041`, `8b31e30`, `227fac7`),
docs/schema/manifest parity (`d997508`, `d75d2fc`), and E2E symlink/env-guard
coverage with version finalized to `0.2.5` across `Cargo.toml`, `Cargo.lock`,
`server.json`, and all synced manifests on `release/v0.2.5`:

- **Test totals (`cargo test --locked`):** **225 passed, 0 failed**
  - `src/lib.rs` unit tests: **177 passed** (adds `src/setup.rs` project/global scope, component toggles, `--copy` vs `--symlink` canonical store `.agents/skills/rustport`, relative symlink planning, live idempotency, foreign-symlink / Windows NTFS reparse-point / real-dir safety guards, Windows `ERROR_PRIVILEGE_NOT_HELD (1314)` copy fallback, `Cursor`/`Antigravity` targets, bare first-run auto-setup & `CI`/`RUSTPORT_NO_ONBOARD` env guards, bounded prompt & DCS/BiDi sanitization, read-only `validate_config_dir_no_symlink` dry-run check + Windows `ERROR_DIRECTORY (267)`, hardened `detect_installed_agents`, `write_or_plan_file` symlink/dir/reparse guard, full MCP + Copy + Symlink pre-validation anti-partial-write guard, fail-closed `scope_root`, and `override_config_dir` marker path handling)
  - `src/main.rs` unit tests: **1 passed** (`should_prompt_update_matrix`)
  - `tests/cli_instrumentation.rs`: **24 passed** (covers `v025_alpha01_setup_dry_run_json_and_non_tty_no_hang`, `setup --help`, `setup --symlink --dry-run --json`, `--copy --symlink` / `--skip-plugin --symlink` / `--mcp --symlink` conflict exit `2`, `setup --json` with `install_mode` + `setup --list --json` snapshots in `json_schema_key_sets_are_stable`, and `--agent`/`-a` + `--copy`/`--symlink` completions across bash/zsh/fish/PowerShell)
  - `tests/fixture_corpus.rs`: **6 passed**
  - `tests/porting_matrix.rs`: **4 passed**
  - `tests/real_world_cases.rs`: **13 passed** (includes `v025_beta01_setup_onboarding_and_env_guard_e2e`, updated to pass `-g` for global symlink guard verification)
- **Lint & MSRV (`1.70`):** `cargo clippy --all-targets --locked -- -D warnings` -> **0 warnings, 0 errors**.
- **Rustdoc:** `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` -> **0 warnings**.
- **Manifest & doc sync:** `python _tools/sync_check.py` -> `OK` (`version=0.2.5, 11 manifests, 28 modules, 8 frameworks`).
- **Crate packaging (`cargo publish --dry-run --locked`):** passed (**102 files, 1.2 MiB (276.3 KiB compressed)**; verified `src/setup.rs` and `skills/rustport/SKILL.md` packaged cleanly).
- **Pre-Release Pipeline Verification (`v0.2.5-rc.2` & `v0.2.5-rc.3`):** GitHub Actions Release runs `51706207093` (`v0.2.5-rc.2`) and `51709653343` (`v0.2.5-rc.3`) -> **100% success** (CI Gate 4/4, 7-platform binaries, crates.io publish, MCP registry OIDC publish, 15/15 assets); branch CI `51710440364` (`227fac7`) -> **success**.
- **Security & hygiene invariants (`src_rs_files=28`):** **0** UTF-8 BOMs (`bom_hits=[]`), **0** `unsafe` blocks/items (only string literals/assertions and the safety keyword list), **0** `std::process::Command` in `src/` (`command_hits=[]`), and `Cargo.lock` contains only `['rustport']`.


## v0.3.0 Verification Summary

Cumulative verification across all four `v0.3.0` pillars (`setup --refresh`, safe interactive `update`, `verify` CLI + MCP, and native GUI layout/widget hints for `egui`/`iced`/`slint`), parallel `@egm` Goldfish security, code, and documentation-drift audits, and `v030_beta01_e2e_regression_and_adversarial_suite` on `release/v0.3.0`:

- **Test totals (`cargo test --locked`):** **243 passed, 0 failed** (**191** lib + **1** bin + **51** integration/E2E)
  - `src/lib.rs` unit tests: **191 passed** (includes **10** seeded-LCG fuzz suites adding `mutated_gui_hints_never_panics_seeded_lcg`, `src/verify.rs` drift/orphan/symlink/placeholder checks, `src/porter/gui_hints.rs` HTML/JSX/SFC/Qt/Tkinter/Tcl-Tk extractors & adversarial symlink/byte-budget/escape tests, `src/setup.rs` `--refresh` & terminal-escape neutralization tests, and `src/update.rs` safe auto-upgrade/rollback tests)
  - `src/main.rs` unit tests: **1 passed**
  - `tests/cli_instrumentation.rs`: **27 passed** (adds `setup --refresh --json`, `verify --json`/`--strict` schema snapshots, and native GUI `src/ui_hints.rs` CLI checks)
  - `tests/fixture_corpus.rs`: **6 passed**
  - `tests/porting_matrix.rs`: **4 passed**
  - `tests/real_world_cases.rs`: **14 passed** (adds `v030_beta01_e2e_regression_and_adversarial_suite`)
- **Lint & MSRV (`1.70`):** `cargo clippy --all-targets --locked -- -D warnings` -> **0 warnings, 0 errors**.
- **Rustdoc:** `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` -> **0 warnings**.
- **Crate packaging (`cargo publish --dry-run --locked`):** passed (**104 files, 1.4 MiB (312.5 KiB compressed)**).
- **Manifest & doc sync:** `python _tools/sync_check.py` -> `OK` (`version=0.3.0, 12 manifests, 30 modules, 8 frameworks`, including `server.json` parity and Rust state-machine lexer Check #5).
- **Pre-Release Pipeline Verification (`v0.3.0-rc.1` & `v0.3.0-rc.2`):** GitHub Actions Release runs `51749449674` (`v0.3.0-rc.1`) and `51753931978` (`v0.3.0-rc.2`) -> **100% SUCCESS** (CI Gate 4/4, 7-platform binaries, crates.io publish, MCP registry OIDC publish, 15/15 assets each); Alpha/Beta/RC branch CI runs `51728668590`, `51734619058`, `51738020864`, `51744586265`, `51747304370`, `51748785454`, `51753273230` -> **100% GREEN**.
- **Security & hygiene invariants (`src_rs_files=30`):** **0** `unsafe` blocks, **0** external crates in `Cargo.lock`, and `std::process::Command` strictly isolated to `src/update.rs` (allowlisted binaries only, zero shell invocations).

## v0.3.1 Verification Summary

Cumulative verification across all three `v0.3.1` Unified UI & Tailwind Lowering PRs (PR #1: `srcset` tokenizer, `OpaqueSpan`/`LoweringLoss` contracts, `verify` gated artifacts, pinned `eframe 0.31`/`iced 0.13`; PR #2: pure-`std` Tailwind CSS v3/v4 detector, `@theme`/`tailwind.config.*` custom token extractor, web Tailwind config-only wiring, and Native GUI utility compiler; PR #3: closed Two-Tier Native GUI IR `src/gui_ir.rs`, `egui`/`iced` emitters `src/gui_emit.rs`, bounded React hook lowering + `hook_todo_count`, and MCP `32 KiB` output cap), verified via independent `@egm` Goldfish code reviews on every PR:

- **Test totals (`cargo test --locked`):** **280 passed, 0 failed** (**220** lib + **1** bin + **59** integration/E2E)
  - `src/lib.rs` unit tests: **216 passed** (adds `src/gui_ir.rs`, `src/gui_emit.rs`, and `src/tailwind.rs` suites covering standalone `.html` inline `style=""` allowlist + `<style>`/`<script>` summaries, HTML `disabled` vs Tailwind `disabled:` modifier separation, `iced` `Message` cross-namespace collision dedup & `Self` guard, descending responsive grid breakpoints, dark mode, `MAX_GUI_IR_DEPTH` cap, bounded React hook `useEffect`/`useMemo`/`useCallback`/`useContext` + cleanup detection, HTML-spec `srcset` tokenizer, and MCP `32 KiB` JSON/array/UTF-8 truncation)
  - `src/main.rs` unit tests: **1 passed**
  - `tests/cli_instrumentation.rs`: **28 passed** (adds `v031_hook_todo_count_status_verify_and_mcp_e2e` verifying `hook_todo_count` parity across `status`, `status --json`, `verify --json`, and MCP `structuredContent`)
  - `tests/fixture_corpus.rs`: **7 passed** (adds `fixture_corpus_native_gui_egui_and_iced_have_balanced_syntax` across all corpus fixtures)
  - `tests/porting_matrix.rs`: **7 passed** (adds `verify_audits_present_gated_artifacts_and_passes_v030_repo_without_ui_hints`, `resume_warns_when_manifest_target_crate_version_drifts_from_current_pin`, and `web_tailwind_v3_and_v4_preserve_classes_and_write_config_hooks`)
  - `tests/real_world_cases.rs`: **17 passed** (adds `v031_e2e_native_gui_egui_and_iced_emit_converted_modules_and_manifest_losses`, `v031_beta02_medium_scale_ops_workbench_e2e`, `v031_beta03_medium_scale_release_studio_e2e`, and migrates non-HTML target skip coverage to `slint`)
- **Lint & MSRV (`1.70`):** `cargo clippy --all-targets -- -D warnings` -> **0 warnings, 0 errors**.
- **Rustdoc:** `cargo doc --no-deps` -> **0 warnings**.
- **Manifest & doc sync:** `python _tools/sync_check.py` -> `OK` (`version=0.3.1, 12 manifests, 33 modules, 8 frameworks`).
- **OpenSpec validation:** `openspec validate v0-3-1-unified-ui-tailwind-lowering --json` -> `valid: true`, **0 issues**.
- **Security & hygiene invariants (`src_rs_files=33`):** **0** `unsafe` blocks in `src/`, **1** package only in `Cargo.lock` (`rustport`, zero external crates), and `std::process::Command` strictly isolated to `src/update.rs`.

## v0.3.2 Verification Summary

Verification of the `v0.3.2` Setup Detection Hotfix & Hermes Agent release (`src/setup.rs`, `src/completions.rs`, `tests/cli_instrumentation.rs`, `tests/real_world_cases.rs`), hardened via independent parallel `@egm` Goldfish security and regression audits:

- **Test totals (`cargo test --locked`):** **301 passed, 0 failed** (**239** lib + **1** bin + **61** integration/E2E)
  - `src/lib.rs` unit tests: **239 passed** (adds 19 setup tests, `220 -> 239` library unit tests covering Antigravity modern `~/.gemini/config/skills/rustport` + multi-path legacy refresh, read-only plugin bundle & native MCP detection across all 8 harnesses, Hermes Agent `mcp.hermes.yaml` + `~/.hermes/config.yaml`, zero-disk-touch all-skipped atomicity, `Antigravity`+`Generic` canonical overlap, disabled/comment/quoted/path `config_mentions_rustport`, ancestor symlink rejection, and canonical vs non-canonical skill-dir symlink validation)
  - `src/main.rs` unit tests: **1 passed**
  - `tests/cli_instrumentation.rs`: **30 passed** (8-harness `setup --json` schema snapshot)
  - `tests/fixture_corpus.rs`: **7 passed**
  - `tests/porting_matrix.rs`: **7 passed**
  - `tests/real_world_cases.rs`: **17 passed** (8-harness E2E onboarding & `mcp.hermes.yaml` verification)
- **Rustdoc:** `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` -> **0 warnings**.
- **Manifest & doc sync:** `python _tools/sync_check.py` -> `OK` (`version=0.3.2, 12 manifests, 33 modules, 8 frameworks`).
- **Security & hygiene invariants (`src_rs_files=33`):** **0** `unsafe` blocks in `src/`, **1** package only in `Cargo.lock` (`rustport`, zero external crates), and `std::process::Command` strictly isolated to `src/update.rs`.
- Release porting benchmarks ([`docs/BENCHMARKS.md`](BENCHMARKS.md), [`docs/benchmarks-chart.png`](benchmarks-chart.png)): **22 / 22 runs `verify` PASS** across all 18 committed examples (8 new Login Portal examples + 8 starters + 2 medium-scale multi-target apps); median `port` latency `1.15 ms – 4.94 ms`, median `scan -> port -> verify` latency `2.91 ms – 7.22 ms`.

## v0.3.3 Verification Summary

Verification of the `v0.3.3` Interactive Native GUI Lowering, Slint `1.9` Emitter, Monorepo Workspaces + `rustport.toml` v2, and Hybrid External Plugin Refresh milestone (`src/setup.rs`, `src/update.rs`, `src/gui_ir.rs`, `src/gui_emit.rs`, `src/templates.rs`, `src/verify.rs`, `src/scanner.rs`, `src/config.rs`, `src/porter/`, `src/mcp.rs`, `src/main.rs`), hardened via independent parallel `@egm` Goldfish security and documentation drift audits on `feat/v0.3.3-beta01` / `beta02`:

- **Test totals (`cargo test --locked`):** **343 passed, 0 failed** (**273** lib + **1** bin + **69** integration/E2E)
  - `src/lib.rs` unit tests: **272 passed** (adds 33 unit tests covering `external_outdated` semver checks, `--update-local-plugins` fail-closed marketplace/git/symlink/reparse/lock gates, structured `--dry-run --json` probe, `DeterministicEffect` state/`onClick` lowering & slot-type safety, Slint `escape_slint_string` / `sanitize_slint_ident` / delimiter-stack verification, bounded `package.json` & `pnpm-workspace.yaml` discovery + exclude filtering, `rustport.toml` v2 parsing/precedence/Windows reserved-name checks, and `-`/`_`-normalized crate slug collision deduplication)
  - `src/main.rs` unit tests: **1 passed**
  - `tests/cli_instrumentation.rs`: **32 passed** (adds `--update-local-plugins` without `--refresh` exit-2, `--workspace`/`--no-workspace` mutual exclusion, and updated JSON snapshots)
  - `tests/fixture_corpus.rs`: **8 passed** (adds Slint `1.9` balanced-syntax corpus verification)
  - `tests/porting_matrix.rs`: **8 passed** (adds monorepo workspace multi-crate scaffolding matrix verification)
  - `tests/real_world_cases.rs`: **21 passed** (adds hybrid local plugin refresh E2E, Slint `1.9` E2E + `verify`, and monorepo workspace + `rustport.toml` v2 E2E)
- **Lint & MSRV (`1.70`):** `cargo clippy --all-targets -- -D warnings` -> **0 warnings, 0 errors**.
- **Rustdoc:** `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` -> **0 warnings, 0 errors**.
- **Manifest & doc sync:** `python3 _tools/sync_check.py` -> `OK` (`12 manifests, 33 modules, 8 frameworks`).
- **Security & hygiene invariants (`src_rs_files=33`):** **0** `unsafe` blocks in `src/`, **1** package only in `Cargo.lock` (`rustport`, zero external crates), and `std::process::Command` strictly isolated to `src/update.rs`.

## v0.3.4-rc.2 Verification Summary

- **Test totals (`cargo test --locked`):** **366 passed, 0 failed** (**294** library unit tests + **1** binary unit test + **71** integration/E2E tests):
  - `tests/cli_instrumentation.rs`: **33 passed** (adds `v034_convert_html_desktop_snippet_interactive_and_mcp_envelope_e2e`)
  - `tests/fixture_corpus.rs`: **8 passed**
  - `tests/porting_matrix.rs`: **9 passed** (adds `v034_custom_mappings_web_gui_and_slint_appwindow_callbacks` incl. `--resume` 0-callback Slint regression)
  - `tests/real_world_cases.rs`: **21 passed**
- **Lint & MSRV (`1.70`):** `cargo clippy --all-targets -- -D warnings` -> **0 warnings, 0 errors**.
- **Rustdoc:** `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` -> **0 warnings, 0 errors**.
- **Manifest & doc sync:** `python3 _tools/sync_check.py` -> `OK` (`version=0.3.4-rc.2, 12 manifests, 33 modules, 8 frameworks`).
- **Security & hygiene invariants (`src_rs_files=33`):** **0** `unsafe` blocks in `src/`, **1** package only in `Cargo.lock` (`rustport`, zero external crates), and `std::process::Command` strictly isolated to `src/update.rs`.
