# rustport Roadmap (`v0.2.x` -> `v0.4.x`)

Current baseline: **`v0.3.1`** (unified Two-Tier Native GUI lowering for `egui`/`iced`, pure-`std` Tailwind v3/v4 compiler & config hooks, bounded React hooks + `hook_todo_count`, MCP 32 KiB output cap, Leptos 0.7 signal `.get()`/`vec![...]` lowering, two medium-scale real-world examples, full `@egm` Goldfish hardening, and `280` passing tests; zero external dependencies, `std`-only CLI + MCP server).

This roadmap defines the planned release sequence for `rustport` so human contributors and AI coding agents share the same scope, priorities, and invariants.

## Standing Invariants (Apply to Every Release)

Every PR and release in `v0.2.x` and `v0.3.x` must preserve these non-negotiable rules:

* **Zero external dependencies:** `Cargo.lock` contains only `rustport` itself (`std`-only).
* **No `unsafe` and no shell-outs:** Never introduce `unsafe` blocks or shell invocations (`sh -c`/`cmd /C`). `std::process::Command` is strictly isolated to `src/update.rs` with an explicit allowlist (`curl`, `cargo`, newly installed `rustport` binary) enforced by `_tools/sync_check.py`.
* **Agent-safe by default:** `--source` stays strictly read-only, existing files are never overwritten without `--force`, MCP `port` defaults to `dry_run: true` and requires `confirm: true` to write, symlinks are never followed, and non-TTY stdin never hangs.
* **Portability & MSRV:** Keep MSRV `1.70`, cross-platform path safety (Windows/macOS/Linux/Android), and `--locked` builds.
* **Release hygiene:** Every version bump must pass `cargo test --locked`, `cargo build --release --locked`, and `python3 _tools/sync_check.py` (keeping `Cargo.toml`, `Cargo.lock`, `server.json`, `plugin.json`, `gemini-extension.json`, `.claude-plugin/plugin.json`, `.codex-plugin/plugin.json`, `.muse-plugin/plugin.json`, `CHANGELOG.md`, and `README.md` in sync).

## Release Cadence Overview

Feature work in `0.2.x` spans **`0.2.0` through `0.2.3`**, followed by **`0.2.4` and `0.2.5`** dedicated to stabilization, edge-case fixes, and final polish before moving to **`0.3.x`**.

| Version | Theme | Primary Deliverables |
| --- | --- | --- |
| **`v0.2.0`** | Foundation & JSX Depth | Modularize `src/porter`, English parity in `src/frameworks.rs`, props extraction, dynamic/boolean attrs, output syntax check tests |
| **`v0.2.1`** | SFC Parity, Styling & Routing | Vue/Svelte parity in `src/sfc_convert.rs`, CSS/Tailwind wiring, file-based page-to-route wiring |
| **`v0.2.2`** | Human CLI UI/UX & Agent/MCP UX | `status` command/tool, selective `--only`, MCP `prompts`, adaptive ANSI colors, dry-run tree, actionable errors |
| **`v0.2.3`** | Backend & Hybrid Expansion | `axum` route stub extractor, Electron -> `tauri` IPC stub, enhanced interactive CLI wizard |
| **`v0.2.4`** | Stabilization & Edge Cases | Real-world parser/converter bugfixes, regression & fuzz tests, cross-OS verification, `TEST_EVIDENCE.md` refresh |
| **`v0.2.5`** | Agent Onboarding, Setup & `0.2.x` Freeze | First-run TTY onboarding, project-first `rustport setup` (`--copy`/`--symlink` canonical store, 7 harnesses), full schema/doc/manifest sync, `0.3.0` stability notes |
| **`v0.3.0`** | Native GUI Hints, Verify & Auto-Update | Native GUI (`egui`/`iced`/`slint`) hints (`src/ui_hints.rs`), `verify` CLI/MCP drift loop, `setup --refresh`, safe interactive `update` |
| **`v0.3.1`-`v0.3.4`** | Unified UI Lowering, Monorepos & Reports | Unified UI & Tailwind lowering (`egui`/`iced` native GUI modules, web Tailwind v3/v4 wiring, bounded React hooks, MCP 32 KiB cap), native GUI interactive state/`onClick` lowering + `slint` + monorepo workspaces (`v0.3.2`), custom mapping rules (`v0.3.3`), static HTML reports (`v0.3.4`) |
| **`v0.4.x`** | Rust 2024 Edition & MSRV `1.85+` | Migrate `rustport` and default generated scaffolds from Rust `edition = "2021"` (MSRV `1.70`) to `edition = "2024"` (MSRV `1.85+`), plus scheduled `v0.3.x` deprecation cleanup |

