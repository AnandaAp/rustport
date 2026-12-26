# rustport → System Map & Context

Single-file map of `rustport` (sized intentionally for a 33-module crate; no `objects/`/`processes/`/`effects/` split needed). Source of truth is always the code in `src/`.

## CLI Flow

Entrypoint: [src/main.rs](src/main.rs) (`main()` dispatches 13 commands; exit codes `0` ok / `1` runtime error / `2` usage or safety block):

- `frameworks [--json]` → `cmd_frameworks` → `frameworks::render_json` / `format_table_human`
- `scan --source <DIR> [--no-config] ...` → `cmd_scan` → `config::load_config` (source root, then cwd; CLI overrides) → `scanner::scan_project_with_config` → `safety::validate_source_dir`
- `convert-html [--input <FILE>] --target <ID>` → `cmd_convert` → `html_convert::convert_html` (input capped at 8 MiB)
- `convert-jsx [--input <FILE>] --target <ID>` → `cmd_convert` → `jsx_convert::convert_jsx` (input capped at 8 MiB)
- `convert-sfc [--input <FILE>] --target <ID> [--format <vue|svelte|astro>]` → `cmd_convert` → `sfc_convert::convert_sfc` (format from `--format` or `--input` extension; stdin requires `--format`; input capped at 8 MiB)
- `port --source <DIR> --output <DIR> [--workspace | --no-workspace] [--resume] [--no-config] ...` → `cmd_port` → `config::load_config` (v1 + v2 `config_version`/`edition`/`[workspace]`/`[workspace.members]`; CLI overrides, `--no-copy-assets` overrides config true) → `frameworks::find` / `prompt_interactive` → `porter::run_port` (asset pipeline copies referenced + unreferenced assets under `assets/` with portable names and reference rewrites; `--resume` reads/validates existing `PORTING_STATE.json` before writing; malformed/traversal state exits `2` untouched)
- `completions <bash|zsh|fish|powershell>` → `cmd_completions` → `completions::completion_script`
- `doctor [--json]` → `cmd_doctor` → `doctor::run_doctor` (exit `1` if any check fails)
- `status --output <DIR> [--limit <N>] [--json]` → `cmd_status` → `porter::state::summarize_status` (reads `PORTING_STATE.json` safely via `open_file_nofollow`)
- `verify --output <DIR> [--limit <N>] [--strict] [--json]` → `cmd_verify` → `verify::verify_port_output` (read-only audit of output dir against `PORTING_STATE.json` and `PORTING_MANIFEST.json`; `--strict` exits `1` on drift)
- `setup [--refresh [--update-local-plugins]] [-a|--agent <claude|gemini|codex|cursor|antigravity|opencode|hermes|generic|all>]... [-g|--global] [--mcp|--skip-mcp] [--plugin|--skip-plugin] [--copy|--symlink] [--all] [-l|--list] [-y|--yes] [--dry-run] [--force] [--no-prompt] [--json]` → `cmd_setup` → `setup::run_setup_with_mode` / `setup::run_setup_refresh` (first-run interactive TTY onboarding + bare-command wizard + project-first standalone MCP snippets & optional `SKILL.md` plugin files + post-upgrade `--refresh` sync & opt-in `--update-local-plugins` for unmanaged global Antigravity bundles)
- `update [--latest <VER> | --release-json <FILE|->] [--no-prompt] [--json]` → `cmd_update` → `update::build_update_report` / `update::fetch_latest_release_live` / `update::execute_safe_auto_upgrade` (std-only SemVer 2.0.0 comparator & release JSON parser; interactive TTY also supports live HTTPS `curl` check + `[y/N]` `cargo` auto-upgrade + automatic `setup --refresh`; `std::process::Command` strictly isolated to `src/update.rs`)
- `mcp` → `cmd_mcp` → `mcp::run_mcp_stdio` (stdio JSON-RPC 2.0 MCP server; 10 tools: `scan`/`frameworks`/`doctor`/`convert_html`/`convert_jsx`/`convert_sfc`/`port`/`status`/`verify`/`update` (offline) + `prompts/list`/`prompts/get`, port dry-run by default with optional `workspace` bool, writes need `dry_run:false` + `confirm:true`)

## Modules

