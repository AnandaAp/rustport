---
name: rustport
description: >
  Scan a Web, Desktop, or Backend project, convert its HTML/JSX/SFC UI, and scaffold a guarded,
  resumable port into a Rust framework (dioxus, leptos, yew, egui, iced, slint, tauri, axum) with
  the agent-safe `rustport` CLI or its MCP server. Use when the user wants to port, migrate,
  rewrite, or convert a React, Next.js, Vite, Vue, Nuxt, Svelte, SvelteKit, Angular, Astro,
  Electron, Tauri, Node.js, Python, Go, C/C++, or C#/.NET app (or a plain HTML page) to Rust,
  or says "rustport".
---

# rustport -> agent-safe porting workflow

`rustport` is a std-only Rust CLI. It scans a source project read-only, then writes a new
Rust project (`Cargo.toml`, `src/main.rs`, converted UI modules, assets, manifest, plan) into a
separate output directory. It does not port business logic: that is the next step, done by you.

Contract and safety rules live in [AGENTS.md](../../AGENTS.md) (sections 2 and 4). Do not restate
them here; read them if a command exits with code `2`.

## 1. Get the binary

```bash
BIN=$(command -v rustport || echo ./target/release/rustport)
```

If `rustport` is not on `PATH`, download the archive for this OS from
[GitHub Releases](https://github.com/AnandaAp/rustport/releases/latest), check it against `SHA256SUMS.txt`, and put
`rustport` on `PATH`. Build from source only when changing rustport itself.

## 2. Port a project

```bash
$BIN frameworks --json                              # trade-offs per target
$BIN scan --source <SRC> --json                     # read-only; check detected_stacks and recommended_frameworks
$BIN port --source <SRC> --output <OUT> --framework <id> [--workspace | --no-workspace] --copy-assets --dry-run --json
$BIN port --source <SRC> --output <OUT> --framework <id> [--workspace | --no-workspace] --copy-assets --json
```

Follow the safety rules and exit-code contract in [AGENTS.md](../../AGENTS.md) sections 2 and 4.

## 3. After the scaffold

1. Read `<OUT>/PORTING_MANIFEST.json` (`code_files_pending_port`, `html_files`, `jsx_files`,
   `sfc_files`, `css_files`, `asset_files`), `<OUT>/PORTING_STATE.json` (modules actually written, pre-existing modules, `module_sources`, `styles` mapping, pending/skipped files with reasons); check `truncated` and `skipped_with_reason` in the port JSON,
   and `<OUT>/PORTING_PLAN.md`.
2. Port logic, state, routing, and API calls module by module.
3. Run `cargo check` and `cargo test` inside `<OUT>` and fix what breaks.

Web targets (`dioxus`, `leptos`, `yew`) and native GUI targets (`egui` / `eframe 0.31`, `iced` / `0.13`, `slint` / `1.9`) get HTML/JSX/SFC converted automatically (`src/converted/*.rs` with interactive state/`onClick` lowering for `egui`/`iced`; `ui/converted/*.slint` + `build.rs` + `ui/app.slint` for `slint`; plus pure-`std` Tailwind v3/v4 wiring or native lowering + `lowering_losses` in `PORTING_MANIFEST.json` and diagnostic `src/ui_hints.rs`). For one file:
`$BIN convert-html --input page.html --target <dioxus|leptos|yew|egui|iced|slint> [--component Page] [--mode <component|snippet>] [--interactive]`,
`$BIN convert-jsx --input App.tsx --target dioxus --component App`, or
`$BIN convert-sfc --input App.vue --target dioxus --component App` (directives/expressions become placeholders; stdin needs `--format <vue|svelte|astro>`).
Check read-only progress, `hook_todo_count`, `slint_callback_todo_count` (when `> 0`), and next batch suggestions with `$BIN status --output <OUT> [--limit N] --json`.
Audit an output directory for drift, orphaned files, `hook_todo_count`, `slint_callback_todo_count` (when `> 0`), and remaining `{{rustport: ...}}` placeholders with `$BIN verify --output <OUT> [--limit N] [--strict] [--json]` (`--strict` exits `1` on drift; MCP `verify` returns `passed: false` with `isError: false`).
To port selectively in small batches, pass repeatable `--only <GLOB>` or `--file <PATH>` (non-matching UI files are recorded as `filtered_by_only`).
To continue a previous port without touching converted modules, re-run `port` with `--resume` and check `already_done`/`retried`/`newly_converted` in the JSON.
Self-check with `$BIN doctor --json`; shell completions via `$BIN completions <bash|zsh|fish|powershell>`; configure optional MCP snippets and/or `SKILL.md` plugin files non-destructively via `$BIN setup [-a|--agent <ID|all>]... [-g|--global] [--mcp] [--plugin] [--skip-mcp] [--skip-plugin] [--copy|--symlink] [--refresh [--update-local-plugins]] [--all] [-l|--list] [-y|--yes] [--dry-run] [--force] [--no-prompt] [--json]` (8 harnesses incl. Hermes Agent, with read-only native MCP/plugin bundle detection; `--update-local-plugins` requires `--refresh` and atomically refreshes only eligible unmanaged global Antigravity bundles with fail-closed `marketplace_managed`/`remote_sync_managed`/`git_checkout`/`symlink_or_reparse_point`/`write_locked` gates; default project scope; suppress first-run TTY onboarding with `--no-prompt`, `CI=true`, or `RUSTPORT_NO_ONBOARD=1`).
MCP clients can run `$BIN mcp` (stdio JSON-RPC) for native `scan`/`frameworks`/`doctor`/`convert_html` (accepts `mode`, `interactive`, `known_classes` up to `1024` entries and returns `{schema_version, framework, mode, code, warnings}`)/`convert_jsx`/`convert_sfc`/`port`/`status`/`verify`/`update` tools plus `prompts/list` & `prompts/get` (`port-project`, `continue-port`); MCP `port` is dry-run by default and writes only with `dry_run: false` plus `confirm: true`.
For standalone `.rs` file(s) from a folder (no `Cargo.toml`, `assets/`, manifest, state, or plan):
`$BIN port --source <SRC> --output <OUT> --framework <id> --files-only --json` (cannot combine with `--copy-assets`, `--resume`, or `--workspace`). Pass `--workspace` (or `workspace: true` in MCP `port`) to scaffold a multi-crate Cargo workspace for detected monorepos (default stays single-crate; `--workspace` and `--no-workspace` are mutually exclusive).

Optional `rustport.toml` (v1 or v2 with `config_version = 2`, target-crate `edition = "2021"|"2024"`, `[workspace]`, `[workspace.members."<rel_path>"]`, and `[mappings.components]` / `[mappings.attributes]` / `[mappings.gui_tags]` capped at `256` entries) in the source root or cwd sets defaults; CLI flags override it, `--no-config` disables it, unknown keys warn in the output, and excluded files are reported (`excluded_files`), never silently dropped.

## 4. Self-awareness & evolution

Whenever you change **architecture, modules, CLI flags/exit codes, safety rules, frameworks, or
release versions**, update the matching docs/manifests in the same change before finishing:

1. Module added/removed/changed → update [CONTEXT.md](../../CONTEXT.md) (`Modules` & `Change Impact`).
2. Framework, CLI flag, safety rule, or core rule changed → update [AGENTS.md](../../AGENTS.md) and [README.md](../../README.md).
3. `Cargo.toml` version bumped → sync `"version"` in `Cargo.lock`, `plugin.json`, `gemini-extension.json`, `server.json` (top-level and `packages[0].version`), `.claude-plugin/plugin.json`, `.codex-plugin/plugin.json`, and `.muse-plugin/plugin.json`, plus literal version strings in `README.md` and `docs/TEST_EVIDENCE.md` (help text reads the Cargo version via a const).
4. Porting workflow or agent contract changed → update this `SKILL.md` (keep facts pointed at `AGENTS.md`, never copied).
5. Run `python3 _tools/sync_check.py` (also enforced in CI). If it fails, fix the drift before committing.

## Checking for Updates (`/update`)

Use the `/update` slash command (or call the `update` MCP tool / `rustport update --json`) to inspect `current_version` and `releases_api_url`, fetch the latest release JSON, and pipe it into `rustport update --release-json - --json` (use `curl.exe` on Windows PowerShell). When `update_available` is `true`, explicitly ask the user to confirm whether to update (Yes / No) before running `cargo install rustport --locked --force` (or downloading a prebuilt archive with `SHA256SUMS.txt` verification), running `rustport setup --refresh` to update installed plugin/MCP files — and if an unblocked `external_outdated` local unmanaged Antigravity bundle is reported, asking before running `rustport setup --refresh --update-local-plugins` (interactive TTY `rustport update` runs the live check, safe `cargo` auto-upgrade, `setup --refresh`, and a `--dry-run --json` probe + `[y/N]` prompt unless `--no-prompt`), and verifying `rustport --version`.
