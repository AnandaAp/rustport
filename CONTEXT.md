# rustport — System Map & Context

Single-file map of `rustport` (sized intentionally for a 10-file modular crate; no `objects/`/`processes/`/`effects/` split needed). Source of truth is always the code in `src/`.

## CLI Flow

Entrypoint: [src/main.rs](src/main.rs#L46) (`main()` dispatches 4 commands; exit codes `0` ok / `1` runtime error / `2` usage or safety block):

- `frameworks [--json]` → `cmd_frameworks` ([main.rs:83](src/main.rs#L83)) → `frameworks::render_json` / `render_table_human`
- `scan --source <DIR> ...` → `cmd_scan` ([main.rs:116](src/main.rs#L116)) → `scanner::scan_project` → `safety::validate_source_dir`
- `convert-html [--input <FILE>] --target <ID>` → `cmd_convert_html` ([main.rs:164](src/main.rs#L164)) → `html_convert::convert_html`
- `port --source <DIR> --output <DIR> ...` → `cmd_port` ([main.rs:224](src/main.rs#L224)) → `frameworks::find` / `prompt_interactive` → `porter::run_port`

## Modules

| File | Lines | Owns | Direct `crate::` imports | Unit tests |
|---|---|---|---|---|
| [src/lib.rs](src/lib.rs) | 10 | Public library module exports shared by CLI and integration tests | *(re-exports)* | unit tests run via `cargo test --lib` |
| [src/main.rs](src/main.rs) | 323 | Thin CLI entrypoint, arg parsing helpers, `--version`/`--help`, `BrokenPipe`-safe stdout, exit codes | `rustport::*` | covered by [tests/cli_instrumentation.rs](tests/cli_instrumentation.rs) |
| [src/frameworks.rs](src/frameworks.rs) | 320 | `HtmlTarget`, `FrameworkInfo`, `FRAMEWORKS`, human/JSON render, interactive prompt | `json`, `templates` | yes ([line 300](src/frameworks.rs#L300)) |
| [src/templates.rs](src/templates.rs) | 271 | `cargo_toml()` and `main_rs()` scaffold templates (escaped `app_title`) | `safety` | covered via `frameworks` & `porter` tests |
| [src/html_parser.rs](src/html_parser.rs) | 300 | Pure-Rust bounded-depth (`MAX_HTML_DEPTH = 128`) HTML tokenizer/parser, zero-alloc lookahead, `Node`, `is_void_tag` | *(leaf)* | yes ([line 269](src/html_parser.rs#L269)) |
| [src/html_convert.rs](src/html_convert.rs) | 328 | `convert_html` for `dioxus` / `leptos` / `yew`, SVG attr mapping, component/comment/RSX sanitizing | `frameworks::HtmlTarget`, `html_parser`, `safety` | yes ([line 271](src/html_convert.rs#L271)) |
| [src/json.rs](src/json.rs) | 49 | `escape`, `str_array`, `string_array` | *(leaf)* | yes ([line 35](src/json.rs#L35)) |
| [src/porter.rs](src/porter.rs) | 485 | `PortOptions` (`files_only`), `PortReport` (`schema_version`), `run_port`, `copy_asset_guarded`, `write_guarded`, `PORTING_PLAN.md` & `PORTING_MANIFEST.json` | `frameworks`, `html_convert`, `json`, `safety`, `scanner` | yes ([line 400](src/porter.rs#L400)) |
| [src/safety.rs](src/safety.rs) | 443 | `SafetyLimits`, `SafetyError`, path normalization, traversal/overlap/system-dir/symlink checks, `safe_join`, `ensure_no_symlink_components`, Rust string escaping, `is_ignored_dir`, `sanitize_ident` | *(leaf)* | yes ([line 370](src/safety.rs#L370)) |
| [src/scanner.rs](src/scanner.rs) | 366 | `ProjectScan`, `scan_project` (read-only stack detection & file classification) | `json`, `safety` | yes ([line 338](src/scanner.rs#L338)) |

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
| `AGENTS.md` or `README.md` path/name | [.github/workflows/release.yml](.github/workflows/release.yml#L130) (Unix) & [#L146](.github/workflows/release.yml#L146) (Windows), [README.md](README.md#L48) | `src/`, `ci.yml` |
| `Cargo.toml` version or dependencies | [release.yml](.github/workflows/release.yml#L125) (fallback tag parsing), binary size/supply-chain invariant | — |

## Verification & Checks

- Local check: `cargo test && cargo build --release`
- Integration & instrumentation suites: [tests/porting_matrix.rs](tests/porting_matrix.rs) (12 supported stacks/languages, `--files-only` standalone `.rs` mode, HTML conversion for `dioxus`/`leptos`/`yew`, and safety exit code `2` checks) and [tests/cli_instrumentation.rs](tests/cli_instrumentation.rs) (`--version`/`--help`, invalid usage/limits, JSON `schema_version`, stdin sanitization, symlink root rejection, malicious project-name escaping). Fixtures live under `target/` so macOS `/var/folders` does not trip the `/var` safety block. Recorded output: [docs/TEST_EVIDENCE.md](docs/TEST_EVIDENCE.md).
- CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)): tests on Linux, Windows, macOS; `cargo check --release` on Android arm64 and iOS arm64; CLI smoke test runs `frameworks --json`, `scan --source . --json`, and `port --dry-run --json` on Linux.
- Known test gap: `src/main.rs` and `src/templates.rs` have no inline `#[cfg(test)]` unit tests (covered indirectly via `tests/cli_instrumentation.rs`, `src/frameworks.rs`, and `src/porter.rs`).

## Outside Consumers

*(Unlisted / to be confirmed by owner: any external scripts, repos, or scheduled jobs referencing `AGENTS.md` or `target/release/rustport`.)*
