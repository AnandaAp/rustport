# rustport — System Map & Context

Single-file map of `rustport` (sized intentionally for a 7-module crate; no `objects/`/`processes/`/`effects/` split needed). Source of truth is always the code in `src/`.

## CLI Flow

Entrypoint: [src/main.rs](src/main.rs#L49) (`main()` dispatches 4 commands; exit codes `0` ok / `1` runtime error / `2` usage or safety block):

- `frameworks [--json]` → `cmd_frameworks` ([main.rs:71](src/main.rs#L71)) → `frameworks::render_json` / `render_table_human`
- `scan --source <DIR> ...` → `cmd_scan` ([main.rs:81](src/main.rs#L81)) → `scanner::scan_project` → `safety::validate_source_dir`
- `convert-html [--input <FILE>] --target <ID>` → `cmd_convert_html` ([main.rs:131](src/main.rs#L131)) → `html_convert::convert_html`
- `port --source <DIR> --output <DIR> ...` → `cmd_port` ([main.rs:188](src/main.rs#L188)) → `frameworks::find` / `prompt_interactive` → `porter::run_port`

## Modules

| File | Lines | Owns | Direct `crate::` imports | Unit tests |
|---|---|---|---|---|
| [src/main.rs](src/main.rs) | 282 | CLI arg parsing, help text, exit codes | `frameworks`, `porter`, `safety`, `scanner`, `html_convert` | none (covered by [tests/porting_matrix.rs](tests/porting_matrix.rs) and CI smoke test) |
| [src/frameworks.rs](src/frameworks.rs) | 580 | `HtmlTarget`, `FrameworkInfo`, `FRAMEWORKS`, human/JSON render, interactive prompt, scaffold templates (escaped `app_title`) | `json`, `safety` | yes ([line 560](src/frameworks.rs#L560)) |
| [src/html_convert.rs](src/html_convert.rs) | 567 | `convert_html` for `dioxus` / `leptos` / `yew`, component-name and comment sanitizing | `frameworks::HtmlTarget`, `safety` | yes ([line 518](src/html_convert.rs#L518)) |
| [src/json.rs](src/json.rs) | 49 | `escape`, `str_array`, `string_array` | *(leaf)* | yes ([line 35](src/json.rs#L35)) |
| [src/porter.rs](src/porter.rs) | 332 | `PortOptions`, `PortReport`, `run_port`, `write_guarded`, `PORTING_PLAN.md` & `PORTING_MANIFEST.json` | `frameworks`, `html_convert`, `json`, `safety`, `scanner` | none (covered by [tests/porting_matrix.rs](tests/porting_matrix.rs)) |
| [src/safety.rs](src/safety.rs) | 443 | `SafetyLimits`, `SafetyError`, path normalization, traversal/overlap/system-dir/symlink checks, `safe_join`, `ensure_no_symlink_components`, Rust string escaping, `is_ignored_dir`, `sanitize_ident` | *(leaf)* | yes ([line 370](src/safety.rs#L370)) |
| [src/scanner.rs](src/scanner.rs) | 361 | `ProjectScan`, `scan_project` (read-only stack detection & file classification) | `json`, `safety` | yes ([line 333](src/scanner.rs#L333)) |

## Change Impact

First-order only. Check outside referrers before renaming root docs or CLI flags.

| If you change | Hits | Does not hit |
|---|---|---|
| `src/json.rs` helpers | `frameworks.rs`, `scanner.rs`, `porter.rs` JSON output | `safety.rs`, `html_convert.rs`, CLI arg parsing |
| `src/safety.rs` (`SafetyLimits`, `SafetyError`, validators, escapers, `is_ignored_dir`) | `main.rs`, `scanner.rs`, `porter.rs`, `frameworks.rs`, `html_convert.rs`; re-verify [AGENTS.md](AGENTS.md#4-cli-contract--exit-codes) safety list | `json.rs` |
| `src/frameworks.rs` (`HtmlTarget`, `FrameworkInfo`, `FRAMEWORKS`) | `main.rs`, `html_convert.rs` (on `HtmlTarget` changes), `porter.rs`, `README.md` framework table | `scanner.rs`, `json.rs` |
| `src/html_convert.rs` (`convert_html`) | `main.rs` (`convert-html`), `porter.rs` (converted UI modules for `dioxus`/`leptos`/`yew`) | `scanner.rs`, `tauri`/`axum`/`egui`/`iced`/`slint` |
| `src/scanner.rs` (`ProjectScan`, `scan_project`) | `main.rs` (`scan --json`), `porter.rs` (`PORTING_MANIFEST.json`, `PORTING_PLAN.md`), stack matrix in [docs/TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md) | `frameworks.rs`, `html_convert.rs`, `safety.rs` |
| `src/porter.rs` (`PortOptions`, `PortReport`, `run_port`) | `main.rs` (`port`), generated `PORTING_MANIFEST.json` / `PORTING_PLAN.md` | `scan`, `frameworks`, `convert-html` commands |
| `tests/porting_matrix.rs` | [docs/TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md) (regenerate the table and raw output) | `src/` |
| `skills/rustport/SKILL.md` or plugin manifests (`plugin.json`, `gemini-extension.json`, `opencode.json`, `.*-plugin/`) | Keep descriptions/versions aligned with `Cargo.toml` and routing aligned with [AGENTS.md](AGENTS.md); verify with [_tools/sync_check.py](_tools/sync_check.py) | `src/`, `tests/` |
| `AGENTS.md` or `README.md` path/name | [.github/workflows/release.yml](.github/workflows/release.yml#L130) (Unix & Windows packaging), [README.md](README.md#L38) | `src/`, `ci.yml` |
| `Cargo.toml` version or dependencies | [release.yml](.github/workflows/release.yml#L125) (fallback tag parsing), binary size/supply-chain invariant | — |

## Verification & Checks

- Local check: `cargo test && cargo build --release`
- Integration suite: [tests/porting_matrix.rs](tests/porting_matrix.rs) (12 supported stacks/languages, HTML conversion for `dioxus`/`leptos`/`yew`, and safety exit code `2` checks). Fixtures live under `target/rustport-matrix/` so macOS `/var/folders` does not trip the `/var` safety block. Recorded output: [docs/TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md).
- CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)): tests on Linux, Windows, macOS; `cargo check --release` on Android arm64 and iOS arm64; CLI smoke test runs `frameworks --json`, `scan --source . --json`, and `port --dry-run --json` on Linux.
- Known test gap: `src/porter.rs` and `src/main.rs` have no inline `#[cfg(test)]` unit tests (covered indirectly via `tests/porting_matrix.rs`).

## Outside Consumers

*(Unlisted / to be confirmed by owner: any external scripts, repos, or scheduled jobs referencing `AGENTS.md` or `target/release/rustport`.)*
