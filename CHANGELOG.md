# Changelog

All notable changes to `rustport` are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.3.4-rc.2] - 2026-12-27

### Fixed
- **PR #30 EGM Goldfish review hardening (`src/config.rs`, `src/html_convert.rs`, `src/main.rs`, `src/mcp.rs`, `src/porter/mod.rs`, `src/templates.rs`, `tests/cli_instrumentation.rs`)**: Resolved all 9 review findings plus final `[P2]` parity hardening: enforced explicit `AppWindow` callback identifier validation (`!binding.app_ident.contains('-')` and `is_valid_slint_callback_ident`) consistently across `slint_app_file` and `main_rs_with_options`; tightened `[mappings.*]` parsing and validation edge cases; hardened `convert_html` CLI/MCP validation and regression coverage; and synced `README.md`, `CONTEXT.md`, `docs/ROADMAP.md`, and `docs/TEST_EVIDENCE.md` parity.

## [0.3.4-rc.1] - 2026-12-27

### Added
- **Custom mapping rules in `rustport.toml` v2 (`src/config.rs`, `src/html_convert.rs`, `src/jsx_convert.rs`, `src/sfc_convert.rs`, `src/gui_ir.rs`, `src/porter/`)**: Added `[mappings.components]`, two-tier `[mappings.attributes]` (scoped `"Component.attr"` taking precedence over global `"attr"`, rename or drop via `""`), and closed 26-tag `[mappings.gui_tags]` tables with quote-aware LHS keys, global `256`-entry / `128`-char caps, pre-sanitization rewrite ordering via `ConversionContext`, `MappingStats` tracking, self-bootstrapping `unmapped_components` discovery on `port`/`port --dry-run` (top-15 `{tag, count}` in `PORTING_MANIFEST.json` and `port --json`), zero-hit rule warnings with bounded Levenshtein typo hints, `--resume` `mappings_fingerprint` drift detection, and MCP `32 KiB` truncation preserving totals.
- **Slint `1.9` `AppWindow` callback forwarding (`src/gui_emit.rs`, `src/templates.rs`, `src/porter/mod.rs`, `src/porter/state.rs`, `src/verify.rs`)**: Added `SlintAppCallbackPlan` (`plan_slint_app_callbacks`, `MAX_APPWINDOW_CALLBACKS = 256`) and `MainRsOptions` to forward non-deterministic child callbacks through `ui/app.slint` into `app.on_<ident>(|| { // TODO(rustport): slint-callback })` stubs in `src/main.rs`, added additive `slint_callback_todo_count` in `status` and `verify` (omitted when `0`), and added `--resume` `slint_callbacks_fingerprint` drift detection.
- **Stateless `convert_html` ergonomics (`src/html_convert.rs`, `src/main.rs`, `src/mcp.rs`)**: Extended CLI `convert-html` and MCP `convert_html` with native GUI targets (`egui`, `iced`, `slint`), `--mode <component|snippet>` (`ConvertHtmlMode`), compact inline single-text leaves (`<= 80` chars), opt-in `--interactive` click stubs, deterministic `warnings[]` (`MAX_HTML_WARNINGS = 64`), MCP-only stateless `known_classes` CSS checks (`MAX_KNOWN_CLASSES = 1_024`, `<= 128` chars), and a `schema_version: 1` MCP JSON envelope (`{schema_version, framework, mode, code, warnings}`) while keeping CLI `convert-html` raw stdout unchanged.
- **E2E & regression coverage (`tests/porting_matrix.rs`, `tests/cli_instrumentation.rs`)**: Expanded the test suite to **366 passing tests** (`294` lib, `1` bin, `71` integration/E2E).

### Security
- **Round 1–3 EGM Goldfish hardening (`src/html_convert.rs`, `src/config.rs`, `src/templates.rs`, `src/porter/mod.rs`, `src/mcp.rs`)**: Replaced byte-slice event-attribute checks with UTF-8-safe `is_on_event_attr`; hardened `sanitize_comment` and iterative `sanitize_block_comment` against nested `/*` and BiDi/C1 characters; added `strip_internal_sentinels` at `convert_html_with_options`/`convert_html_with_context`/`analyze_html_warnings` entry; enforced URL sanitization on lowercase HTML tags remapped to PascalCase components; rejected `FORBIDDEN_MAPPING_TAGS` on `[mappings.components]` source keys and `U+2060` (Word Joiner) + `chars().count()` bounds on MCP `known_classes`; guarded `slint_app_file` with `is_valid_slint_callback_ident` across both `AppWindow` callback declarations and component bindings; and prevented `--resume` 0-callback Slint drift false positives while preserving persisted `slint_callbacks_fingerprint`.

### Documentation
- **Full `v0.3.4-rc.1` documentation, schema & audit parity**: Synced `README.md`, `AGENTS.md`, `CONTEXT.md` (all 33 modules with live line counts), `llms.txt`, `SECURITY.md`, `skills/rustport/SKILL.md`, `docs/JSON_SCHEMA.md`, `docs/ROADMAP.md`, `docs/TEST_EVIDENCE.md`, `docs/SECURITY_AUDIT.md`, `docs/BENCHMARKS.md`, and all 12 manifests via `_tools/sync_check.py`.

## [0.3.3] - 2026-12-27

### Added
- **Hybrid External Plugin Refresh (`src/setup.rs`, `src/update.rs`, `src/main.rs`, `src/completions.rs`)**: Added read-only SemVer inspection of external Antigravity plugin bundles (`external_outdated` + additive `outdated_external_count` in `setup --refresh --json`) and opt-in `--update-local-plugins` (paired with `--refresh`) plus an interactive TTY `[y/N]` post-upgrade prompt during `rustport update` (gated by a structured `--dry-run --json` probe and `--no-prompt`) to atomically refresh eligible unmanaged local plugin bundles while keeping `mcp_config.json` strictly read-only.
- **Interactive Native GUI State & `onClick` Lowering (`src/gui_ir.rs`, `src/gui_emit.rs`)**: Added bounded `O(n)` top-level React `useState` / Vue `ref` literal extraction into typed `*State` fields (`bool`, `i64`, `f64`, `String`) and type-checked deterministic literal/toggle `onClick` lowering (`SetLiteral`, `ToggleBool`) for `egui` (`eframe 0.31`) and `iced` (`0.13`, deduplicated `PascalCase` `Message` + `Task::none()`), omitted redundant click TODOs on statically `disabled` buttons, and added single-line escaped `egui_extras` / `TextureHandle` hints for `<img>`.
- **Slint `1.9` Native GUI Emitter & Pure-`std` `verify` Audit (`src/gui_emit.rs`, `src/templates.rs`, `src/porter/`, `src/verify.rs`)**: Added `NativeGuiTarget::Slint` emitting a single standard Slint layout (`build.rs` + `ui/app.slint` + `slint = "1.9"` / `slint-build = "1.9"` + `slint::include_modules!()` + optional `ui/converted/*.slint`), single-pass `escape_slint_string()` interpolation/BiDi escaping, `sanitize_slint_ident()` keyword & `-`/`_` equivalence dedupe, and pure-`std` `ui/**/*.slint` delimiter-stack & interpolation auditing in `rustport verify`.
- **Monorepo Workspace Discovery, Multi-Crate Scaffolding & `rustport.toml` v2 (`src/scanner.rs`, `src/config.rs`, `src/porter/`, `src/templates.rs`, `src/mcp.rs`)**: Added bounded read-only workspace discovery for `package.json` `"workspaces"` and `pnpm-workspace.yaml` (`turbo.json`/`nx.json` orchestrator markers, `MAX_WORKSPACE_MEMBERS = 64`), backward-compatible `rustport.toml` v2 (`config_version = 2`, target-crate `edition = "2021" | "2024"`, `[workspace]`, `[workspace.members."<rel_path>"]`), explicit `--workspace` / `--no-workspace` CLI flags and MCP `port.workspace` bool (default single-crate + `stderr` hint), collision-safe case-insensitive & `-`/`_`-unique crate slugs, and sibling `{ path = "../<slug>" }` wiring.

### Fixed
- **MCP `scan`/`port` schema parity & Slint example refresh (`src/mcp.rs`, `examples/ported-login-slint/ported/`, `examples/ported-slint-app/ported/`)**: Moved `only` and `file` properties from `scan.inputSchema` to `port.inputSchema` with a 1-to-1 `tool_schemas_match_allowed_arguments` regression test, and regenerated both checked-in Slint examples to the `v0.3.3` Slint `1.9` layout (`build.rs`, `ui/app.slint`, `ui/converted/*.slint`) so all 22/22 checked-in examples pass `rustport verify --strict`.