## `v0.2.x` Detailed Milestones

### `v0.2.0` — Foundation & JSX Converter Depth

Focus: clean internal module boundaries first, then raise JSX/TSX conversion quality so generated components are much closer to compiling out of the box.

* **Internal modularization (`src/porter/`):** Split `src/porter.rs` into focused internal submodules (`mod.rs`, `state.rs`, `assets.rs`, `manifest.rs`, `plan.rs`) without breaking public exports (`PortOptions`, `PortReport`, `run_port`).
* **Consistency & doc sync:** Standardize `src/frameworks.rs` descriptions, pros, cons, and `best_for` to English so CLI and `frameworks --json` match the rest of the docs; update `docs/SECURITY_AUDIT.md` and `CONTEXT.md` to reflect `v0.1.5` hardening and the new module layout.
* **Component props extraction (`src/jsx_convert.rs`):** Extract destructured React/TSX props and simple TypeScript types (`string`, `boolean`, `number`) into Rust component signatures (`#[component]` parameters for Dioxus/Leptos, `#[derive(Properties)]` structs for Yew).
* **Dynamic & boolean attributes (`src/jsx_convert.rs`, `src/html_convert.rs`):** Map `checked={done}`, `disabled={...}`, ternary `className={cond ? "a" : "b"}`, and simple template literals directly to idiomatic Rust expressions instead of `"{{rustport: ...}}"` placeholders.
* **Output syntax guardrail:** Add corpus tests verifying balanced braces/quotes and structural validity on converted outputs across `tests/fixtures/`.

### `v0.2.1` — SFC Parity, Styling & Page Routing

Focus: bring Vue and Svelte conversion up to par with JSX and wire stylesheets and file-based routes into generated scaffolds.

* **SFC semantic parity (`src/sfc_convert.rs`):** Expand Vue `<script setup>` (`ref`, `computed`, `v-if`, `v-for`, `@click`, `:class`) and Svelte (`$state`, `$derived`, `{#if}`, `{#each}`, `on:click`) mapping to match JSX depth.
* **CSS & Tailwind wiring (`src/porter/`, `src/templates.rs`):** Automatically connect detected global stylesheets and Tailwind entry files into generated `main.rs` / `index.html` scaffolds.
* **File-based page-to-route wiring:** Map Next.js (`app/**/page.tsx`), SvelteKit (`src/routes/**`), and Astro (`src/pages/**`) hierarchies into a route table in `PORTING_PLAN.md` and starter router stubs (`dioxus-router`, `leptos_router`, `yew-router`).

### `v0.2.2` — Human CLI UI/UX & Agent/MCP Workflow

Focus: upgrade both interactive terminal ergonomics for humans and iterative, low-token workflows for coding agents.