| File | Lines | Owns | Direct `crate::` imports | Unit tests |
|---|---|---|---|---|
| [src/lib.rs](src/lib.rs) | 187 | Public library module exports shared by CLI and integration tests | *(re-exports)* | unit tests run via `cargo test --lib` |
| [src/main.rs](src/main.rs) | 1355 | Thin CLI entrypoint, arg parsing helpers, `--version`/`--help`, `BrokenPipe`-safe stdout, exit codes | `rustport::*` | yes (`should_prompt_update_matrix`) + [tests/cli_instrumentation.rs](tests/cli_instrumentation.rs) |
| [src/config.rs](src/config.rs) | 1201 | Optional `rustport.toml` v1/v2 (source root, then cwd): bounded `64 KiB` / `2000`-line parser for `framework`/`copy_assets`/`max_files`/`exclude`, `config_version = 2`, target-crate `edition` (`2021`\|`2024`), `[workspace]` & `[workspace.members."<rel_path>"]`, POSIX path/Windows reserved-name validation, unknown-key warnings, DP glob matching | `safety` | yes |
| [src/paths.rs](src/paths.rs) | 413 | Cross-platform generated-name rules: Windows reserved names/invalid chars/trailing dots-spaces, component length cap, case-insensitive (NTFS/APFS) dedupe, BiDi/C1/Default Ignorable/Plane 14 neutralization, display normalization | *(leaf)* | yes |
| [src/completions.rs](src/completions.rs) | 282 | Static shell completion scripts (bash/zsh/fish/PowerShell) | *(leaf)* | yes |
| [src/doctor.rs](src/doctor.rs) | 272 | `doctor` self-check: catalog + live guardrail checks in a temp dir | `frameworks`, `json`, `porter`, `safety` | yes |
| [src/frameworks.rs](src/frameworks.rs) | 595 | `HtmlTarget`, `FrameworkInfo`, `FRAMEWORKS`, human/JSON render, interactive TTY wizard (`prompt_interactive_wizard`, `prompt_confirm_write`) | `json`, `templates` | yes |
| [src/setup.rs](src/setup.rs) | 4587 | First-run interactive TTY onboarding marker, `rustport setup` project-first non-destructive MCP/plugin (`SKILL.md`) writer, `--refresh` post-upgrade sync & read-only `external_outdated` semver check, plus opt-in `--update-local-plugins` with fail-closed marketplace/git/symlink/reparse/lock gates (`std`-only) | `json`, `safety`, `update` | yes |
| [src/gui_ir.rs](src/gui_ir.rs) | 2167 | Closed Two-Tier Native GUI IR (`LayoutNode`, `NodeMeta`, `InteractionContract`), recursive single-child unstyled wrapper collapse, and bounded HTML/JSX/SFC ingestion adapters with allowlisted inline `style` + `<style>`/`<script>` summaries | `html_convert`, `html_parser`, `jsx_convert`, `safety`, `sfc_convert`, `tailwind` | yes |
| [src/gui_emit.rs](src/gui_emit.rs) | 1893 | Native GUI code emitters for `egui` (`eframe 0.31`), `iced` (`0.13`), and `slint` (`1.9`) consuming `gui_ir::GuiDocument` with typed state/`onClick` lowering, Slint `escape_slint_string`/`sanitize_slint_ident`, dark mode, interactive states, runtime breakpoints, and deduplicated `LoweringLoss` file headers | `gui_ir`, `safety`, `tailwind` | yes |
| [src/tailwind.rs](src/tailwind.rs) | 2456 | Pure-`std` Tailwind CSS v3/v4 detector, bounded `@theme`/`tailwind.config.*` custom token extractor, Native GUI (`egui`/`iced`) utility compiler, and deduplicated `LoweringLossCollector` | `json`, `safety` | yes |
| [src/templates.rs](src/templates.rs) | 1147 | `cargo_toml_with_routes()`, `index_html()`, and `main_rs_with_styles()` scaffold templates | `safety` | yes |
| [src/update.rs](src/update.rs) | 1458 | Std-only SemVer 2.0.0 comparator, release JSON parser, interactive TTY live `curl` check + `[y/N]` `cargo` auto-upgrade + automatic `setup --refresh` + structured JSON probe & `[y/N]` local plugin refresh prompt (only module allowed to call `std::process::Command`), and offline MCP `update` report builder | `json`, `safety` | yes |
| [src/verify.rs](src/verify.rs) | 1844 | Read-only `verify` auditor comparing output dir against `PORTING_STATE.json` & `PORTING_MANIFEST.json` (missing files, `.rs`/`.slint` orphans, `build.rs`/`ui/app.slint`/`ui/**/*.slint` delimiter & interpolation audit, manifest drift, symlink/reparse violations, `{{rustport: ...}}` placeholders) | `json`, `paths`, `safety`, `update` | yes |
| [src/ui.rs](src/ui.rs) | 314 | Adaptive `std`-only CLI UI/UX helpers (`NO_COLOR`/`IsTerminal` ANSI styling, grouped ASCII tree renderer, actionable exit-2 hints, TTY progress counter) | *(leaf)* | yes |
| [src/html_parser.rs](src/html_parser.rs) | 355 | Pure-Rust bounded-depth (`MAX_HTML_DEPTH = 64`) HTML tokenizer/parser, zero-alloc lookahead, `Node`, `is_void_tag` | *(leaf)* | yes (incl. seeded-LCG mutation test) |
| [src/html_convert.rs](src/html_convert.rs) | 2207 | `convert_html`/`convert_nodes` for `dioxus` / `leptos` / `yew`, semantic conditional/list/handler/children/spread/conditional-class rendering, SVG attr mapping, component props, dynamic attrs, sentinel/URL/raw-HTML security guardrails | `frameworks::HtmlTarget`, `html_parser`, `safety` | yes |
| [src/jsx_convert.rs](src/jsx_convert.rs) | 3330 | JSX/TSX extraction to shared `Node` tree, TS props extraction, semantic `useState`/`useEffect`/`useRef`/`useMemo`/`useCallback`/handler/list/conditional/dynamic-attr/`{children}`/spread/conditional-class mapping, expression placeholders, seeded mutation fuzz test | `frameworks::HtmlTarget`, `html_convert`, `html_parser` | yes |
| [src/sfc_convert.rs](src/sfc_convert.rs) | 2183 | Vue/Svelte/Astro SFC template extraction to shared `Node` tree, directive/expression placeholders, unified raw HTML sink (`v-html`/`{@html}`/`set:html`) guardrails, seeded mutation fuzz test | `frameworks::HtmlTarget`, `html_convert`, `html_parser` | yes |
| [src/json.rs](src/json.rs) | 423 | `escape`, `str_array`, `string_array`, bounded JSON `Value` parser/serializer for MCP + resume state (duplicate keys rejected, strict numbers, node cap) | *(leaf)* | yes |
| [src/porter/mod.rs](src/porter/mod.rs) | 1902 | `PortOptions`, `PortReport`, `AssetMapping`, `run_port` orchestrator, `write_planned_modules`, `write_guarded` (`StagedFile` atomic writes) | `frameworks`, `html_convert`, `jsx_convert`, `json`, `paths`, `safety`, `scanner`, `sfc_convert` | via `src/porter/tests.rs` |
| [src/porter/assets.rs](src/porter/assets.rs) | 346 | Asset reference extraction/resolution, stylesheet class heuristics, bounded `copy_asset_guarded` | `safety`, `scanner` | via `src/porter/tests.rs` |
| [src/porter/state.rs](src/porter/state.rs) | 968 | `--resume` `PORTING_STATE.json` loader/validator (shared JSON parser) & writer | `frameworks`, `json`, `paths`, `safety`, `scanner` | via `src/porter/tests.rs` |
| [src/porter/manifest.rs](src/porter/manifest.rs) | 183 | `PORTING_MANIFEST.json` builder | `frameworks`, `json`, `paths`, `scanner` | via `src/porter/tests.rs` |
| [src/porter/plan.rs](src/porter/plan.rs) | 284 | `PORTING_PLAN.md` builder | `frameworks`, `scanner` | via `src/porter/tests.rs` |
| [src/porter/routes.rs](src/porter/routes.rs) | 667 | File-based page-to-route extraction (Next.js, SvelteKit, Astro) and starter router stubs (`dioxus-router`, `leptos_router`, `yew-router`) | `safety`, `scanner` | yes |
| [src/porter/backend_routes.rs](src/porter/backend_routes.rs) | 1863 | Backend HTTP route extraction (Express, FastAPI, Flask, Go, Next.js API) and starter Axum 0.8 `src/routes.rs` router/handler stubs | `safety`, `scanner` | yes |
| [src/porter/tauri_ipc.rs](src/porter/tauri_ipc.rs) | 580 | Electron -> Tauri v2 IPC channel extraction (`ipcMain`/`ipcRenderer`) and starter `src/commands.rs` `#[tauri::command]` + `invoke_handler` stubs | `safety`, `scanner` | yes |
| [src/porter/gui_hints.rs](src/porter/gui_hints.rs) | 1712 | Native GUI layout & widget mapping hints for `egui`, `iced`, and `slint` from HTML/JSX/SFC, Qt (C++/PyQt/QML/UI XML), Python Tkinter, and Tcl/Tk sources (`src/ui_hints.rs` + `PORTING_PLAN.md` table) | `safety`, `scanner` | yes (incl. seeded-LCG fuzz test) |
| [src/porter/tests.rs](src/porter/tests.rs) | 1330 | Unit tests for porting, resume, CSS/asset pipeline, and state traversal guards | `porter::*`, `frameworks` | yes |
| [src/safety.rs](src/safety.rs) | 1657 | `SafetyLimits` (validated ranges), `SafetyError`, path normalization, traversal (both separators)/case-insensitive overlap/system-dir (any Windows drive, UNC, macOS `/private`)/symlink checks, `safe_join`, `ensure_no_symlink_components`, stepwise no-symlink directory creation, Rust string escaping, `is_ignored_dir`, `sanitize_ident` (reserved-name aware) | *(leaf)* | yes |
| [src/scanner.rs](src/scanner.rs) | 1929 | `ProjectScan` (incl. `other_files`/`excluded_files`/`warnings`/`workspace` accounting), `scan_project` / `scan_project_with_config` (read-only stack detection, file classification, and bounded monorepo workspace discovery for `package.json` & `pnpm-workspace.yaml`, `MAX_WORKSPACE_MEMBERS = 64`) | `config`, `json`, `paths`, `safety` | yes |
| [src/mcp.rs](src/mcp.rs) | 1577 | MCP stdio JSON-RPC server (`initialize`/`ping`/`tools/list`/`tools/call`/`prompts/list`/`prompts/get`), 10 tools, bounded lines, port write confirmation gate, `structuredContent` `schema_version: 1` guarantee | `config`, `doctor`, `frameworks`, `html_convert`, `json`, `jsx_convert`, `porter`, `safety`, `scanner`, `sfc_convert`, `update`, `verify` | yes |