### Security
- **Fail-closed local plugin refresh, Slint, config v2 & workspace hardening (`src/setup.rs`, `src/update.rs`, `src/gui_emit.rs`, `src/verify.rs`, `src/config.rs`, `src/scanner.rs`, `src/porter/mod.rs`)**: Enforced canonical path validation, Windows reparse-point checks across ancestors and bundle roots, `marketplace_managed` / `remote_sync_managed` / `git_checkout` / `symlink_or_reparse_point` / `identity_mismatch` / `malformed_manifest` / `write_locked` fail-closed gates, delimiter-stack nesting verification & framework-matched module extensions in `verify`, trailing-space/dot Windows reserved-name rejection in `config.rs`, exclude-aware workspace discovery & strict single-quoted YAML unquoting in `scanner.rs`, and Cargo `-`/`_`-normalized crate slug collision prevention.

### Documentation
- **Full `v0.3.3` documentation, schema & audit parity**: Updated `README.md`, `AGENTS.md`, `CONTEXT.md` (all 33 modules with live line counts), `llms.txt`, `SECURITY.md`, `skills/rustport/SKILL.md`, `commands/update.md`, `commands/update.toml`, `docs/JSON_SCHEMA.md`, `docs/ROADMAP.md`, `docs/TEST_EVIDENCE.md`, and `docs/SECURITY_AUDIT.md` (`343` passing tests, `0` clippy/rustdoc warnings).

## [0.3.2] - 2026-12-26

### Added
- **Hermes Agent harness support (`src/setup.rs`, `src/completions.rs`)**: Added `hermes` / `hermes-agent` (`~/.hermes/skills/rustport`, `mcp.hermes.yaml` with `HERMES_SNIPPET_YAML`, read-only `~/.hermes/config.yaml` detection, and bash/zsh/fish/PowerShell completions), expanding `rustport setup` from 7 to **8** supported harnesses.
- **Read-only existing plugin & native MCP detection across all 8 harnesses (`src/setup.rs`)**: `rustport setup --list` (additive `plugin_installed` / `mcp_installed` JSON fields and human status badges), `rustport setup` (`already_configured` / `already_installed`), and `rustport setup --refresh` (`external_plugin` / `native_mcp_ok`) now recognize harness-managed plugin bundles and native MCP configs (`mcp_config.json`, `settings.json`, `.mcp.json`, `config.toml`, `mcp.json`, `opencode.json`, `config.yaml`) without modifying user config files.

### Fixed
- **Modern Antigravity skill & plugin bundle paths (`src/setup.rs`)**: Updated primary Antigravity skill paths to `~/.gemini/config/skills/rustport` (global) and `.agents/skills/rustport` (project), added `.gemini/config` and `.gemini/antigravity-cli` detection markers, and scanned alternate/legacy skill paths (`.gemini/antigravity/skills/rustport`, `.gemini/antigravity/global_skills/rustport`, `.gemini/antigravity-cli/skills/rustport`, `.agent/skills/rustport`) during `setup`, `setup --list`, and `setup --refresh`.
- **Zero-disk-touch skip atomicity & project canonical overlap (`src/setup.rs`)**: Deferred pre-validation and directory creation until after skip detection so an all-skipped `rustport setup` never touches disk, and deduplicated `.agents/skills/rustport` when `Antigravity` and `Generic` overlap in project scope across both `--copy` and `--symlink` modes.

### Security
- **Ancestor symlink, canonical skill-symlink & disabled-config hardening (`src/setup.rs`)**: Enforced full relative ancestor symlink/reparse-point validation (`relative_ancestors_no_symlink`) + `open_file_nofollow` + `1 MiB` read cap on read-only config inspection, validated canonical symlink targets in `inspect_skill_dir_present`, and upgraded `config_mentions_rustport` to use structural `json::parse` and comment/disabled-aware TOML/YAML parsing.

### Documentation
- **Login Portal example suite & porting benchmarks (`examples/ported-login-*`, `docs/BENCHMARKS.md`, `docs/benchmarks-chart.png`)**: Added 8 low-to-medium complexity Login Portal examples covering all 8 supported Rust target frameworks (`dioxus`, `leptos`, `yew`, `egui`, `iced`, `slint`, `tauri`, `axum`) and all major source stacks (`React 19 + Next.js`, `SvelteKit`, `Vue 3 SFC + Astro`, `HTML + Tailwind v4`, `React TSX`, `Qt QML`, `Electron IPC`, `Express + FastAPI + Go net/http`) with `1280x720` before/after `preview.png` visuals, plus end-to-end release benchmarks across all 18 examples / 22 runs (**22 / 22 `verify` PASS**, `1.15 ms – 4.94 ms` median `port` latency).
- **Full `v0.3.2` doc, schema & roadmap parity**: Synced `src/lib.rs`, `README.md`, `AGENTS.md`, `CONTEXT.md`, `llms.txt`, `SECURITY.md`, `skills/rustport/SKILL.md`, `docs/JSON_SCHEMA.md`, `docs/ROADMAP.md` (shifted `v0.3.3`–`v0.3.5` and added `v0.4.x` Rust 2024 roadmap), `docs/SECURITY_AUDIT.md`, `docs/TEST_EVIDENCE.md`, and all 12 manifests (including visual before/after porting previews in `README.md` and `src/lib.rs` framework-table sync for `egui`/`iced`/`slint`; `301` passing tests).

## [0.3.1] - 2026-12-26

### Added
- **Pure-`std` Tailwind CSS v3/v4 compiler & config hooks (`src/tailwind.rs`, `src/templates.rs`, `src/porter/mod.rs`)**: Detects Tailwind CSS v3 and v4 markers, extracts bounded custom tokens from CSS `@theme` and static `tailwind.config.*` files, preserves raw utility classes on web targets (`dioxus`/`leptos`/`yew`) with config-only `tailwind.config.js` / `@source` / `Dioxus.toml` / `Trunk.toml` / `[package.metadata.leptos]` hooks, and tracks deduplicated `LoweringLoss` diagnostics (`lowering_losses`, `lowering_loss_totals`) in `PORTING_MANIFEST.json`.
- **Closed Two-Tier Native GUI IR & `egui`/`iced` emitters (`src/gui_ir.rs`, `src/gui_emit.rs`, `src/templates.rs`)**: Lowers HTML, JSX/TSX, and Vue/Svelte/Astro SFCs (with Tailwind palette, alpha, spacing, layout, dark/interactive variants, responsive breakpoints, allowlisted inline `style=""`, and `<style>`/`<script>` summaries) into `src/converted/*.rs` modules for `egui` (`eframe = "0.31"`) and `iced` (`iced = "0.13"`), keeping `src/ui_hints.rs` diagnostic-only and pinning `target_crate_version` in `PORTING_MANIFEST.json`.
- **Bounded React hooks & Leptos 0.7 signal ergonomics (`src/jsx_convert.rs`, `src/html_convert.rs`, `src/sfc_convert.rs`)**: Lowers `useEffect` (`[]`, omitted, `[a, b]`, top-level cleanup), `useMemo`, `useCallback`, and `useContext` into tagged `TODO(rustport): hook` stubs tracked via additive `hook_todo_count` in `status`/`verify`; adds `rust_literal_array` (`vec![...]`) for homogeneous JS array initializers in Vue `ref` / React `useState` and automatic `.get()` signal reads in Leptos `<Show>` / `<For>`.
- **MCP 32 KiB cumulative output cap (`src/mcp.rs`)**: Enforces deterministic `32 KiB` output truncation with UTF-8 boundary safety and additive `truncated_files_count` in `structuredContent`.
- **Medium-scale real-world examples & E2E suites (`examples/ported-ops-workbench-app/`, `examples/ported-release-studio-app/`, `tests/real_world_cases.rs`, `tests/porting_matrix.rs`, `tests/cli_instrumentation.rs`, `tests/fixture_corpus.rs`)**: Added two full-feature multi-target examples (React 19 + TS + Tailwind v4 Ops Workbench -> Dioxus/egui/iced; Vue 3 + Nuxt + Tailwind v3 + Express + Electron Release Studio -> Leptos/Axum 0.8/Tauri v2) and expanded `cargo test --locked` to **280 passing tests** (**220** library unit tests, **1** binary unit test, and **59** integration & E2E tests).