* **`status` command & MCP tool (`src/main.rs`, `src/mcp.rs`, `src/porter/state.rs`):** Safely read `PORTING_STATE.json` (via `open_file_nofollow` and the shared JSON parser) to summarize progress (`converted`, `pending`, `skipped_with_reason`) and suggest the next batch of files to port.
* **Selective porting (`--only <glob>` / `--file <path>`):** Support scoped incremental porting in CLI and MCP using the existing DP `glob_match` engine in `src/config.rs` (ReDoS-safe, zero new dependencies).
* **MCP prompts (`src/mcp.rs`):** Implement `prompts/list` and `prompts/get` with built-in agent workflows (`port-project`, `continue-port`) that reinforce dry-run-first execution.
* **Adaptive CLI UI/UX (`std`-only):**
  * ANSI status highlighting (`ok`, `warn`/`skipped`, `safety/error`) that respects `IsTerminal` and `NO_COLOR` and automatically disables on pipes or `--json`.
  * Grouped tree output for `port --dry-run` and `scan`.
  * Actionable one-line fix hints on exit code `2` safety/usage errors.
  * Lightweight non-blocking progress counter on `stderr` for large repos (TTY only).

### `v0.2.3` — Backend & Hybrid Expansion

Focus: deliver real code extraction for backend and hybrid desktop targets beyond the 3 web UI frameworks.

* **`axum` route & endpoint extractor:** Detect common backend route patterns (Express `app.get/post`, FastAPI `@app.get/post`, Flask `@app.route`, Go `HandleFunc`/`r.GET`, Next.js `route.ts`) and scaffold a starter `axum::Router` + handler stubs in `src/routes.rs`.
* **Electron -> `tauri` IPC stub extractor:** Detect `ipcMain.handle` / `ipcRenderer.invoke` patterns and generate `#[tauri::command]` stubs registered in `invoke_handler!`.
* **Interactive CLI wizard:** Extend `prompt_interactive()` to confirm `copy_assets` and offer a dry-run preview on interactive terminals while keeping strict fail-fast exit `2` on non-TTY stdin.

### `v0.2.4` — Stabilization & Edge-Case Fixes

Focus: harden everything shipped in `0.2.0`–`0.2.3` without adding new surface area.

* Fix JSX, SFC, route-extractor, and path edge cases surfaced by real-world repositories.
* Expand `tests/fixtures/` regression coverage and seeded mutation/fuzz tests for `--only`, `status`, and route/IPC extractors.
* Re-verify cross-OS behavior (Linux, Windows, macOS, Android) and refresh `docs/TEST_EVIDENCE.md`.

### `v0.2.5` — Agent Onboarding, Setup & `0.2.x` Freeze *(Shipped)*

Focus: zero-npm agent onboarding ergonomics and a clean handoff to `0.3.x`.

* Shipped pure-`cargo` first-run interactive TTY onboarding and `rustport setup` (project-first scope, `-g`/`--global`, independent `--mcp`/`--plugin`, `--copy` vs canonical `--symlink` store `.agents/skills/rustport` with Windows `1314` copy fallback, 7 harnesses, `CI`/`RUSTPORT_NO_ONBOARD` env guards, and shell completions).
* Hardened setup filesystem safety (symlink-safe ancestor walks, atomic staged writes, Windows NTFS reparse-point/junction guards, full MCP + Copy + Symlink pre-validation atomicity, and shared `sanitize_terminal_echo`).
* Locked and synchronized `docs/JSON_SCHEMA.md`, `AGENTS.md`, `README.md`, `llms.txt`, `CONTEXT.md`, `docs/SECURITY_AUDIT.md`, `docs/TEST_EVIDENCE.md`, and all 11 plugin manifests (`_tools/sync_check.py`), plus `v0.3.0` stability notes in `src/lib.rs`.

## `v0.3.x` Direction — Next-Gen Porting & Ecosystem