## Change Impact

First-order only. Check outside referrers before renaming root docs or CLI flags.

| If you change | Hits | Does not hit |
|---|---|---|
| `src/json.rs` helpers | `frameworks.rs`, `scanner.rs`, `porter/` JSON output | `safety.rs`, `html_convert.rs`, CLI arg parsing |
| `src/safety.rs` (`SafetyLimits`, `SafetyError`, validators, escapers, `is_ignored_dir`) | `main.rs`, `scanner.rs`, `porter/`, `frameworks.rs`, `html_convert.rs`; re-verify [AGENTS.md](AGENTS.md#4-cli-contract--exit-codes) safety list | `json.rs` |
| `src/frameworks.rs` (`HtmlTarget`, `FrameworkInfo`, `FRAMEWORKS`) | `main.rs`, `html_convert.rs` (on `HtmlTarget` changes), `porter/`, `README.md` framework table | `scanner.rs`, `json.rs` |
| `src/html_convert.rs` (`convert_html`, `convert_nodes`) | `main.rs` (`convert-html`), `jsx_convert.rs`, `sfc_convert.rs`, `gui_ir.rs`, `porter/` (converted UI modules for `dioxus`/`leptos`/`yew`/`egui`/`iced`/`slint`) | `scanner.rs`, `tauri`/`axum` |
| `src/jsx_convert.rs` (`convert_jsx`, `extract_jsx_roots`) | `main.rs` (`convert-jsx`), `porter/` (converted JSX modules) | `scanner.rs`, `safety.rs` |
| `src/sfc_convert.rs` (`convert_sfc`, `SfcFormat`) | `main.rs` (`convert-sfc`), `porter/` (converted SFC modules), `scanner.rs` (`sfc_files`) | `safety.rs` |
| `src/tailwind.rs` (Tailwind v3/v4 detector, token extractor, `LoweringLossCollector`) | `gui_ir.rs`, `gui_emit.rs`, `porter/mod.rs`, `porter/manifest.rs`, `templates.rs`, `tests/porting_matrix.rs`, `tests/real_world_cases.rs` | `scanner.rs`, `axum`/`tauri` |
| `src/gui_ir.rs` (Two-Tier Native GUI IR, deterministic state/`onClick` lowering, HTML/JSX/SFC adapters, JSX sentinel stripping) | `gui_emit.rs`, `porter/mod.rs`, `tests/fixture_corpus.rs`, `tests/real_world_cases.rs` | `dioxus`/`leptos`/`yew`/`axum`/`tauri` |
| `src/gui_emit.rs` (`egui` / `eframe 0.31`, `iced 0.13`, & `slint 1.9` emitters) | `porter/mod.rs`, `templates.rs`, `verify.rs`, `tests/fixture_corpus.rs`, `tests/real_world_cases.rs` | `dioxus`/`leptos`/`yew`/`axum`/`tauri` |
| `src/completions.rs` / `src/doctor.rs` | `main.rs` (`completions` / `doctor` commands) | `porter/` scaffold output (doctor only dry-runs it) |
| `src/mcp.rs` / `src/json.rs` parser | `main.rs` (`mcp` command), MCP clients, `porter/` resume state | CLI commands, scaffold output |
| `src/config.rs` / `src/paths.rs` | `main.rs` + `mcp.rs` (config load/precedence), `scanner.rs` (exclude), `porter/` (asset targets), `safety.rs` (reserved names) | converters, frameworks |
| `src/scanner.rs` (`ProjectScan`, `scan_project`) | `main.rs` (`scan --json`), `porter/` (`PORTING_MANIFEST.json`, `PORTING_STATE.json`, `PORTING_PLAN.md`), stack matrix in [docs/TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md) | `frameworks.rs`, `html_convert.rs`, `safety.rs` |
| `src/porter/` (`PortOptions`, `PortReport`, `run_port`) | `main.rs` (`port`, `--resume`), generated `PORTING_MANIFEST.json` / `PORTING_STATE.json` / `PORTING_PLAN.md` | `scan`, `frameworks`, `convert-html` commands |
| `tests/porting_matrix.rs` | [docs/TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md) (regenerate the table and raw output) | `src/` |
| `skills/rustport/SKILL.md` or plugin manifests (`plugin.json`, `gemini-extension.json`, `opencode.json`, `.*-plugin/`) | Keep descriptions/versions aligned with `Cargo.toml` and routing aligned with [AGENTS.md](AGENTS.md); verify with [_tools/sync_check.py](_tools/sync_check.py) | `src/`, `tests/` |
| `AGENTS.md` or `README.md` path/name | [.github/workflows/release.yml](.github/workflows/release.yml) (Unix & Windows archive packaging steps), [README.md](README.md) | `src/`, `ci.yml` |
| `Cargo.toml` version or dependencies | [.github/workflows/release.yml](.github/workflows/release.yml) (fallback tag parsing), binary size/supply-chain invariant | → |

## Verification & Checks

- Local check: `cargo test && cargo build --release`
- Integration & instrumentation suites: [tests/fixture_corpus.rs](tests/fixture_corpus.rs) (8 hand-written project trees under `tests/fixtures/`: Vite React TS, Next.js, Vue, SvelteKit, Astro, static site, `express-api` -> Axum 0.8, and `electron-app` -> Tauri v2; scan stacks + full dry-run port accounting + balanced-syntax guardrail), [tests/porting_matrix.rs](tests/porting_matrix.rs) (12 supported stacks/languages, `--files-only` standalone `.rs` mode, HTML/JSX/SFC conversion for `dioxus`/`leptos`/`yew`, `PORTING_STATE.json`, and safety exit code `2` checks) [tests/real_world_cases.rs](tests/real_world_cases.rs) (E-Commerce TSX, SaaS XSS/security, Vue/Svelte/Astro SFCs, monorepo cross-OS portability, adversarial deep-nesting/Unicode stress, full `port` -> `resume` idempotency), and [tests/cli_instrumentation.rs](tests/cli_instrumentation.rs) (`--version`/`--help`, invalid usage/limits, JSON `schema_version` exact key-set snapshots (scan/port/doctor/frameworks, see [docs/JSON_SCHEMA.md](docs/JSON_SCHEMA.md)), stdin sanitization, symlink guards, bounded convert input, `doctor`, `completions`, malicious project-name escaping). Fixtures live under `target/` so macOS `/var/folders` does not trip the `/var` safety block. Recorded output: [docs/TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md).
- CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)): tests on Linux & Windows (all `--locked`, least-privilege permissions, SHA-pinned actions), macOS release cross-check on Linux (`x86_64-apple-darwin`, `aarch64-apple-darwin`), `cargo check --release` on Android arm64, CLI smoke test (`frameworks --json`, `scan --source . --json`, `port --dry-run --json`), and `python3 _tools/sync_check.py` on Linux.
- Inline unit tests: `src/main.rs` (`should_prompt_update_matrix`), `src/templates.rs`, and seeded-LCG mutation fuzz suites across 10 core surfaces (`html_parser`, `jsx_convert`, `sfc_convert`, `backend_routes`, `tauri_ipc`, `gui_hints`, `config`, `state`, `routes`, `paths`).

## Outside Consumers

*(Unlisted / to be confirmed by owner: any external scripts, repos, or scheduled jobs referencing `AGENTS.md` or `target/release/rustport`.)*