### Security & Fixes
- **Parser, `srcset`, JSX sentinel, and `verify` hardening (`src/safety.rs`, `src/html_convert.rs`, `src/gui_ir.rs`, `src/verify.rs`)**: Added shared `OpaqueSpan` caps, HTML-spec `srcset` tokenizer with scheme/protocol-relative rejection and candidate cap, JSX internal sentinel stripping (`parse_bool_attr`, `find_literal_attr`, `extract_sentinel_ident`, `extract_static_class_tokens`), artifact-gated `verify` coverage preserving `v0.3.0` compatibility, and exact `lowering_loss_totals`-backed `verify` counts.
- **Crate-wide BiDi & control-char hardening (`src/safety.rs`, `src/gui_ir.rs`, `src/gui_emit.rs`)**: Hardened `safety::escape_rust_str` to strip Unicode BiDi/zero-width overrides and escape `0x7F` (`c.is_control()`) across all 25 codegen call sites; switched `gui_ir` input initializers and `egui`/`iced` leaf string literals to `safety::escape_rust_string_literal`.
- **Native GUI & Tailwind v4 RC hardening (`src/gui_emit.rs`, `src/templates.rs`, `src/porter/mod.rs`, `src/verify.rs`)**: Added `iced_struct_ident` collision guard (`Message`, `Task`, `Element`, `Color`, `Border`, `Padding`, `Background`), filtered statically hidden children in `iced` grids to match `egui`, clamped `egui::Grid::num_columns` with `.max(1)`, guarded emitted floats via `finite_f32`, fixed UTF-8 `ch.len_utf8()` escape stepping in `ensure_tailwind_v4_source_directive` and `has_balanced_rust_delimiters` (including `'''` char-literal desync), deduplicated `written_files` on Tailwind v4 `@source` injection, and normalized `./` / `\` separators for `GATED_ARTIFACTS`.

### Documentation
- **Full `v0.3.1` documentation parity**: Synced `README.md`, `AGENTS.md`, `CONTEXT.md` (33 modules with live line counts), `llms.txt`, `SECURITY.md`, `skills/rustport/SKILL.md`, `docs/ROADMAP.md`, `docs/TEST_EVIDENCE.md`, `docs/JSON_SCHEMA.md`, `docs/SECURITY_AUDIT.md`, and all 6 versioned plugin manifests (`0.3.1`) plus 6 unversioned manifests validated via `_tools/sync_check.py`.

## [0.3.0] - 2026-12-25

### Added
- **Post-upgrade plugin & MCP sync (`rustport setup --refresh`, `src/setup.rs`, `src/main.rs`)**: Scans only already-installed `SKILL.md` files (canonical `.agents/skills/rustport/SKILL.md` and/or per-agent copies) and existing standalone MCP snippets across project/global scopes, diffs against embedded templates, and updates only outdated files without creating directories for unused harnesses (supports `--dry-run`, `--json`, `-g`/`--global`, and `--mcp`/`--plugin` component filters).
- **Safe interactive auto-update (`rustport update`, `src/update.rs`, `src/main.rs`)**: Two-phase human-TTY upgrade flow with `std::process::Command` strictly isolated to `src/update.rs` (allowlist enforced by `_tools/sync_check.py`, zero shell invocations, MCP `update` strictly offline/read-only): Phase 1 fetches GitHub Releases JSON via HTTPS-pinned `curl` (256 KiB cap), Phase 2 prompts `[y/N]`, verifies Cargo-managed installs (with Windows `rustport.exe.old` rename + rollback), runs `cargo install rustport --version <semver> --locked --force`, and automatically runs `<new_exe> setup --refresh`.
- **Port verification loop (`rustport verify` CLI & MCP `verify`, `src/verify.rs`, `src/main.rs`, `src/mcp.rs`)**: Read-only, symlink-safe audit of `<output>` against `PORTING_STATE.json` and `PORTING_MANIFEST.json`, reporting missing modules/assets, orphaned `src/converted/*.rs` files, manifest drift, symlink violations, and bounded `{{rustport: ...}}` placeholder scans (`--limit 1..=500`, `--strict` exits `1`, `--json` with `schema_version: 1`).
- **Native GUI layout & widget mapping hints (`src/porter/gui_hints.rs`, `src/porter/mod.rs`, `src/porter/plan.rs`)**: Extracts layout containers, widgets, and events from HTML/JSX/SFC, Qt (C++/PyQt/QML/UI XML), Python Tkinter, and Tcl/Tk sources for `egui`, `iced`, and `slint`, generating target-idiomatic `src/ui_hints.rs` starter stubs and a `## Native GUI Layout & Widget Hints` table in `PORTING_PLAN.md` (with shared cumulative `--max-bytes` accounting).
- **E2E regression & adversarial test suite (`tests/real_world_cases.rs`, `tests/cli_instrumentation.rs`)**: Added `v030_beta01_e2e_regression_and_adversarial_suite` plus targeted unit/CLI tests across all 4 `v0.3.0` pillars.

### Security
- **Cumulative `v0.3.0` `@egm` Goldfish hardening (`src/setup.rs`, `src/verify.rs`, `src/update.rs`, `src/porter/gui_hints.rs`, `_tools/sync_check.py`)**:
  - Neutralized ANSI/OSC/BiDi terminal escapes in `SetupRefreshReport::to_human()` (`sanitize_terminal_text`).
  - Made `check_no_symlink_components` in `src/verify.rs` fail-closed on non-`NotFound` metadata errors and added post-open symlink/reparse-point checks to `read_json_file_nofollow` (`src/verify.rs`) and `read_existing_file_bounded` (`src/setup.rs`).
  - Hardened `src/porter/gui_hints.rs` and `src/porter/plan.rs` with `is_safe_source_rel` symlink/reparse-point walks, post-open `read_source_capped` checks, shared cumulative `--max-bytes` accounting on all reads, `escape_rust_str` / `escape_md_cell` injection neutralization, and `mutated_gui_hints_never_panics_seeded_lcg` fuzzing.
  - Upgraded `_tools/sync_check.py` Check #5 from regex comment stripping to a Rust state-machine lexer (preserving string/raw-string/char literals and nested `/* */` comments) with grouped `use std::{..., process}` detection, and added `server.json` (including nested `packages[*].version`) to manifest drift checks.
  - Hardened `fetch_latest_release_live()` URL validation (rejecting `..`, `%`, `\\`, `?`, `#`, whitespace/control chars; `--max-redirs 5`) and preferred `CARGO_HOME/bin/cargo` when available as a plain regular file before falling back to `PATH`.
  - Hardened generated web/backend/Tauri scaffolds (`src/html_convert.rs`, `src/templates.rs`, `src/doctor.rs`, `src/porter/backend_routes.rs`, `src/config.rs`): blocked `data:image/svg+xml` / `data:application/xhtml+xml` / `data:*/javascript` / `data:*/xml` + Unicode whitespace/BiDi URL bypasses, expanded secondary URL attributes & raw HTML sinks (`innerHTML`, `outerHTML`, `[innerHTML]`, `x-html`), added public-API sanitization in `templates.rs` (`package_name`, `converted_mods`, `style.path`, BiDi stripping), scoped generated Axum `tokio` features to `["rt-multi-thread", "macros", "net"]`, added `TODO(security)` checklists in generated Axum/Tauri `main.rs`, set Unix `0o700` permissions on `doctor` temp dirs, and removed remaining parser `.unwrap()` calls.

### Documentation
- **Full `v0.3.0` documentation parity (`README.md`, `CONTEXT.md`, `AGENTS.md`, `llms.txt`, `SECURITY.md`, `CONTRIBUTING.md`, `skills/rustport/SKILL.md`, `commands/update.{md,toml}`, `docs/SECURITY_AUDIT.md`, `docs/TEST_EVIDENCE.md`, `docs/JSON_SCHEMA.md`, `docs/ROADMAP.md`, `src/lib.rs`)**: Added the `v0.3.0` Security Audit section, `v0.3.x` Deprecation & Compatibility Policy, `v0.3.1` structural HTML/Tailwind -> native GUI converter roadmap item, `setup --refresh --json` schema, 10 MCP tools & 243-test/10-fuzz-suite counts, live `CONTEXT.md` module line counts, and pre-release pipeline evidence (`v0.3.0-rc.1` `51749449674` & `v0.3.0-rc.2` `51753931978`).

## [0.2.5] - 2026-12-25

### Added
- **First-run plugin/MCP onboarding & `rustport setup` command (`src/setup.rs`, `src/main.rs`, `src/completions.rs`)**: Pure `cargo install rustport` setup UX mirroring `npx skills add` & `npx add-mcp` conventions — default **project-level** scope (global via `-g`/`--global`), optional & independent `--mcp`/`--plugin` (`--skip-mcp`/`--skip-plugin`, offline embedded `SKILL.md`), 7 harnesses (`claude`/`claude-code`, `gemini`/`gemini-cli`, `codex`, `cursor`, `antigravity`, `opencode`, `generic`), repeatable `-a`/`--agent`, `--all`, `-l`/`--list`, `-y`/`--yes`, `--copy` (default dedicated copy), `--symlink` (canonical `.agents/skills/rustport` store with relative symlinks & Windows privilege fallback, plus interactive wizard choice), `--dry-run`, `--force`, `--no-prompt`, and `--json`. Bare `rustport` on first interactive TTY launches the wizard directly; human subcommands prompt `[y/N]` once on `stderr` (persisted via `onboarding_seen`; suppressed on `mcp`, `--json`, `--no-prompt`, non-TTY, `CI=true`, and `RUSTPORT_NO_ONBOARD=1`).

### Fixed
- **Shared terminal echo sanitizer & casing preservation (`src/update.rs`, `src/setup.rs`)**: Deduplicated `sanitize_terminal_echo` as a `pub(crate)` helper reused by both `src/setup.rs` and `src/update.rs`, and fixed lowercase-before-sanitize ordering in `AgentTarget::parse` and `run_confirm_update_io`.
- **Onboarding CLI integration (`src/main.rs`)**: Routed side-effect onboarding reports to `stderr` (keeping `stdout` clean for `--json` commands), logged warnings to `stderr` on fallible onboarding calls, moved `mark_onboarding_seen` after `prompt_onboarding()` returns, encapsulated marker checks via `setup::has_onboarding_seen`, and documented `--no-prompt` as a compatibility flag.