* **`v0.3.0` — Native GUI Intelligence, Verification Loop & Self-Update Ergonomics *(Implemented in `v0.3.0`)*:**
  * Layout and widget mapping hints for `egui`, `iced`, and `slint` from HTML/JSX/Qt/Tk sources.
  * `verify` CLI command and MCP tool to audit an output directory against `PORTING_STATE.json` and `PORTING_MANIFEST.json` (detecting drift, orphaned files, and remaining `{{rustport: ...}}` placeholders).
  * **`rustport setup --refresh` (post-upgrade plugin & MCP sync):** Scan only already-installed `SKILL.md` locations (canonical `.agents/skills/rustport/SKILL.md` and/or per-agent copies) and existing standalone MCP snippet files across project/global scope, diff against the binary's embedded templates, and update only outdated installations without creating directories for unused harnesses (preserving symlink/reparse guards and `--dry-run`).
  * **Safe interactive auto-update (`rustport update`) with automatic plugin & MCP refresh:** Optional 2-phase human-TTY upgrade flow with `std::process::Command` strictly isolated to `src/update.rs` (enforced by CI/`sync_check`, zero shell `sh -c`/`cmd /C`, and MCP `update` strictly offline/read-only): Phase 1 runs `curl` against hardcoded HTTPS release URLs (`--proto =https --tlsv1.2 -fsSL --max-time 10 --max-filesize 262144`) parsed through `parse_release_json`; Phase 2 prompts `[y/N]` (default `N`), runs `cargo install rustport --version <verified_semver> --locked` for Cargo installs (with Windows rename-before-install `rustport.exe.old` + rollback handling for running-executable locks), and **automatically invokes the newly installed `rustport setup --refresh`** immediately after upgrade so installed agent plugins (`SKILL.md`) and standalone MCP snippets stay in sync with zero manual steps.
* **`v0.3.1` — Unified UI & Tailwind Lowering (`egui` + `iced`, Web Tailwind v3/v4, Bounded Hooks, MCP 32 KiB Cap) *(Implemented in `v0.3.1`)*:**
  * **Closed Two-Tier Native GUI IR & Emitters (`src/gui_ir.rs`, `src/gui_emit.rs`):** Lower HTML, JSX/TSX, and Vue/Svelte/Astro SFCs (with Tailwind palette, alpha, spacing, layout, interactive/dark variants, and responsive breakpoints) into idiomatic `egui` (`eframe = "0.31"`) and `iced` (`iced = "0.13"`) modules under `src/converted/*.rs` wired into `src/main.rs`, keeping `src/ui_hints.rs` diagnostic-only and recording deduplicated `LoweringLoss` diagnostics in `PORTING_MANIFEST.json`.
  * **Web Tailwind v3/v4 config-only wiring (`src/tailwind.rs`, `src/templates.rs`):** Preserve raw Tailwind utility classes on `dioxus`/`leptos`/`yew` targets while generating config-only `tailwind.config.js`, `@source "./src/**/*.rs";`, `Dioxus.toml`, `Trunk.toml`, and `[package.metadata.leptos]` hooks (zero subprocesses).
  * **Bounded React hooks & MCP 32 KiB cap (`src/jsx_convert.rs`, `src/mcp.rs`):** Lower `useEffect` (`[]`, omitted, `[a, b]`, top-level cleanup) and `useMemo`/`useCallback`/`useContext` into tagged `TODO(rustport): hook` stubs with additive `hook_todo_count` in `status`/`verify`, and enforce a deterministic `32 KiB` cumulative byte cap with `truncated_files_count` in MCP `structuredContent`.
* **`v0.3.2` — Native GUI Interactive Lowering, Slint Emission, Monorepo Workspaces & `rustport.toml` v2:**
  * **Native GUI state & simple `onClick` lowering (`src/gui_ir.rs`, `src/gui_emit.rs`):** Map simple React `useState` / Vue `ref` declarations into typed fields on generated `egui` `*State` and `iced` structs, and lower deterministic literal/toggle `onClick` setters (e.g., `() => setView("dashboard")` -> `self.view = "dashboard".to_string()`, `() => setDarkMode(!darkMode)` -> `self.dark_mode = !self.dark_mode`) directly into runnable Rust updates, while preserving complex business/API/Context handlers (e.g., `handleRollback`) as explicit `// TODO(rustport):` markers.
  * **Cleaner Native GUI widget & asset emission (`src/gui_emit.rs`):** Omit redundant `if response.clicked() { // TODO(rustport): onclick: button clicked }` blocks on `disabled` buttons without custom click handlers, and emit `egui_extras` / `TextureHandle` texture-loader hints for `<img>` elements instead of bare text-only placeholders.
  * **Slint native GUI emitter:** Extend the Two-Tier GUI IR emitter to generate `.slint` / Rust bindings alongside `egui` and `iced`.
  * **Monorepo & multi-crate workspaces:** Detect `pnpm-workspace`, Turborepo, Nx, and Yarn workspaces and scaffold multi-crate Cargo workspaces (`crates/web`, `crates/api`, `crates/shared`), plus `rustport.toml` v2 workspace config (including optional target `edition = "2021" | "2024"` for generated scaffolds while keeping `2021` as the compatible default).
