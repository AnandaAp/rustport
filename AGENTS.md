# AGENTS.md → `rustport` Agent Entry & Operating Guide

Pure-Rust, zero-dependency CLI for scanning and scaffolding Web & Desktop projects into Rust UI/backend frameworks (`dioxus`, `leptos`, `yew`, `egui`, `iced`, `slint`, `tauri`, `axum`).

## 1. Where things live (Repo Routing)

| Path | Role |
|---|---|
| [CONTEXT.md](CONTEXT.md) | Repo map: module graph, CLI flow, change-impact (`Hits` / `Does not hit`), test gaps |
| [README.md](README.md) | Human overview, usage examples, and supported frameworks |
| [Cargo.toml](Cargo.toml) | Zero-dependency package manifest and release profile |
| `src/` | All 15 Rust source files (`lib.rs` + `main.rs` + 13 core modules); see [CONTEXT.md](CONTEXT.md#modules) |
| `tests/` | [porting_matrix.rs](tests/porting_matrix.rs) (12-stack matrix), [cli_instrumentation.rs](tests/cli_instrumentation.rs) (CLI flags, schema, symlink/injection guards), and [fixture_corpus.rs](tests/fixture_corpus.rs) with hand-written project trees under `tests/fixtures/` |
| `docs/` | [TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md): recorded test matrix and raw `cargo test` output (linked from `README.md`); [JSON_SCHEMA.md](docs/JSON_SCHEMA.md): stable `schema_version: 1` JSON fields/types/exit codes |
| `skills/` | [skills/rustport/SKILL.md](skills/rustport/SKILL.md): reusable agent skill for running `rustport` |
| `_tools/` | [sync_check.py](_tools/sync_check.py): zero-dependency drift check for manifests, `src/`, frameworks, and `AGENTS.md` |
| Plugin manifests | `plugin.json` (AGY), `gemini-extension.json` (Gemini), `opencode.json` (OpenCode), `.claude-plugin/`, `.muse-plugin/`, `.codex-plugin/`, `.agents/plugins/`, `.grok-plugin/`, `.kimi-plugin/`, `.cursor/rules/`, `.windsurf/rules/`, `.github/copilot-instructions.md` (all route back to `AGENTS.md`) |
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
| changing scaffold output, manifest, or plan | [CONTEXT.md](CONTEXT.md#change-impact) & [src/porter.rs](src/porter.rs) | `cargo test && cargo build --release` |
| adding or changing a supported language/stack or test fixture | [tests/porting_matrix.rs](tests/porting_matrix.rs) & [docs/TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md) | `cargo test --test porting_matrix`, then update the table in `docs/TEST_EVIDENCE.md` and `README.md` |
| updating agent plugin manifests or skill instructions | [skills/rustport/SKILL.md](skills/rustport/SKILL.md) & root/hidden plugin JSONs | `python3 _tools/sync_check.py` |
| moving/renaming root docs (`README.md`, `AGENTS.md`) | [.github/workflows/release.yml](.github/workflows/release.yml#L130) (Unix) & [#L146](.github/workflows/release.yml#L146) (Windows) | Update both `release.yml` and `README.md` |

## 2. Core Principles (Non-Negotiable)

1. **Pure Rust, zero external dependencies:** keep `Cargo.toml` std-only unless explicitly approved by the repo owner.
2. **Never mutate `--source`:** treat every input project directory as strictly read-only.
3. **Always dry-run before writing:** execute `rustport port` with `--dry-run --json` first and inspect `written_files`, `skipped_files`, `skipped_with_reason`, and `truncated`.
4. **Never pass `--force` without explicit user intent:** existing files in `--output` must be preserved by default.
5. **Never run interactive commands without `--framework`:** non-interactive stdin fails fast with exit code `2`.
6. **Respect branch protection:** do not push directly to `main`; use a feature branch and PR unless authorized.
7. **Keep `AGENTS.md` at repo root:** `release.yml` bundles it into release archives and `README.md` links to it.

## 3. Standard Agent Porting Workflow

```bash
# Prefer prebuilt binary from GitHub Releases on PATH; use ./target/release/rustport when developing locally
BIN=$(command -v rustport || echo ./target/release/rustport)

# 1. Discover frameworks, descriptions, pros, and cons
$BIN frameworks --json

# 2. Scan source project (read-only)
$BIN scan --source /path/to/source --json

# 3. Preview porting plan (zero filesystem writes)
$BIN port --source /path/to/source --output /path/to/output \
  --framework <chosen_id> --copy-assets --dry-run --json

# 4. Execute scaffold once target path and framework are confirmed
$BIN port --source /path/to/source --output /path/to/output \
  --framework <chosen_id> --copy-assets --json

# Optional: generate standalone .rs file(s) only (no Cargo.toml/manifest/state/plan; cannot combine with --copy-assets)
$BIN port --source /path/to/source --output /path/to/output \
  --framework <chosen_id> --files-only --json

# Optional: convert one JSX/TSX or Vue/Svelte/Astro SFC component, self-check, shell completions
$BIN convert-jsx --input /path/to/App.tsx --target dioxus --component App
$BIN convert-sfc --input /path/to/App.vue --target dioxus --component App
$BIN doctor --json
$BIN completions bash
$BIN mcp   # MCP server over stdio (tools: scan, frameworks, doctor, convert_*, port dry-run by default)
```

After Step 4: read `<output>/PORTING_MANIFEST.json`, `<output>/PORTING_STATE.json` (modules actually written, pre-existing modules, module-to-source mapping, pending/skipped files with reasons), and `<output>/PORTING_PLAN.md`, port logic/state/API calls module by module, then run `cargo check` / `cargo test` inside `<output>`. To continue a previous port (retry skipped files, pick up new sources, leave converted modules untouched), re-run with `--resume`; the JSON report gains `resumed`, `already_done`, `retried`, and `newly_converted`. `--resume` cannot combine with `--files-only`.

## 4. CLI Contract & Exit Codes

| Exit Code | Meaning | Agent Action |
|---|---|---|
| `0` | Success | Parse JSON stdout and proceed. |
| `1` | Runtime error (I/O failure) | Log stderr, check permissions/disk space, stop. |
| `2` | Usage or **safety block** | Do not bypass or retry blindly; fix arguments. |

Safety blocks in [src/safety.rs](src/safety.rs):
- Rejects `..` path traversal in `--output` and internal relative paths.
- Rejects system directories (Unix: `/`, `/bin`, `/boot`, `/dev`, `/etc`, `/lib`, `/lib64`, `/proc`, `/run`, `/sbin`, `/sys`, `/usr`, `/var`; Windows: drive roots such as `C:\`, `C:\Windows`, `C:\Program Files`, `C:\Program Files (x86)`, `C:\ProgramData`).
- Rejects `--output` if it equals, is inside, or is a parent of `--source`.
- Rejects symlink roots and skips symlinks during traversal and asset copy.
- Skips generated/dependency dirs (`.git`, `.hg`, `.svn`, `node_modules`, `target`, `dist`, `build`, `.output`, `.next`, `.nuxt`, `.svelte-kit`, `__pycache__`, `.venv`, `venv`, `.cache`, `coverage`).
- Enforces `--max-files` (default `5000`) and `--max-bytes` (default `256 MiB`, cumulative across converted HTML/JSX/SFC sources and copied assets); `convert-html`/`convert-jsx`/`convert-sfc` input is capped at 8 MiB (exit `2`).

## 5. Developing / Testing `rustport`

Before committing any change, run `cargo test && cargo build --release && python3 _tools/sync_check.py`. Keep safety checks in `src/safety.rs` and HTML conversion in `src/html_convert.rs` covered by unit tests, and keep integration fixtures under `target/` (not `std::env::temp_dir()`, which is blocked on macOS by the `/var` safety rule).