### Security
- **Symlink-safe config dir creation & base dir validation (`src/setup.rs`)**: Replaced `fs::create_dir_all(parent)` with `ensure_config_dir_no_symlink` (ancestor `symlink_metadata` walk + `safety::create_dir_all_no_symlink`), removed racy `marker.exists()` in favor of atomic `open_staged_write_nofollow`, explicitly differentiated `ErrorKind::NotFound` in `run_setup`, rejected mixed UNC prefixes (`\/`, `/\`), gated `APPDATA`/`USERPROFILE` with `cfg!(windows)`, and documented the pure-`std` path-based TOCTOU trade-off.

### Documentation
- **Setup & onboarding parity (`README.md`, `AGENTS.md`, `llms.txt`, `skills/rustport/SKILL.md`, `docs/JSON_SCHEMA.md`, `CONTEXT.md`, `CHANGELOG.md`)**: Documented project-first `rustport setup` UX, optional `--mcp`/`--plugin` flags, `-g`/`--global`, `-l`/`--list`, bare first-run wizard, `CI=true`/`RUSTPORT_NO_ONBOARD=1`/`--no-prompt` guards, and the updated `setup --json` / `setup --list --json` (`schema_version: 1`) schemas.

## [0.2.4] - 2026-12-24

### Added
- **Interactive update confirmation flow (`src/update.rs`, `src/main.rs`, `commands/update.{md,toml}`, `src/completions.rs`)**: Added opt-in Yes/No TTY confirmation for `rustport update` when `update_available` is `true`, plus `--no-prompt` for non-interactive/agent runs, and aligned `format_upgrade_instructions` with MCP `update` (local plugin refresh + `rustport --version` verification).
- **Backend & desktop fixture corpus (`tests/fixture_corpus.rs`, `tests/fixtures/express-api/`, `tests/fixtures/electron-app/`)**: Expanded the fixture corpus from 6 to **8** end-to-end projects covering Express -> Axum 0.8 and Electron -> Tauri v2 with Rust balanced-syntax guardrails and `read_port_status` verification.
- **Expanded mutation fuzzing & stabilization suites (`src/config.rs`, `src/porter/state.rs`, `src/porter/routes.rs`, `src/paths.rs`, `tests/real_world_cases.rs`)**: Added seeded-LCG fuzz suites for glob/exclude ReDoS, `PORTING_STATE.json`, file-based routes, and cross-OS path sanitization (now **9** fuzz suites total), plus `v024_beta01_stabilization_edge_cases` and `should_prompt_update_matrix` unit test in `src/main.rs`.

### Fixed
- **Multi-line & interpolated JS/TS template-literal lexing (`src/porter/backend_routes.rs`, `src/porter/tauri_ipc.rs`)**: Tracked multi-line backtick strings across lines while keeping single-line interpolated template literals (e.g., ``app.get(`/users/${id}`, h)``) intact verbatim, truncated unclosed template tails after closing `}` at EOL so embedded fake routes cannot leak, and capped `tpl_expr_stack` nesting at `MAX_TPL_DEPTH = 256`.

### Security
- **Update prompt & terminal escape hardening (`src/update.rs`, `src/main.rs`)**: Separated `ErrorKind::Runtime` (exit `1`) from `ErrorKind::Safety` (exit `2`), added a symmetric 3-stream TTY guard (`stdin`/`stdout`/`stderr`), guarded `--release-json -` against non-TTY hangs, lazily probed TTY via `should_prompt_update<F>`, expanded `sanitize_update_echo` to strip DCS/APC/PM/SOS (7-bit `ESC \` and 8-bit C1 `U+009C` ST) plus ISO-2022 charset designations (`(`, `)`, `*`, `+`, `-`, `.`, `/`), and sanitized both `current` and `latest` version strings before writing prompts.
- **Unicode BiDi, C1, `Cf` & Default Ignorable path neutralization (`src/paths.rs`)**: Extended `is_hidden_or_bidi` to neutralize invisible fillers (`U+115F..=U+1160`, `U+17B4..=U+17B5`, `U+2800`, `U+3164`, `U+FFA0`), remaining Unicode `Cf` / Default Ignorable format controls (`U+0600..=U+0605`, `U+06DD`, `U+070F`, `U+0890..=U+0891`, `U+08E2`, `U+110BD`, `U+110CD`, `U+13430..=U+1343F`, `U+1BCA0..=U+1BCA3`, `U+1D173..=U+1D17A`, `U+FFF0..=U+FFF8`), and Plane 14 (`U+E0000..=U+E0FFF`).

### Documentation
- **Pre-release docs parity (`CONTEXT.md`, `docs/TEST_EVIDENCE.md`, `docs/SECURITY_AUDIT.md`, `docs/ROADMAP.md`, `README.md`)**: Synced all live `src/**/*.rs` line counts, 8-fixture corpus notes, `src/main.rs` unit test coverage, `cargo publish --dry-run` size (`101 files, 1.1 MiB / 255.0 KiB compressed`), and `v0.2.4` security audit notes.

## [0.2.3] - 2026-12-24

### Added
- **Axum 0.8 backend route & handler extractor (`src/porter/backend_routes.rs`, `src/porter/mod.rs`, `src/porter/plan.rs`, `src/templates.rs`)**: Detects backend HTTP routes across Express (`app`/`router`), FastAPI/Flask decorators (including chained, multiline, raw strings, and kwargs), Go (`net/http`, Gin, Echo, Chi, Fiber), and Next.js App Router API routes (`route.{ts,js}`), normalizing paths to Axum 0.8 `{param}` / `{*wildcard}` syntax and generating starter `src/routes.rs`, `src/main.rs`, and `## Backend Routes` tables in `PORTING_PLAN.md`.
- **Electron -> Tauri v2 IPC stub extractor (`src/porter/tauri_ipc.rs`, `src/porter/mod.rs`, `src/porter/plan.rs`, `src/templates.rs`)**: Detects `ipcMain.handle` / `ipcMain.on` / `ipcRenderer.invoke` / `ipcRenderer.send` channels (including TypeScript generics and multiline calls) and scaffolds `src/commands.rs` (`#[tauri::command]` stubs) wired into `tauri::generate_handler![...]` in `src/main.rs` plus a `## Tauri IPC Commands` table in `PORTING_PLAN.md`.
- **Enhanced interactive CLI wizard & router dependency sync (`src/frameworks.rs`, `src/main.rs`, `src/templates.rs`)**: Extends interactive `port` mode to prompt for `--copy-assets` and an optional `--dry-run` preview before writing (strictly fail-fast exit `2` on non-TTY stdin), and automatically enables the `dioxus` `router` feature (`features = ["web", "router"]`) or adds `leptos_router` / `yew-router` to generated `Cargo.toml` when file-based routes are detected.
- **Complete 8-framework examples & E2E suites (`examples/`, `tests/cli_instrumentation.rs`, `tests/real_world_cases.rs`)**: Added committed before/after examples with PNG/SVG visual previews for all 8 targets (`dioxus`, `leptos`, `yew`, `egui`, `iced`, `slint`, `tauri`, `axum`) indexed in `examples/README.md`, plus `v023_beta01_axum_tauri_wizard_and_router_deps_e2e` and `v023_beta02_security_and_regression_suite`.

### Security
- **`v0.2.3` adversarial hardening (`src/porter/backend_routes.rs`, `src/porter/tauri_ipc.rs`, `src/frameworks.rs`, `src/porter/mod.rs`, `docs/SECURITY_AUDIT.md`)**:
  - Atomic two-phase `RouteTrieNode` canonicalizer preventing Axum 0.8 / `matchit` startup panics from conflicting parameter names, mixed param/catch-all siblings, or partial-mutation poisoning.
  - Strict bounds (`MAX_ROUTE_PATH_LEN = 512`, `MAX_ROUTE_PARAMS = 32`, `MAX_HANDLER_NAME_LEN = 96`, `HashSet` O(1) deduplication) and keyword-safe handler truncation.
  - Shared comment/string scanner (`strip_c_comments_line`) handling multi-line block comments, backtick escaping, and Go rune literals (`'...'`).
  - Full ANSI CSI/OSC escape stripping in interactive wizard error echoes (`sanitize_prompt_echo`).
  - Unified byte-budget accounting for `tauri_ipc`, `--resume` without `--force` split-brain warnings for `src/routes.rs` and `src/commands.rs`, and seeded-LCG mutation fuzz tests for both extractors.

## [0.2.2] - 2026-12-24