* **`v0.3.3` — Custom Mapping Rules:**
  * User-defined component, attribute, and import mappings in `rustport.toml` for internal design systems without forking `rustport`.
* **`v0.3.4` — Rich Static Migration Reports:**
  * Single-file, zero-JS HTML migration report generated from `PORTING_MANIFEST.json` for team review.

## `v0.4.x` Direction — Rust 2024 Edition & Modernization

* **`v0.4.0` — Rust `edition = "2024"` & MSRV `1.85+` Migration:**
  * **Crate edition & MSRV bump (`Cargo.toml`):** Migrate `rustport` itself from `edition = "2021"` (MSRV `1.70`) to `edition = "2024"` (MSRV `1.85+`), adopting Rust 2024 ergonomics while preserving zero external dependencies (`std`-only) and zero `unsafe`.
  * **Default scaffold edition (`src/templates.rs`):** Switch default generated `Cargo.toml` scaffolds for all 8 frameworks to `edition = "2024"` (keeping `edition = "2021"` selectable via `rustport.toml` for older toolchains).
  * **Deprecation cleanup:** Remove flags or config keys formally deprecated during `v0.3.x` after their full minor-release grace period.

## Deprecation & Compatibility Policy (`v0.3.x`)

`v0.3.0` is **100% additive** over `v0.2.5`: no CLI flags, MCP tools, or `schema_version: 1` JSON fields are removed or broken. For all `v0.3.x` releases and future transitions, `rustport` follows these rules:

* **Grace period:** Any deprecated CLI flag, config key, or MCP parameter remains functional for **at least one full minor release** (e.g., deprecated in `v0.3.x`, earliest removal in `v0.4.0`), and is called out in `CHANGELOG.md` and `docs/ROADMAP.md`.
* **Agent-safe deprecation notices:** Runtime deprecation warnings are emitted exclusively to `stderr` (never `stdout`), so `--json` pipelines and MCP stdio JSON-RPC streams are never corrupted.
* **JSON schema contract:** Within `schema_version: 1`, fields are only added — never removed, renamed, or retyped. Any breaking change to CLI JSON, `PORTING_MANIFEST.json`, `PORTING_STATE.json`, or MCP `structuredContent` bumps `schema_version` to `2`.
* **Compatibility flags & config migration:**
  * `setup --no-prompt` and the `/update` plugin command alias remain supported across `v0.3.x` with zero breaking behavior.
  * When `rustport.toml` v2 custom mapping rules land in `v0.3.2`, all existing `v1` keys (`framework`, `copy_assets`, `max_files`, `exclude`) stay backward-compatible; any superseded key will trigger a non-fatal warning rather than a hard failure during `v0.3.x`.

## Working With This Roadmap (For AI Agents)

1. Implement **one milestone (or one logical slice) per branch/PR** against `main`.
2. Do not bump `Cargo.toml` or manifest versions on feature PRs; reserve version bumps for dedicated `release: v0.3.x` commits after PRs merge.
3. Whenever a milestone adds a new `src/` module, CLI command, MCP tool, or JSON field, update `CONTEXT.md`, `AGENTS.md`, `docs/JSON_SCHEMA.md`, and `tests/cli_instrumentation.rs` in the same PR and verify with `python3 _tools/sync_check.py`.
