---
name: rustport
description: >
  Scan a Web or Desktop project and scaffold it into a Rust framework (dioxus, leptos, yew,
  egui, iced, slint, tauri, axum) with the agent-safe `rustport` CLI. Use when the user wants to
  port, migrate, rewrite, or convert a React, Next.js, Vue, Svelte, Electron, Node.js, Python,
  Go, C/C++, or C#/.NET app (or a plain HTML page) to Rust, or says "rustport".
---

# rustport — agent-safe porting workflow

`rustport` is a std-only Rust CLI. It scans a source project read-only, then writes a new
Rust project (Cargo.toml, `src/main.rs`, converted UI modules, assets, manifest, plan) into a
separate output directory. It does not port business logic: that is the next step, done by you.

Contract and safety rules live in [AGENTS.md](../../AGENTS.md) (sections 2 and 4). Do not restate
them here; read them if a command exits with code `2`.

## 1. Get the binary (do not clone the repo)

```bash
BIN=$(command -v rustport || echo ./target/release/rustport)
```

If `rustport` is not on `PATH`, download the archive for this OS from
https://github.com/AnandaAp/rustport/releases/latest, check it against `SHA256SUMS.txt`, and put
`rustport` on `PATH`. Build from source only when changing rustport itself.

## 2. Port a project

```bash
$BIN frameworks --json                              # trade-offs per target
$BIN scan --source <SRC> --json                     # read-only; check detected_stacks and recommended_frameworks
$BIN port --source <SRC> --output <OUT> --framework <id> --copy-assets --dry-run --json
$BIN port --source <SRC> --output <OUT> --framework <id> --copy-assets --json
```

Rules that matter every time:

1. Always run the `--dry-run --json` step first and read `written_files` and `skipped_files`.
2. Always pass `--framework <id>`. Without it the CLI prompts, and non-interactive stdin exits `2`.
3. Never pass `--force` unless the user asked to overwrite existing files in `<OUT>`.
4. `<OUT>` must be outside `<SRC>` and must not contain `..`. Never point it at a system directory.
5. Exit `0` means go on, `1` is an I/O error (stop and report), `2` is a usage or safety block
   (fix the arguments; do not retry blindly or look for a bypass).

## 3. After the scaffold

1. Read `<OUT>/PORTING_MANIFEST.json` (`code_files_pending_port`, `html_files`, `css_files`,
   `asset_files`) and `<OUT>/PORTING_PLAN.md`.
2. Port logic, state, routing, and API calls module by module.
3. Run `cargo check` and `cargo test` inside `<OUT>` and fix what breaks.

Only `dioxus`, `leptos`, and `yew` get HTML converted automatically. For one HTML file:
`$BIN convert-html --input page.html --target dioxus --component Page`.
For standalone `.rs` file(s) from a folder (no `Cargo.toml`, `assets/`, manifest, or plan):
`$BIN port --source <SRC> --output <OUT> --framework <id> --files-only --json` (cannot combine with `--copy-assets`).

## 4. Self-awareness & evolution

Whenever you change **architecture, modules, CLI flags/exit codes, safety rules, frameworks, or
release versions**, update the matching docs/manifests in the same change before finishing:

1. Module added/removed/changed → update [CONTEXT.md](../../CONTEXT.md) (`Modules` & `Change Impact`).
2. Framework, CLI flag, safety rule, or core rule changed → update [AGENTS.md](../../AGENTS.md) and [README.md](../../README.md).
3. `Cargo.toml` version bumped → sync `"version"` in `plugin.json`, `gemini-extension.json`, `.claude-plugin/plugin.json`, `.codex-plugin/plugin.json`.
4. Porting workflow or agent contract changed → update this `SKILL.md` (keep facts pointed at `AGENTS.md`, never copied).
5. Run `python3 _tools/sync_check.py` (also enforced in CI). If it fails, fix the drift before committing.