### Added
- **Read-only `status` command & MCP tool (`src/porter/state.rs`, `src/main.rs`, `src/mcp.rs`)**: Safely inspects `<output>/PORTING_STATE.json` via `open_file_nofollow`, reports completion counts/percentage, `skipped_with_reason`, and bounded `next_batch` suggestions (`--limit 1..=100`).
- **Offline-safe `update` / `/update` command & MCP tool (`src/update.rs`, `commands/update.{md,toml}`)**: Pure `std`-only SemVer 2.0.0 comparator and GitHub Releases / crates.io JSON extractor (`--latest`, `--release-json <FILE|->`, `--json`) with agent plugin slash commands.
- **Selective porting (`--only <GLOB>` / `--file <PATH>`, `src/porter/mod.rs`, `src/mcp.rs`)**: Supports repeatable glob and path scoping in CLI and MCP using the ReDoS-safe DP `glob_match` engine, accounting non-matching UI files as `"filtered_by_only"` and integrating cleanly with `--resume`.
- **MCP `prompts` (`prompts/list`, `prompts/get`, `src/mcp.rs`)**: Advertises `prompts` capability with built-in dry-run-first workflows (`port-project` and `continue-port`).
- **Adaptive CLI UI/UX (`src/ui.rs`, `src/scanner.rs`, `src/porter/mod.rs`, `src/main.rs`)**: `std`-only ANSI highlighting respecting `IsTerminal`, `NO_COLOR`, and `TERM=dumb` (disabled on pipes and `--json`), grouped ASCII trees for `scan` and `port --dry-run`, actionable one-line `hint:` messages on exit code `2`, and TTY-only `stderr` progress counters.

### Changed
- **Documentation & agent surface parity (`README.md`, `src/lib.rs`, `AGENTS.md`, `llms.txt`, `skills/rustport/SKILL.md`, `docs/JSON_SCHEMA.md`, `docs/SECURITY_AUDIT.md`, `examples/ported-sveltekit-tailwind-app/`)**: Synchronized all human, crate-root rustdoc, and agent docs with `v0.2.2` features and updated the committed SvelteKit example with merged static + conditional `class`.

### Fixed
- **SFC static + conditional class merging (`src/sfc_convert.rs`)**: Merges static `class="..."` with Svelte `class:name={cond}` and Vue `:class` directives into a single conditional `class` attribute across Dioxus, Leptos, and Yew instead of emitting duplicate `class` attributes.
- **Windows verbatim path display (`src/paths.rs`)**: Strips `\\?\` (and converts `\\?\UNC\`) in `normalize_display` so `rustport status` output and copy-pasteable `hint:` commands emit clean `C:/...` paths instead of `//?/C:/...`.
- **Scan tree deduplication (`src/scanner.rs`)**: Prevents JSX/TSX and SFC files from appearing twice in `scan`'s `Tree preview:` (once as `jsx`/`sfc` and again as `code`).

### Security
- **`v0.2.2` hardening (`src/update.rs`, `src/ui.rs`, `src/porter/state.rs`, `src/mcp.rs`, `commands/update.{md,toml}`)**: Strict `{repo}/releases/tag/<safe_tag>` URL validation, draft release rejection, UTF-8 BOM stripping, UNC/NT device & protected system-dir blocking, TTY stdin hang guard, `--proto '=https' --tlsv1.2` pinning, terminal C0/DEL/C1 escape sanitization, `PORTING_STATE.json` control-char/length validation, and MCP `prompts/get` backtick/quote breakout blocking with JSON escaping.

## [0.2.1] - 2026-12-24

### Added
- **Vue & Svelte SFC semantic parity (`src/sfc_convert.rs`)**: Expanded Vue `<script setup>` (`defineProps`, `ref`, `computed`) and Svelte `<script>` (`export let`, `$props()`, `$state`, `$derived`) lowering plus semantic template directives (`v-if`/`v-else-if`/`v-else`, `v-for` + `:key`, `@event`, `:class`, dynamic bindings, `<slot />`, Svelte `{#if}`, `{#each}`, `on:event`, `class:name`, `{@render children()}`) across Dioxus, Leptos, and Yew.
- **CSS & Tailwind wiring (`src/porter/assets.rs`, `src/templates.rs`, `src/porter/plan.rs`)**: Detects Tailwind v3 (`@tailwind`) and v4 (`@import "tailwindcss"`) entries, skips `*.module.css`, wires global stylesheets into Dioxus `src/main.rs` (`asset!()` + `document::Stylesheet`) and Leptos/Yew `index.html` (`<link data-trunk rel="css" ... />`), and annotates `[Tailwind entry]` in `PORTING_PLAN.md`.
- **File-based page-to-route wiring (`src/porter/routes.rs`, `src/porter/mod.rs`, `src/porter/plan.rs`)**: Maps Next.js App Router (`app/**/page.*`), SvelteKit (`src/routes/**/+page.svelte`), and Astro (`src/pages/**`) hierarchies into a `## Routes` table in `PORTING_PLAN.md` and starter `src/routes.rs` stubs (`dioxus-router`, `leptos_router`, `yew-router`).
- **Real-world SvelteKit + Tailwind v4 example (`examples/ported-sveltekit-tailwind-app/`)**: Added a committed hand-written SvelteKit (Svelte 5 runes, Tailwind CSS v4, CSS module, multi-page file-based routing) source plus its generated Leptos scaffold (`src/routes.rs`, `index.html`, `src/converted/`, `PORTING_PLAN.md`, `PORTING_STATE.json`, `PORTING_MANIFEST.json`) and linked it in `README.md`.
- **Crate-level rustdoc parity (`src/lib.rs`)**: Synced crate-root documentation for `cargo publish` / `docs.rs` with the current `README.md`.
- **End-to-end & regression test suites (`tests/real_world_cases.rs`, `tests/cli_instrumentation.rs`)**: Added cross-feature `v0.2.1` E2E tests (SvelteKit + Tailwind v4 + routing + `--dry-run`/`--resume`, Vue + Tailwind v3 + adversarial route hardening, CLI/MCP `convert-sfc` & `port`, and security regression suites).

### Changed
- **License updated to MITNC-1.0 (`LICENSE`, `Cargo.toml`, `README.md`, plugin manifests)**: Adopted `MIT + NO CLAUDE License` (`LicenseRef-MITNC-1.0`) with `license-file = "LICENSE"` in `Cargo.toml`.
- **Android release toolchain (`.github/workflows/release.yml`)**: Upgraded Android `aarch64` cross-compilation to **Android NDK r30 LTS (`30.0.16248370`) / API 37** with SHA-1 checksum verification (`5107f898313790e449e87eee2183d9a20602dee9`).

### Fixed
- **Windows release build shell compatibility (`.github/workflows/release.yml`)**: Explicitly set `shell: bash` on the `Build release binary` step so `"$MATRIX_TARGET"` expands consistently across Linux, macOS, and Windows runners.

### Security
- **SFC, Porter & Template hardening (`src/sfc_convert.rs`, `src/porter/mod.rs`, `src/porter/routes.rs`, `src/porter/plan.rs`, `src/templates.rs`, `src/frameworks.rs`)**: Neutralizes forged `data-rp-*`/`__RP_SFC_*` tokens, caps SFC nesting (`MAX_SFC_DEPTH = 64`), escapes stylesheet header comments and quoted-only bounded `asset_rewrites`, hardens private `_`-prefixed routes and Yew `NotFound`/`/404` collisions, escapes `'` and control chars in `escape_html_attr`, applies `escape_md_inline` across `PORTING_PLAN.md`, and bounds interactive `prompt_framework` stdin reads to 1024 bytes.
- **MCP JSON-RPC 2.0 hardening (`src/mcp.rs`)**: Enforces `jsonrpc: "2.0"` object envelopes, validates `id` types and length (`<= 256` chars), rejects empty batches (`[]`) with `-32600`, negotiates `initialize.protocolVersion` against an explicit allowlist, truncates reflected names in error messages, rejects whitespace-only paths, validates `SafetyLimits` on `scan`/`port`, and advertises `additionalProperties: false` on every tool schema.
- **CI/Release workflow hardening (`.github/workflows/ci.yml`, `.github/workflows/release.yml`)**: Eliminated all `${{ ... }}` expression interpolations inside `run:` shell blocks by moving them to `env:` variables.

## [0.2.0] - 2026-12-24

