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
| [src/main.rs](src/main.rs) | 282 | CLI arg parsing, help text, exit codes | `frameworks`, `porter`, `safety`, `scanner`, `html_convert` | none (covered by CI smoke test) |
| [src/frameworks.rs](src/frameworks.rs) | 577 | `HtmlTarget`, `FrameworkInfo`, `FRAMEWORKS`, human/JSON render, interactive prompt, scaffold templates | `json` | yes ([line 557](src/frameworks.rs#L557)) |
| [src/html_convert.rs](src/html_convert.rs) | 488 | `convert_html` for `dioxus` / `leptos` / `yew` | `frameworks::HtmlTarget` | yes ([line 462](src/html_convert.rs#L462)) |
| [src/json.rs](src/json.rs) | 49 | `escape`, `str_array`, `string_array` | *(leaf)* | yes ([line 35](src/json.rs#L35)) |
| [src/porter.rs](src/porter.rs) | 324 | `PortOptions`, `PortReport`, `run_port`, `write_guarded`, `PORTING_PLAN.md` & `PORTING_MANIFEST.json` | `frameworks`, `html_convert`, `json`, `safety`, `scanner` | **none** (`#[cfg(test)]` absent) |
| [src/safety.rs](src/safety.rs) | 370 | `SafetyLimits`, `SafetyError`, path normalization, traversal/overlap/system-dir checks, `safe_join`, `is_ignored_dir`, `sanitize_ident` | *(leaf)* | yes ([line 323](src/safety.rs#L323)) |
| [src/scanner.rs](src/scanner.rs) | 361 | `ProjectScan`, `scan_project` (read-only stack detection & file classification) | `json`, `safety` | yes ([line 333](src/scanner.rs#L333)) |

## Change Impact

First-order only. Check outside referrers before renaming root docs or CLI flags.

| If you change | Hits | Does not hit |
|---|---|---|
| `src/json.rs` helpers | `frameworks.rs`, `scanner.rs`, `porter.rs` JSON output | `safety.rs`, `html_convert.rs`, CLI arg parsing |
| `src/safety.rs` (`SafetyLimits`, `SafetyError`, validators, `is_ignored_dir`) | `main.rs`, `scanner.rs`, `porter.rs`; re-verify [AGENTS.md](AGENTS.md#4-cli-contract--exit-codes) safety list | `frameworks.rs`, `html_convert.rs`, `json.rs` |
| `src/frameworks.rs` (`HtmlTarget`, `FrameworkInfo`, `FRAMEWORKS`) | `main.rs`, `html_convert.rs` (on `HtmlTarget` changes), `porter.rs`, `README.md` framework table | `safety.rs`, `scanner.rs`, `json.rs` |
| `src/html_convert.rs` (`convert_html`) | `main.rs` (`convert-html`), `porter.rs` (converted UI modules for `dioxus`/`leptos`/`yew`) | `scanner.rs`, `safety.rs`, `tauri`/`axum`/`egui`/`iced`/`slint` |
| `src/scanner.rs` (`ProjectScan`, `scan_project`) | `main.rs` (`scan --json`), `porter.rs` (`PORTING_MANIFEST.json`, `PORTING_PLAN.md`) | `frameworks.rs`, `html_convert.rs`, `safety.rs` |
| `src/porter.rs` (`PortOptions`, `PortReport`, `run_port`) | `main.rs` (`port`), generated `PORTING_MANIFEST.json` / `PORTING_PLAN.md` | `scan`, `frameworks`, `convert-html` commands |
| `AGENTS.md` or `README.md` path/name | [.github/workflows/release.yml](.github/workflows/release.yml#L127) (Unix & Windows packaging), [README.md](README.md#L34) | `src/`, `ci.yml` |
| `Cargo.toml` version or dependencies | [release.yml](.github/workflows/release.yml#L122) (fallback tag parsing), binary size/supply-chain invariant | — |

## Verification & Checks

- Local check: `cargo test && cargo build --release`
- CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)): tests on Linux, Windows, macOS; `cargo check --release` on Android arm64 and iOS arm64; CLI smoke test runs `frameworks --json`, `scan --source . --json`, and `port --dry-run --json` on Linux.
- Known test gap: `src/porter.rs` currently has no `#[cfg(test)]` unit tests.

## Outside Consumers

*(Unlisted / to be confirmed by owner: any external scripts, repos, or scheduled jobs referencing `AGENTS.md` or `target/release/rustport`.)*
