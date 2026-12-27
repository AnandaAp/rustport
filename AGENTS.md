# AGENTS.md → `rustport` Agent Entry & Operating Guide

Pure-Rust, zero-dependency CLI + MCP server for scanning Web, Desktop & Backend projects (React, Next.js, Vite, Vue, Nuxt, Svelte, SvelteKit, Angular, Astro, Electron, Tauri, Node.js, Python, Go, C/C++, C#/.NET, static HTML), converting HTML/JSX/SFC UI, and scaffolding guarded, resumable ports into 8 Rust UI/backend frameworks (`dioxus`, `leptos`, `yew`, `egui`, `iced`, `slint`, `tauri`, `axum`).

## 1. Where things live (Repo Routing)

| Path | Role |
|---|---|
| [CONTEXT.md](CONTEXT.md) | Repo map: module graph, CLI flow, change-impact (`Hits` / `Does not hit`), test gaps |
| [README.md](README.md) | Human overview, usage examples, and supported frameworks |
| [Cargo.toml](Cargo.toml) | Zero-dependency package manifest and release profile |
| `src/` | All Rust source modules (`lib.rs`, `main.rs`, `src/porter/` submodules, and core modules); see [CONTEXT.md](CONTEXT.md#modules) |
| `tests/` | [porting_matrix.rs](tests/porting_matrix.rs) (12-stack matrix), [cli_instrumentation.rs](tests/cli_instrumentation.rs) (CLI flags, schema, symlink/injection guards), [fixture_corpus.rs](tests/fixture_corpus.rs) (8 hand-written project trees under `tests/fixtures/`), and [real_world_cases.rs](tests/real_world_cases.rs) (E2E & adversarial regression suites) |
| `docs/` | [TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md): recorded test matrix and raw `cargo test` output (linked from `README.md`); [JSON_SCHEMA.md](docs/JSON_SCHEMA.md): stable `schema_version: 1` JSON fields/types/exit codes; [SECURITY_AUDIT.md](docs/SECURITY_AUDIT.md): `v0.1.2`-`v0.3.4` security audits, hardening & residual risks; [ROADMAP.md](docs/ROADMAP.md): `v0.2.x` -> `v0.4.x` release plan & invariants |
| `examples/` | Committed `source/` + `ported/` scaffolds and visual previews for all 8 target frameworks (see [examples/README.md](examples/README.md); excluded from crates.io) |
| `SECURITY.md` | Vulnerability reporting policy |
| `skills/` | [skills/rustport/SKILL.md](skills/rustport/SKILL.md): reusable agent skill for running `rustport` |
| `_tools/` | [sync_check.py](_tools/sync_check.py): zero-dependency drift check for manifests (incl. `server.json`), `src/`, frameworks, `AGENTS.md`, and `std::process::Command` isolation |
| Plugin manifests | `server.json` (MCP Registry), `plugin.json` (AGY), `gemini-extension.json` (Gemini), `opencode.json` (OpenCode), `.claude-plugin/`, `.muse-plugin/`, `.codex-plugin/`, `.agents/plugins/`, `.grok-plugin/`, `.kimi-plugin/`, `.cursor/rules/`, `.windsurf/rules/`, `.github/copilot-instructions.md` (all route back to `AGENTS.md`) |
| `.github/workflows/` | `ci.yml` (5-platform checks) and `release.yml` (8-target release archives) |

### Task Routing

| If you are... | Open | Then verify |
|---|---|---|
| running `rustport` on a user project | Section 2 & 3 below | Dry-run with `--dry-run --json` before writing |
| changing a CLI command, flag, or exit code | [CONTEXT.md](CONTEXT.md#cli-flow) & [src/main.rs](src/main.rs) | `cargo test && cargo build --release` |
| modifying safety guardrails or path checks | [CONTEXT.md](CONTEXT.md#change-impact) & [src/safety.rs](src/safety.rs) | `cargo test safety` |
| adding or editing a target framework | [CONTEXT.md](CONTEXT.md#change-impact) & [src/frameworks.rs](src/frameworks.rs) | `cargo test frameworks` |
| changing HTML/JSX/SFC → Rust UI conversion | [CONTEXT.md](CONTEXT.md#change-impact), [src/html_convert.rs](src/html_convert.rs), [src/jsx_convert.rs](src/jsx_convert.rs) & [src/sfc_convert.rs](src/sfc_convert.rs) | `cargo test html_convert && cargo test jsx_convert && cargo test sfc_convert` |
| changing project detection / ignore rules | [CONTEXT.md](CONTEXT.md#change-impact) & [src/scanner.rs](src/scanner.rs) | `cargo test scanner` |
| changing scaffold output, manifest, or plan | [CONTEXT.md](CONTEXT.md#change-impact) & [src/porter/mod.rs](src/porter/mod.rs) | `cargo test && cargo build --release` |
| planning or picking up a milestone from the roadmap | [docs/ROADMAP.md](docs/ROADMAP.md) & [CONTEXT.md](CONTEXT.md) | `cargo test --locked && python3 _tools/sync_check.py` |
| adding or changing a supported language/stack or test fixture | [tests/porting_matrix.rs](tests/porting_matrix.rs) & [docs/TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md) | `cargo test --test porting_matrix`, then update the table in `docs/TEST_EVIDENCE.md` and `README.md` |
| updating agent plugin manifests or skill instructions | [skills/rustport/SKILL.md](skills/rustport/SKILL.md) & root/hidden plugin JSONs | `python3 _tools/sync_check.py` |
| moving/renaming root docs (`README.md`, `AGENTS.md`) | [.github/workflows/release.yml](.github/workflows/release.yml#L193) (Unix) & [#L214](.github/workflows/release.yml#L214) (Windows) | Update both `release.yml` and `README.md` |

## 2. Core Principles (Non-Negotiable)

1. **Pure Rust, zero external dependencies:** keep `Cargo.toml` std-only unless explicitly approved by the repo owner.
2. **Never mutate `--source`:** treat every input project directory as strictly read-only.
3. **Always dry-run before writing:** execute `rustport port` with `--dry-run --json` first and inspect `written_files`, `skipped_files`, `skipped_with_reason`, and `truncated`.
4. **Never pass `--force` without explicit user intent:** existing files in `--output` must be preserved by default.
5. **Never run interactive commands without `--framework`:** non-interactive stdin fails fast with exit code `2`.
6. **Respect branch protection:** do not push directly to `main`; use a feature branch and PR unless authorized.
7. **Keep `AGENTS.md` at repo root:** `release.yml` bundles it into release archives and `README.md` links to it.
8. **Keep subprocesses strictly isolated:** Never introduce `unsafe` or shell invocations (`sh -c`/`cmd /C`). `std::process::Command` is permitted only in `src/update.rs` with an explicit binary allowlist enforced by `_tools/sync_check.py`.

## 3. Standard Agent Porting Workflow

```bash
# Prefer prebuilt binary from GitHub Releases on PATH; use ./target/release/rustport when developing locally
BIN=$(command -v rustport || echo ./target/release/rustport)

# 1. Discover frameworks, descriptions, pros, and cons
$BIN frameworks --json

# 2. Scan source project (read-only)
$BIN scan --source /path/to/source --json   # honors rustport.toml exclude/warnings; --no-config disables

# 3. Preview porting plan (zero filesystem writes)
$BIN port --source /path/to/source --output /path/to/output \
  --framework <chosen_id> --copy-assets --dry-run --json

# 4. Execute scaffold once target path and framework are confirmed
#    (add --workspace for multi-crate Cargo monorepo scaffolding, or --no-workspace to force single-crate)
$BIN port --source /path/to/source --output /path/to/output \
  --framework <chosen_id> [--workspace | --no-workspace] --copy-assets --json

# Optional: generate standalone .rs file(s) only (no Cargo.toml/manifest/state/plan; cannot combine with --copy-assets)
$BIN port --source /path/to/source --output /path/to/output \
  --framework <chosen_id> --files-only --json

# Optional: convert one HTML, JSX/TSX, or Vue/Svelte/Astro SFC component, self-check, shell completions
$BIN convert-html --input /path/to/page.html --target <dioxus|leptos|yew|egui|iced|slint> [--component Page] [--mode <component|snippet>] [--interactive]
$BIN convert-jsx --input /path/to/App.tsx --target dioxus --component App
$BIN convert-sfc --input /path/to/App.vue --target dioxus --component App
$BIN status --output /path/to/output --json   # read-only progress summary & next_batch from PORTING_STATE.json
$BIN verify --output /path/to/output [--limit N] [--strict] [--json]   # read-only drift, orphan, symlink, and {{rustport:...}} audit (--strict exits 1 on drift)
$BIN update [--no-prompt] --json   # offline-safe version metadata & SemVer check (interactive TTY also supports live curl check + safe cargo auto-upgrade + automatic setup --refresh + opt-in [y/N] local plugin refresh prompt when unblocked external_outdated bundles exist; MCP update stays strictly offline)
$BIN setup [--refresh [--update-local-plugins]] [-a|--agent <ID|all>]... [-g|--global] [--mcp|--skip-mcp] [--plugin|--skip-plugin] [--copy|--symlink] [--all] [-l|--list] [-y|--yes] [--dry-run] [--force] [--no-prompt] [--json]   # optional standalone MCP snippets & SKILL.md across 8 harnesses incl. Hermes (`--refresh` updates outdated installed files & detects read-only native MCP/plugin bundles; `--update-local-plugins` requires `--refresh` and atomically refreshes only eligible unmanaged global Antigravity bundles with fail-closed marketplace/git/symlink/lock gates; never edits user agent configs; suppress first-run TTY onboarding via --no-prompt, CI=true, or RUSTPORT_NO_ONBOARD=1)
$BIN doctor --json
$BIN completions bash
$BIN mcp   # MCP server over stdio (tools: scan, frameworks, doctor, convert_html [mode/interactive/known_classes -> {schema_version, framework, mode, code, warnings}], convert_jsx, convert_sfc, port dry-run by default with optional workspace bool, status, verify, update; prompts: port-project, continue-port)
```

Optional `rustport.toml` (v1 or backward-compatible v2) in the source root or cwd sets `framework`, `copy_assets`, `max_files`, `exclude`, plus v2 `config_version = 2`, target-crate `edition = "2021"|"2024"`, `[workspace]` (`mode`, `shared_crate`), `[workspace.members."<rel_path>"]` (`framework`, `crate_name`), and `[mappings.components]` / `[mappings.attributes]` / `[mappings.gui_tags]` (max `256` combined entries, `<= 128` chars); precedence is `CLI > member > [workspace] > root v2 > root v1 > defaults` (`--no-copy-assets` overrides `copy_assets = true`), `--no-config` disables lookup, unknown keys warn in the output, malformed config exits `2`, and excluded files are reported (`excluded_files` / `excluded_by_config`), never silently dropped. `scan` also performs bounded read-only monorepo workspace discovery (`package.json` `"workspaces"` and `pnpm-workspace.yaml`, max `64` members). With `--copy-assets`, referenced images/fonts/media and unreferenced public assets are copied under `assets/` with relative structure preserved, portable sanitized names, and simple-string reference rewrites in generated code; mappings land in `PORTING_STATE.json` `assets` with `referenced_by`.

After Step 4: read `<output>/PORTING_MANIFEST.json`, `<output>/PORTING_STATE.json` (modules actually written, pre-existing modules, module-to-source mapping, styles/assets mappings, warnings, pending/skipped files with reasons), `<output>/PORTING_PLAN.md`, converted `src/converted/*.rs` modules (for `dioxus`/`leptos`/`yew` and native GUI `egui`/`iced`, with interactive state/`onClick` lowering, `lowering_losses`/`lowering_loss_totals`, and `hook_todo_count`), `ui/converted/*.slint` + `build.rs` + `ui/app.slint` (for `slint` `1.9`, with forwarded `AppWindow` callbacks tracked via `slint_callback_todo_count` in `status`/`verify` when `> 0`), and `<output>/src/ui_hints.rs` (diagnostic hints for `egui`/`iced`/`slint`), port logic/state/API calls module by module, then run `rustport verify --output <output> --strict --json` alongside `cargo check` / `cargo test` inside `<output>`. To port selectively in small batches, pass repeatable `--only <GLOB>` or `--file <PATH>` (non-matching UI files are recorded as `filtered_by_only`). To continue a previous port (retry skipped files, pick up new sources, leave converted modules untouched), re-run with `--resume`; the JSON report gains `resumed`, `already_done`, `retried`, and `newly_converted`. `--resume` cannot combine with `--files-only`.

## 4. CLI Contract & Exit Codes

| Exit Code | Meaning | Agent Action |
|---|---|---|
| `0` | Success | Parse JSON stdout and proceed. |
| `1` | Runtime error (I/O failure, `doctor` check failure, or `verify --strict` drift) | Log stderr / inspect `verify` JSON, fix drift or permissions, stop. |
| `2` | Usage or **safety block** | Do not bypass or retry blindly; fix arguments. |

Safety blocks in [src/safety.rs](src/safety.rs):
- Rejects `..` path traversal in `--output` and internal relative paths.
- Rejects system directories (Unix: `/`, `/bin`, `/boot`, `/dev`, `/etc`, `/lib`, `/lib64`, `/proc`, `/run`, `/sbin`, `/sys`, `/usr`, `/var`, `/root`, macOS `/System`, `/Library`, `/Applications`, `/private/etc`, `/private/var`; Windows: any drive root, `<drive>:\Windows`, `\Program Files`, `\Program Files (x86)`, `\ProgramData`, UNC share roots, root-relative `\Windows` forms), checked on the raw path string on every host OS. Backslash `..` segments are traversal on every OS; source/output overlap is case-insensitive on Windows/macOS (APFS).
- Rejects `--output` if it equals, is inside, or is a parent of `--source`.
- Rejects symlink roots and skips symlinks during traversal and asset copy.
- Skips generated/dependency dirs (`.git`, `.hg`, `.svn`, `node_modules`, `target`, `dist`, `build`, `.output`, `.next`, `.nuxt`, `.svelte-kit`, `__pycache__`, `.venv`, `venv`, `.cache`, `coverage`).
- Enforces `--max-files` (default `5000`, range 1..=1000000) and `--max-bytes` (default `256 MiB`, range 1..=16 GiB, one cumulative budget across converted HTML/JSX/SFC sources and copied assets, enforced during reads/copies); `convert-html`/`convert-jsx`/`convert-sfc` input is capped at 8 MiB (exit `2`) and must be a regular non-symlink file.
- Generated filenames are portable on every OS: Windows reserved names (any extension), invalid/control characters, and trailing dots/spaces are sanitized, components are length-capped, and case-insensitive collisions are deduped deterministically. JSON/state paths use forward slashes.
- Adaptive human CLI UI (`src/ui.rs`) respects `IsTerminal`, `NO_COLOR`, and `TERM=dumb`, sanitizes terminal control characters on human output, emits actionable `hint:` lines on exit code `2` stderr, and never injects ANSI codes into pipes or `--json` stdout. MCP `prompts/list` and `prompts/get` expose `port-project` and `continue-port` with strict parameter validation.

## 5. Developing / Testing `rustport`

Before committing any change, run `cargo test && cargo build --release && python3 _tools/sync_check.py`. Keep safety checks in `src/safety.rs` and HTML conversion in `src/html_convert.rs` covered by unit tests, and keep integration fixtures under `target/` (not `std::env::temp_dir()`, which is blocked on macOS by the `/var` safety rule).