### Added
- **Component props extraction (`src/jsx_convert.rs`, `src/html_convert.rs`)**: Extracts destructured React/TSX props and TypeScript types (`string`, `boolean`, `number`, `string[]`/`Array<T>`, `React.ReactNode`/`JSX.Element`, callbacks, optional `?`, and default values) into Rust component signatures (`#[component]` params for Dioxus/Leptos, `#[derive(Properties)]` structs + local prop bindings for Yew).
- **Dynamic, boolean & template-literal attributes (`src/jsx_convert.rs`, `src/html_convert.rs`)**: Maps dynamic boolean attributes (`checked={done}`, `disabled={!ready}`), dynamic value/string attributes (`value={name}`, `href={item.url}`, `src`, `placeholder`, `aria-label`, etc.), and simple template-literal attributes (``className={`base ${extra}`}`` -> `format!(...)`) directly to idiomatic Rust across Dioxus, Leptos, and Yew.
- **`useMemo` & `useCallback` hook preludes (`src/jsx_convert.rs`)**: Surfaces `useMemo` and `useCallback` calls as target-aware `// TODO` preludes (`use_memo`/`Memo::new`/`use_callback`/`Callback::new`) in source order.
- **Modularized `src/porter/` & English parity (`src/porter/`, `src/frameworks.rs`, `docs/ROADMAP.md`)**: Split `src/porter.rs` into focused internal submodules (`mod.rs`, `assets.rs`, `state.rs`, `manifest.rs`, `plan.rs`, `tests.rs`) preserving all public exports, standardized all 8 frameworks' CLI/JSON copy to English, and published `docs/ROADMAP.md`.
- **Balanced-syntax guardrail & real-world integration test suite (`tests/fixture_corpus.rs`, `tests/real_world_cases.rs`, `tests/cli_instrumentation.rs`)**: Added output syntax guardrails across all 6 starter fixtures x 3 targets, end-to-end CLI/MCP `v0.2.0` tests, and a real-world production test suite (E-Commerce Checkout TSX, SaaS untrusted XSS/security, Vue 3/SvelteKit/Astro SFCs, monorepo cross-OS portability + `egui` non-HTML accounting, deep-nesting >140-level Unicode/regex stress, and full-cycle `port` -> `resume` idempotency).

### Security
- **Sentinel spoofing & Rust code-injection defense (`src/html_parser.rs`, `src/jsx_convert.rs`, `src/html_convert.rs`)**: Stripped internal AST sentinel control bytes (`\u{1}`, `\u{2}`, `\u{3}`) at HTML/SFC and JSX string-literal boundaries and added renderer-side identifier, member-path, and prop-type validation as defense in depth.
- **Dangerous URL scheme neutralization (`src/html_convert.rs`)**: Neutralizes `javascript:`, `vbscript:`, and `data:text/html` (case- and whitespace/control-insensitive) on `href`, `src`, `action`, `formaction`, and `xlink:href` across Dioxus, Leptos, and Yew with explicit `// SECURITY:` comments.
- **Unified raw HTML sink guardrails (`src/html_convert.rs`, `src/sfc_convert.rs`, `docs/SECURITY_AUDIT.md`)**: Flags `dangerouslySetInnerHTML`, `v-html`, `set:html`, `srcdoc`, and Svelte `{@html ...}` with `// SECURITY: raw HTML sink (...) requires sanitization before porting`.
- **TS `$`-prop identifier sanitization (`src/jsx_convert.rs`, `src/html_convert.rs`)**: Normalizes `$`-prefixed and non-identifier prop names and Rust keywords into valid Rust identifiers.

### Fixed
- **Windows debug stack-overflow on deep nesting (`src/html_parser.rs`, `src/jsx_convert.rs`)**: Aligned `MAX_HTML_DEPTH` and `MAX_JSX_DEPTH` to `64` (matching `json.rs`), preventing stack overflows on Windows debug threads when converting deeply nested HTML/JSX trees.
- **MSRV 1.70 & Clippy zero-warning hygiene**: Replaced Rust 1.82+ `Option::is_none_or` calls with MSRV `1.70`-compatible `map_or(true, ...)`, fixed a char-boundary loop in the JSX fuzz test, and resolved all `cargo clippy --all-targets --locked -- -D warnings` lints.

## [0.2.0-rc02] - 2026-12-24

### Release Candidate Polish
- **Verification evidence refresh (`docs/TEST_EVIDENCE.md`, `docs/ROADMAP.md`)**: Recorded the `v0.2.0` 152-test matrix (including `tests/real_world_cases.rs`), Clippy MSRV `1.70` zero-warning gate, and 7-platform release binary verification from `v0.2.0-rc01`.

## [0.2.0-rc01] - 2026-12-24

### Release Candidate Freeze
- **Release candidate verification (`v0.2.0-rc01`)**: Feature-freeze candidate consolidating all `v0.2.0-alpha01` through `v0.2.0-beta03` work - modularized `src/porter/`, TS props & dynamic attribute extraction, `useMemo`/`useCallback` preludes, sentinel/URL/raw-HTML security guardrails (HTML/JSX/Vue/Svelte/Astro/`srcdoc`), Windows deep-nesting stack-safety cap (`64`), MSRV `1.70` / Clippy zero-warning hygiene, and real-world integration test suite.
- **Verified standing invariants**: zero external dependencies in `Cargo.lock`, zero `unsafe` blocks and zero `std::process::Command` in `src/`, `--locked` release binary smoke-tested end-to-end.

## [0.2.0-beta03] - 2026-12-23

### Added
- **Monorepo, cross-OS portability & adversarial stress tests (`tests/real_world_cases.rs`)**: Added real-world monorepo tests covering Windows reserved filenames (`aux.tsx`), `rustport.toml` exclusions, non-HTML target (`egui`) accounting, plus deep-nesting (>140 levels), Unicode/emoji, and regex-literal stress tests across Dioxus, Leptos, and Yew.

### Fixed
- **Windows debug stack-overflow on deep nesting (`src/html_parser.rs`, `src/jsx_convert.rs`)**: Aligned `MAX_HTML_DEPTH` and `MAX_JSX_DEPTH` to `64` (matching `json.rs`), preventing stack overflows on 1 MiB/2 MiB Windows debug stacks when converting deeply nested (>128-level) HTML/JSX trees.

### Documentation
- **Pre-release docs sync (`CONTEXT.md`, `llms.txt`)**: Updated architecture map and agent summary to reflect all 22 modules, `v0.2.0` JSX/SFC capabilities, security guardrails, and the `tests/real_world_cases.rs` suite.

## [0.2.0-beta02] - 2026-12-23

### Added
- **Real-world integration test suite (`tests/real_world_cases.rs`)**: Added end-to-end production scenario tests spanning E-Commerce Checkout TSX (`useState`/`useMemo`/`useCallback`/`useEffect`/`useRef`, TS arrays/ReactNode/optional props, dynamic attrs), SaaS untrusted user-content XSS hardening, Vue 3/SvelteKit/Astro SFC components, and full-cycle `port` -> `resume` idempotency with asset/CSS copying across Dioxus, Leptos, and Yew.
- **`useMemo` & `useCallback` hook preludes (`src/jsx_convert.rs`)**: Surfaces `useMemo` and `useCallback` calls as target-aware `// TODO` preludes (`use_memo`/`Memo::new`/`use_callback`/`Callback::new`) in source order instead of omitting them silently.

### Security
- **`iframe srcdoc` raw HTML sink guardrail (`src/html_convert.rs`, `docs/SECURITY_AUDIT.md`)**: Extended raw HTML sink detection to flag `srcdoc` with `// SECURITY: raw HTML sink (srcdoc) requires sanitization before porting` across all markup targets.

## [0.2.0-beta01] - 2026-12-23

### Security & SFC Parity
- **Unified raw HTML sink guardrails across SFCs (`src/sfc_convert.rs`)**: Extended `SECURITY: raw HTML sink (...)` warnings to Svelte `{@html ...}`, Vue `v-html`, and Astro `set:html` across Dioxus, Leptos, and Yew, matching React `dangerouslySetInnerHTML` and HTML parity.

### Quality, MSRV & Verification
- **MSRV 1.70 & Clippy zero-warning polish (`src/jsx_convert.rs`, `src/completions.rs`, `src/porter/mod.rs`, `src/safety.rs`)**: Replaced Rust 1.82+ `Option::is_none_or` calls with MSRV 1.70-compatible `map_or(true, ...)`, fixed a char-boundary truncation loop in the JSX fuzz test, and resolved all `cargo clippy --all-targets --locked` warnings.
- **End-to-end CLI & MCP integration tests (`tests/cli_instrumentation.rs`)**: Added `v020_cli_and_mcp_security_and_props_end_to_end` covering `convert-jsx`, `convert-sfc` (Svelte), and MCP `convert_html` for TS props, dynamic attributes, dangerous URL neutralization, raw HTML sinks, and sentinel spoofing.

## [0.2.0-alpha03] - 2026-12-23

### Security
- **Sentinel spoofing & Rust code-injection defense (`src/html_parser.rs`, `src/jsx_convert.rs`, `src/html_convert.rs`)**: Stripped internal AST sentinel control bytes (`\u{1}`, `\u{2}`, `\u{3}`) at HTML/SFC and JSX string-literal boundaries, and added renderer-side identifier/member-path/prop-type validation on `VALUE_EXPR_SENTINEL`, `TEMPLATE_EXPR_SENTINEL`, `Node::Expr`, `Node::List`, `ComponentProp`, and `dioxus_attr_name`.
- **Dangerous URL scheme neutralization (`src/html_convert.rs`)**: Neutralizes `javascript:`, `vbscript:`, and `data:text/html` (case- and whitespace/control-insensitive) on `href`, `src`, `action`, `formaction`, and `xlink:href` across Dioxus, Leptos, and Yew with explicit `// SECURITY:` comments.
- **Raw HTML sink guardrails (`src/html_convert.rs`)**: Replaces `dangerouslySetInnerHTML`, `v-html`, and `set:html` with visible `// SECURITY:` warnings instead of forwarding raw HTML attributes.
- **TS `$`-prop identifier sanitization (`src/jsx_convert.rs`, `src/html_convert.rs`)**: Sanitizes `$`-prefixed and non-identifier prop names into valid Rust identifiers, backed by new security regression tests and `docs/SECURITY_AUDIT.md` addendum.

## [0.2.0-alpha02] - 2026-12-23

### Added
- **Dynamic value & string attributes (`src/jsx_convert.rs`, `src/html_convert.rs`):** Maps simple identifier/member expressions on standard HTML value/link attributes (`value`, `href`, `src`, `alt`, `title`, `placeholder`, `id`, `name`, `aria-label`, etc.) directly to idiomatic Rust expressions across Dioxus, Leptos, and Yew instead of `"{{rustport: ...}}"` placeholders.
- **Extended TypeScript prop types (`src/jsx_convert.rs`):** Maps array prop types (`string[]`, `number[]`, `boolean[]`, `Array<T>`) to `Vec<T>` and `React.ReactNode` / `JSX.Element` to target UI node types (`Element`, `Children`, `Html`).
- **Yew prop local bindings (`src/html_convert.rs`):** Emits automatic `let <prop> = props.<prop>` (or `.clone()`) bindings at the top of generated Yew function components so extracted props resolve directly inside `html!` expressions and conditionals.
- **Expanded syntax guardrail tests (`tests/fixture_corpus.rs`):** Added direct balanced-syntax guardrail coverage across `convert_jsx` and `convert_sfc` (Vue, Svelte, Astro) for all three HTML targets.

## [0.2.0-alpha01] - 2026-12-23

### Added
- **Roadmap documentation (`docs/ROADMAP.md`):** Published the `v0.2.x` -> `v0.3.x` release plan and standing invariants, linked from `AGENTS.md`, `README.md`, and `llms.txt`.
- **Component props extraction (`src/jsx_convert.rs`, `src/html_convert.rs`):** Extracts destructured React/TSX component props and simple TypeScript types (`string`, `boolean`, `number`, callbacks, optional `?` / defaults) into Rust signatures (`#[component]` parameters for Dioxus/Leptos, `#[derive(Properties, PartialEq)]` structs for Yew).
- **Dynamic boolean & template-literal attributes (`src/jsx_convert.rs`, `src/html_convert.rs`):** Maps dynamic HTML boolean attributes (`checked={done}`, `disabled={!isReady}`) and simple template literals (``className={`base ${extra}`}``) to idiomatic Rust expressions (`format!`) across Dioxus, Leptos, and Yew instead of `"{{rustport: ...}}"` placeholders.
- **Output syntax guardrail test (`tests/fixture_corpus.rs`):** Verifies balanced delimiters (`{}`, `()`, `[]`), closed string literals and comments, and zero leaked internal sentinels across all 6 fixture projects and all 3 HTML targets (`dioxus`, `leptos`, `yew`).

### Changed
- **Modularized `src/porter/`:** Split `src/porter.rs` into focused internal submodules (`mod.rs`, `assets.rs`, `state.rs`, `manifest.rs`, `plan.rs`, `tests.rs`) while preserving the public `PortOptions`, `PortReport`, `AssetMapping`, and `run_port` API; updated `CONTEXT.md` and `_tools/sync_check.py` to track nested `src/**/*.rs` modules.
- **English parity in `src/frameworks.rs`:** Standardized all 8 framework descriptions, pros, cons, `best_for` summaries, and human-table labels to English for consistency across CLI output and `frameworks --json`.
- **Security audit addendum (`docs/SECURITY_AUDIT.md`):** Documented the `v0.1.5` hardening pass (pinned `mcp-publisher` SHA-256 + job split, byte-slice JSON parser, `StagedFile` atomic overwrites, and `validate_component_name`).

## [0.1.5] - 2026-12-23

Security hardening release:

- Release workflow supply chain: split `publish` into least-privilege
  `publish-crate` and `publish-mcp` (ordered after `publish-crate`),
  pin `mcp-publisher` to `v1.8.41` with SHA-256 verification and
  `--no-same-owner` extraction, and replace `eval exec` in the Zig
  cross-linker wrapper with bash array forwarding.
- JSON parser (`src/json.rs`): stream directly over UTF-8 byte slices
  instead of allocating `Vec<char>`, avoiding ~4x memory amplification
  on large MCP request lines.
- Atomic staged overwrites (`src/safety.rs`, `src/porter.rs`): `--force`
  writes to an exclusive sibling temp file and renames into place,
  preserving existing hardlinks and keeping original files intact on
  write errors or `byte_cap_exceeded`.
- Consistent `--component` validation across CLI and MCP (128-byte cap
  and control-character rejection).

## [0.1.4] - 2026-12-23

Plugin MCP auto-registration patch, no code changes since 0.1.3:

- Repo ships `.mcp.json` so the Claude Code plugin registers the
  `rustport mcp` server automatically on install; Gemini extension and
  Codex plugin manifests declare `mcpServers` the same way. The
  `rustport` binary must be installed and on PATH
  (`cargo install rustport`).

## [0.1.3] - 2026-12-23

Registry patch release, no code changes since 0.1.2:

- README carries the MCP registry ownership marker
  (`mcp-name: io.github.AnandaAp/rustport`) and the repo ships a
  `server.json` for the official MCP Registry.
- Release workflow: Apple jobs are optional and never block publishing;
  release notes are generated from this changelog.

## [0.1.2] - 2026-12-22

Stable release of the 0.1.2 alpha/beta line. Highlights since 0.1.1:

- Port honesty: truncated and skipped-with-reason files are reported,
  every scanned file is accounted for, and `PORTING_STATE.json`
  separates converted modules from preexisting ones.
- JSX/TSX and SFC (Vue, Svelte, Astro) conversion with semantic hooks
  mapping (`useState`, `useEffect`, `useRef`, handlers, lists,
  conditionals, `{children}`, spread props) for Dioxus, Leptos, Yew.
- `port --resume` continues from `PORTING_STATE.json`, retrying
  skipped files; CSS pipeline records stylesheets with `used_by`.
- MCP server mode (`rustport mcp`): seven native tools for agents,
  dry-run by default, writes require explicit confirmation.
- Stable JSON output with `schema_version: 1`, documented in
  `docs/JSON_SCHEMA.md` and locked by snapshot tests.
- Cross-platform path safety (Windows, macOS, Linux), optional
  `rustport.toml` config, and an asset pipeline with `referenced_by`.
- Security audit with all findings patched and regression-tested;
  zero external dependencies. 141 tests green.

## [0.1.2-beta03] - 2026-12-22

### Added

- Cross-platform path safety for every OS, not only Windows: generated
  filenames sanitize Windows reserved device names (any extension),
  invalid/control characters, and trailing dots/spaces, cap component
  length, and dedupe case-insensitive collisions (NTFS/APFS)
  deterministically. Windows drive (any letter), UNC, root-relative,
  and backslash-traversal paths are refused on any host OS;
  source/output overlap is case-insensitive on Windows/macOS; macOS
  `/private` system prefixes and Linux `/root` are blocked. JSON and
  state paths use forward slashes.
- Optional `rustport.toml` config (source root, then cwd) with
  `framework`, `copy_assets`, `max_files`, and `exclude` glob
  patterns. CLI flags override config (`--no-copy-assets` included),
  `--no-config` disables lookup, unknown keys warn in the output,
  malformed or hostile config exits `2`, and excluded files are
  reported in scan/port output and state, never silently dropped.
- Asset pipeline: images/fonts/media referenced from converted files
  and copied CSS are copied under `assets/` with relative structure
  preserved, simple-string references in generated code are rewritten
  to the copied path, and mappings are recorded in
  `PORTING_STATE.json` `assets` with `referenced_by` (also in port
  JSON). Unreferenced public assets are still copied.
- Committed example at `examples/ported-react-app/` (hand-written
  React source plus the generated Dioxus scaffold, clearly labeled);
  excluded from the crates.io package to keep it small.
- `SECURITY.md` reporting policy and `docs/SECURITY_AUDIT.md`.

### Security

- Full-codebase audit with patches and regression tests (details and
  residual risks in `docs/SECURITY_AUDIT.md`): doctor temp-dir
  symlink adoption, case-insensitive overlap bypass, non-C: Windows
  system paths, unbounded reads/copies after size checks (one
  cumulative `--max-bytes` budget, enforced during copy), resume-state
  backslash traversal, JSON duplicate keys/strict numbers/node cap,
  MCP unknown-argument rejection and batch cap, convert input
  symlink/FIFO refusal, bounded `--max-files`/`--max-bytes` ranges,
  scanner entry caps, stepwise no-symlink output creation, and
  workflow hardening (least-privilege permissions, no
  `secrets: inherit`, `persist-credentials: false`, `--locked`
  everywhere). Zero third-party dependencies verified in
  `Cargo.lock`; no shell-out and no `unsafe` in `src/`.

## [0.1.2-beta02] - 2026-12-22

### Added

- Deep JSX expression conversion for `dioxus`/`leptos`/`yew`: `useEffect`
  becomes dioxus `use_effect`, leptos `Effect::new`, or yew
  `use_effect`/`use_effect_with` (simple identifier deps mapped, other deps
  named in a comment) with non-trivial bodies carried as TODO comments;
  `useRef` becomes an honest typed placeholder per target (dioxus
  `use_signal`, leptos `NodeRef` comment, yew `use_node_ref`) naming the
  React type and initial value; `{children}`/`{props.children}` renders
  through the target children prop with a matching component signature;
  spread props (`{...props}`) on DOM elements and components become visible
  TODO placeholders naming the spread; simple conditional classes
  (`className={cond ? "a" : "b"}`, `cond && "a"`) become target conditional
  class expressions, with complex conditions kept as TODO placeholders.
  Nothing is dropped silently: previously invisible `useEffect`/`useRef`
  logic now surfaces in generated code.
- Stable JSON schema: every JSON object (`scan`, `port`, `doctor`,
  `frameworks`, `PORTING_MANIFEST.json`, `PORTING_STATE.json`, MCP
  `structuredContent`) carries `"schema_version": 1` as its first key,
  documented in `docs/JSON_SCHEMA.md` (fields, types, exit codes) and
  guarded by exact key-set snapshot tests so schema drift fails tests.
- Publish rehearsal (no publish): `cargo publish --dry-run`,
  `cargo package --list`, local `cargo install --path .` smoke test, and a
  crates.io name-availability check, recorded in `docs/TEST_EVIDENCE.md`.

## [0.1.2-beta01] - 2026-12-22

### Added

- MCP server mode: `rustport mcp` serves Model Context Protocol over stdio
  (JSON-RPC 2.0, hand-rolled, zero dependencies) with `scan`, `frameworks`,
  `doctor`, `convert_html`, `convert_jsx`, `convert_sfc`, and `port` tools.
  `port` defaults to dry-run; writes require `dry_run: false` plus
  `confirm: true`. Malformed input returns JSON-RPC parse errors, never a
  panic; request lines are size-bounded.
- Semantic JSX conversion for `dioxus`/`leptos`/`yew`: `useState` becomes
  target state declarations, DOM event handlers become target handler syntax
  with the original body kept as a TODO comment, `.map` lists become
  iterator/`For` rendering with keys preserved, `&&`/ternary conditionals
  become target conditional rendering, and identifier children render as
  expressions. Unrecognized patterns stay visible placeholders.

### Fixed

- Dogfood on two real projects (a React/Vite portfolio and a React/Vite
  frontend): media assets (`.mp4`, `.webm`, audio, `.pdf`, `.txt`, `.xml`,
  `.avif`) and data files under `public/`/`assets/` (lottie JSON) are now
  classified and copied as assets instead of vanishing from accounting;
  remaining unclassified files are listed as `other_files` in scan JSON and
  as `unclassified` entries in `PORTING_STATE.json` pending.
- Component/module/prop names keep camelCase word boundaries
  (`AboutSection.tsx` -> `about_section.rs` / `AboutSection`,
  `currentTheme` -> `current_theme`) instead of flattening.
- HTML `<title>` surfaces as a port-to-head comment instead of being
  dropped with the rest of `<head>`; JSX `ref` attributes become TODO
  comments on targets without a `ref` attribute.

## [0.1.2-alpha03] - 2026-12-22

### Added

- Real-world fixture corpus: hand-written project trees under
  `tests/fixtures/` (Vite React TS, Next.js app router, Vue Vite,
  SvelteKit, Astro, plain static site) with an integration suite
  asserting expected stack detection and full port accounting (every
  HTML/JSX/SFC/CSS/asset file converted, copied, or skipped with reason;
  dry-run writes nothing).
- Converter fuzz hardening: seeded deterministic mutation tests
  (2,400 cases each) for the JSX and SFC converters covering truncation,
  fragment insertion, and slice replacement across all three markup
  targets; conversion always terminates with output, never panics.

## [0.1.2-alpha02] - 2026-12-22

### Added

- SFC conversion: `convert-sfc` subcommand and automatic `.vue`, `.svelte`,
  and `.astro` conversion during `port` (including `--files-only`) for
  `dioxus`, `leptos`, and `yew`. Vue template directives, Svelte blocks and
  events, Astro frontmatter, and expressions become clearly-marked
  placeholder comments; script/style blocks are noted, never dropped
  silently. Scanner and manifest gain `sfc_files`; port JSON gains
  `converted_sfc_count`. Format comes from `--format` or the `--input`
  extension; stdin requires `--format`.
- Resume mode: `port --resume` reads and validates the existing
  `PORTING_STATE.json` before writing (bounded, nofollow; malformed,
  wrong-framework, or traversal-carrying state exits `2` and is left
  untouched). Converted modules are left alone, previously skipped files
  are retried under current limits, and new sources are processed. Port
  JSON gains `resumed`, `already_done`, `retried`, and `newly_converted`;
  state gains a `module_sources` mapping. Cannot combine with
  `--files-only`.
- CSS pipeline: with `--copy-assets`, copied stylesheets are recorded in
  `PORTING_STATE.json` as `styles` (`source`, `copied_to`, `used_by`
  converted modules whose markup references classes in the same directory
  tree), listed in a `PORTING_PLAN.md` Styles section, and named in a
  header comment of converted modules in their directory tree. CSS that
  is not copied keeps its `skipped_with_reason` accounting.

## [0.1.2-alpha01] - 2026-12-22

### Fixed

- Port honesty: `port --json` now reports `truncated` and
  `skipped_with_reason` (byte cap, invalid UTF-8, unreadable, not
  requested); no scanned HTML/JSX/CSS/asset file is dropped silently.
  `PORTING_STATE.json` lists only modules actually written as
  `converted_modules`; pre-existing handwritten modules are reported
  separately as `preexisting_modules`, and skipped files appear in
  `pending` with their reason.
- JSX converter: explicitly closed void tags (`<br></br>`) no longer drop
  the wrapper element; regex literals are treated as opaque during
  extraction; line comments inside opening tags, `yield`/`await` JSX,
  SVG camelCase attributes, and `disabled={false}` are handled; the
  nesting depth cap surfaces as a placeholder comment.
- Scanner: stack detection parses package.json dependency keys instead of
  substring search (keywords/scripts no longer false-positive), with
  extension, config-file, `src-tauri/`, and one-level monorepo
  (`apps/*/`, `packages/*/`) fallbacks. Config checks are nofollow +
  is-file; oversized or non-UTF-8 package.json degrades to a bounded
  partial parse.
- Unix filenames containing backslashes are reported faithfully and port
  converts them; shell completions include short flags and
  `--framework`/`--target` value completion in every shell.

## [0.1.1-alpha02] - 2026-12-22

### Added

- JSX/TSX conversion: `convert-jsx` subcommand and automatic `.jsx`/`.tsx`
  conversion during `port` (including `--files-only`). Fragments, component
  tags, `className`/`htmlFor` mapping, and expression placeholders are
  supported; JavaScript logic is never evaluated.
- `completions <bash|zsh|fish|powershell>` static shell completion scripts.
- `doctor [--json]` self-check for version, framework catalog, and safety
  guardrails.
- `PORTING_STATE.json` resume state written next to `PORTING_MANIFEST.json`.
- Stack detection for Angular, Astro, Nuxt, and SvelteKit.
- Per-archive `.sha256` checksum sidecars in release builds, crates.io
  package metadata, and this changelog.

### Fixed

- Removed legacy `render_human` helpers that could panic on broken pipe.
- Cumulative byte cap across converted HTML/JSX sources during `port`.
- Bounded `convert-html`/`convert-jsx` input size (8 MiB, exit code 2).

## [0.1.1-alpha01] - 2026-12-21

### Added

- `--files-only` port mode for standalone `.rs` output.
- Modular crate layout (`lib.rs`, `templates.rs`, `html_parser.rs`, and
  focused core modules) with agent plugin manifests and `SKILL.md`.
- Positioning docs, `AGENTS.md` operating guide, `CONTEXT.md` system map,
  and recorded test evidence.

### Fixed

- Symlinked-parent output bypass into `--source` or system directories,
  including macOS canonicalized `/private/etc`, `/private/var`, `/System`.
- Exit-code contract: safety blocks exit 2, runtime/IO errors exit 1.
- Broken-pipe panic in human output; missing flag values no longer fall
  back to stdin; unknown `frameworks` flags are rejected.
- Scanner skips unreadable subdirectories and bounds empty-directory walks.

## [0.1.0] - 2026-12-21

### Added

- Initial release: agent-safe, zero-dependency pure Rust CLI with `scan`,
  `frameworks`, `convert-html`, and `port` commands.
- Scaffolding for Dioxus, Leptos, Yew, egui, iced, Slint, Tauri v2, and Axum
  with dry-run, no silent overwrites, symlink protection, and JSON output.
- Multi-platform release archives (Linux, Windows, macOS, Android, iOS)
  with combined `SHA256SUMS.txt` checksums.
