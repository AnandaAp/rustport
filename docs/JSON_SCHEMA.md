# JSON Schema -> Stable Machine-Readable Output (schema_version 1)

Every JSON object `rustport` emits carries `"schema_version": 1` as its
first key: `scan --json`, `port --json`, `status --json`, `verify --json`, `update --json`,
`doctor --json`, `frameworks --json`, `setup --json`, `setup --list --json`, `setup --refresh --json`,
`PORTING_MANIFEST.json`, `PORTING_STATE.json`, and MCP
`structuredContent` (the parsed form of the same JSON text). Agents can
pin to this version: within `schema_version: 1`, fields are only added,
never removed, renamed, or retyped; a breaking change bumps the version.
Exact top-level key sets (in order) are guarded by the
`json_schema_key_sets_are_stable` snapshot test in
[tests/cli_instrumentation.rs](../tests/cli_instrumentation.rs); changing a
key set means updating that test and this document in the same change.

Types below use JSON types. `string[]` is an array of strings, paths are
relative to the source root with `/` separators unless noted.

## scan --json

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | number | Always `1`. |
| `root` | string | Canonical absolute source path (read-only). |
| `project_name` | string | Source directory name. |
| `detected_stacks` | string[] | Detected stacks, e.g. `React (Web)`. |
| `recommended_frameworks` | string[] | Framework ids, best first. |
| `total_files` | number | Files seen (after ignore rules). |
| `total_bytes` | number | Sum of scanned file sizes. |
| `skipped_symlinks` | number | Symlinks skipped during traversal. |
| `skipped_dirs` | number | Ignored or unreadable directories skipped. |
| `truncated` | boolean | Scan hit `--max-files`/`--max-bytes`; results may be incomplete. |
| `by_extension` | object | Extension -> file count. |
| `html_files` | string[] | HTML files found. |
| `jsx_files` | string[] | `.jsx`/`.tsx` files found. |
| `sfc_files` | string[] | `.vue`/`.svelte`/`.astro` files found. |
| `css_files` | string[] | Stylesheets found. |
| `asset_files` | string[] | Copyable assets (media, public data). |
| `code_files_count` | number | Count of other code files (not listed here). |
| `other_files` | string[] | Everything else (config, docs, lockfiles); nothing is dropped silently. |
| `excluded_files` | string[] | Files excluded by `rustport.toml` `exclude` patterns (reported, not counted in `total_files`). |
| `warnings` | string[] | Config warnings (unknown keys/sections). |

## port --json

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | number | Always `1`. |
| `dry_run` | boolean | True when nothing was written. |
| `files_only` | boolean | True for standalone `.rs` output mode. |
| `framework` | string | Target framework id. |
| `output_dir` | string | Output path as given/resolved. |
| `detected_stacks` | string[] | Same as scan. |
| `converted_html_count` | number | HTML files converted (or planned in dry-run). |
| `converted_jsx_count` | number | JSX/TSX files converted (or planned). |
| `converted_sfc_count` | number | SFC files converted (or planned). |
| `copied_assets_count` | number | Assets copied (or planned with `--copy-assets`). |
| `truncated` | boolean | Scan hit a cap; scaffold may be incomplete. |
| `resumed` | boolean | `--resume` found and used `PORTING_STATE.json`. |
| `already_done` | number | Modules converted in a previous run, left untouched. |
| `retried` | number | Previously skipped files processed again. |
| `newly_converted` | number | Modules converted (or planned) by this run. |
| `written_files` | string[] | Files written, or planned in dry-run (relative to output; includes `src/converted/*.rs` for `dioxus`/`leptos`/`yew`/`egui`/`iced`, `build.rs`, `ui/app.slint`, and `ui/converted/*.slint` for `slint`, `src/ui_hints.rs` for `egui`/`iced`/`slint` when hints are extracted, `src/routes.rs` for routed web/Axum targets, and `src/commands.rs` for Tauri). |
| `skipped_files` | string[] | Files not written because they already exist (no `--force`). |
| `skipped_with_reason` | object[] | `{path, reason}` for every scanned file not converted/copied; nothing is dropped silently. |
| `excluded_files` | string[] | Same as scan (also present in `skipped_with_reason` as `excluded_by_config`, `filtered_by_only`). |
| `warnings` | string[] | Config warnings (unknown keys/sections). |
| `assets` | object[] | `{source, copied_to, referenced_by}` for every copied/planned asset; `copied_to` is the portable path under `assets/`. |
| `custom_mappings_applied` | object | *(Optional, omitted when empty)* `{components, attributes, gui_tags, total}` counts of custom `[mappings.*]` rewrites applied during `port`. |
| `unmapped_components` | object[] | *(Optional, omitted when empty)* Deterministic top-15 `{tag, count}` unrecognized PascalCase tags encountered during `port`. |

## doctor --json

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | number | Always `1`. |
| `version` | string | `rustport` version. |
| `frameworks` | number | Framework catalog size. |
| `ok` | boolean | True when every check passed. |
| `checks` | object[] | `{name, passed, detail}` per guardrail check. |

Exit code is `1` when `ok` is false, else `0`.

## frameworks --json

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | number | Always `1`. |
| `frameworks` | object[] | Catalog entries, see below. |

Each entry: `id`, `name`, `category` (strings), `targets` (string[]),
`description` (string), `pros`/`cons` (string[]), `best_for` (string),
`maturity` (string), `auto_html_convert` (boolean).

## PORTING_MANIFEST.json / PORTING_STATE.json

Both carry `schema_version: 1` and `tool: "rustport"`. Note that MSRV `1.70` applies to the `rustport` CLI binary itself; generated desktop scaffolds pin upstream crates (`eframe = "0.31"`, `iced = "0.13"`, `slint = "1.9"` / `slint-build = "1.9"`) that follow their own crate MSRVs. The manifest lists
`source_root`, the full `framework` object (same shape as one
`frameworks --json` entry), `target_crate_version` (pinned minor version string such as `"0.31"` for `egui`/`eframe`, `"0.13"` for `iced`, or `"1.9"` for `slint`, or `null` when not pinned), `tailwind_version` (`"v3"`, `"v4"`, or `null` when no Tailwind markers are detected), `detected_stacks`, the scanned
`html_files`/`jsx_files`/`sfc_files`/`css_files`/`asset_files`,
`code_files_pending_port`, `excluded_files`, `warnings`, `custom_mappings_applied` (optional additive `{components, attributes, gui_tags, total}` rewrite counts, omitted when 0), `unmapped_components` (optional additive top-15 `[{tag, count}]` unrecognized PascalCase tags, omitted when empty; also registered in MCP `priority_arrays`), `mappings_fingerprint` (optional FNV-1a hex digest of `[mappings.*]` rules for `--resume` drift detection), `slint_callbacks_fingerprint` (optional FNV-1a hex digest of planned Slint `AppWindow` callbacks), `lowering_loss_totals` (per-category totals always emitting all four canonical keys `{cosmetic_breakpoint, css_effect, inline_style, unmapped_token}`, populated by native GUI lowering), and `lowering_losses` (bounded array of at most `64` unique `{category, token, occurrences}` sample entries per project; per-file generated comments are separately capped at `12` unique tokens plus `+K more`). The state file lists `framework` (id),
`truncated`, `converted_modules`, `preexisting_modules`,
`module_sources` (`{module, source}`), `styles`
(`{source, copied_to, used_by}`), `assets`
(`{source, copied_to, referenced_by}`), `warnings`, and `pending`
(`{path, status, reason?}` with status `pending`, `skipped`, or
`unclassified`). `--resume` validates the state file and refuses
(exit `2`, state untouched) when `schema_version` is not `1`.

## `status --json`

Safely reads `<output>/PORTING_STATE.json` (read-only, symlink-safe, 16 MiB cap) and summarizes progress plus the next batch of files to port (`--limit N`, default `10`, range `1..=100`).

```json
{
  "schema_version": 1,
  "tool": "rustport",
  "output_dir": "/abs/path/to/output",
  "framework": "leptos",
  "truncated": false,
  "counts": {
    "converted": 3,
    "preexisting": 0,
    "pending": 2,
    "skipped": 1,
    "unclassified": 1,
    "styles": 2,
    "assets": 1,
    "total_tracked": 7,
    "percent_done": 50
  },
  "converted_modules": ["src/converted/page.rs"],
  "preexisting_modules": [],
  "pending": ["src/api.ts", "src/store.ts"],
  "unclassified": ["package.json"],
  "skipped_with_reason": [{"path": "src/huge.tsx", "reason": "exceeds cumulative --max-bytes limit"}],
  "hook_todo_count": 0,
  "warnings": [],
  "next_batch": ["src/api.ts", "src/store.ts", "src/huge.tsx"]
}
```

`hook_todo_count` (number) counts `TODO(rustport): hook` and `TODO(rustport): cleanup` lines across deduplicated `converted_modules` and `preexisting_modules` (bounded by a 16 MiB cumulative read cap; a warning is appended to `warnings` if the cap is reached). For `slint` projects, an optional additive `slint_callback_todo_count` (number, omitted when `0`) reports `TODO(rustport): slint-callback` stubs in `src/main.rs` (bounded by a 2 MiB nofollow read cap).

## `verify --json`

Read-only, symlink-safe output auditor (`rustport verify --output <DIR> [--limit N] [--strict] [--json]` and MCP `verify` tool). Compares `<DIR>` against `PORTING_STATE.json` and `PORTING_MANIFEST.json`, detecting missing modules/assets, orphaned `.rs` files in `src/converted/` (and orphaned `.slint` files in `ui/converted/` plus `build.rs`, `ui/app.slint`, and `ui/**/*.slint` delimiter/interpolation checks for `slint`), manifest/state drift, symlink/reparse violations, and remaining `{{rustport: ...}}` placeholders.

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | number | Always `1`. |
| `tool` | string | Always `"rustport"`. |
| `command` | string | Always `"verify"`. |
| `output_dir` | string | Canonical output directory path (`/` separators). |
| `framework` | string | Target framework id from `PORTING_STATE.json`. |
| `passed` | boolean | True when all finding counts and `placeholder_total` are `0`. |
| `truncated` | boolean | True when any finding list exceeded `--limit` or a scan/byte/depth cap was hit. |
| `expected_modules_count` | number | Unique modules recorded in `PORTING_STATE.json` (`converted_modules` + `preexisting_modules`). |
| `missing_modules_count` | number | Expected modules missing on disk. |
| `missing_assets_count` | number | Expected assets missing on disk. |
| `orphaned_modules_count` | number | `.rs` files in `src/converted/` (excluding `mod.rs`) or `.slint` files in `ui/converted/` (for `slint`) absent from `PORTING_STATE.json`. |
| `manifest_drift_count` | number | Framework, field, or `module_sources` mismatches between state and manifest. |
| `symlink_violations_count` | number | Deduplicated symlink/reparse or non-regular-file violations. |
| `placeholder_total` | number | Total `{{rustport:` occurrences scanned across `src/` (plus unresolved `TODO(rustport)` placeholders in present `src/routes.rs`, `src/commands.rs`, and `src/ui_hints.rs`). |
| `hook_todo_count` | number | Count of emitted `TODO(rustport): hook` and `TODO(rustport): cleanup` stubs across `src/`. |
| `slint_callback_todo_count` | number (optional) | Present only when `> 0` on `slint` targets; count of `TODO(rustport): slint-callback` stubs in `src/main.rs` (bounded 2 MiB nofollow read). |
| `lowering_loss_count` | number | Total non-mappable or overridden styling tokens recorded in `PORTING_MANIFEST.json`. |
| `missing_modules` | string[] | Up to `limit` missing module paths. |
| `missing_assets` | string[] | Up to `limit` missing asset paths. |
| `orphaned_modules` | string[] | Up to `limit` orphaned module paths. |
| `manifest_drift` | string[] | Up to `limit` drift diagnostic messages. |
| `symlink_violations` | string[] | Up to `limit` symlink/reparse violation messages. |
| `placeholders` | object[] | Up to `limit` `{file, line, snippet}` entries for remaining placeholders. |

CLI exit codes: `0` when clean or when drift is reported without `--strict`; `1` when `--strict` is passed and `passed` is `false` (or on runtime I/O error); `2` on usage or safety blocks. Over MCP (`rustport mcp`), `verify` intentionally returns `isError: false` even when `passed` is `false` so agents can parse `structuredContent` directly (unlike `doctor`, which returns `isError: true` on self-check failure).

## `update --json`

Std-only, offline-safe version check and SemVer 2.0.0 comparator (`rustport update` / `rustport /update` / MCP `update`). Pass `--latest <VERSION>` or `--release-json <FILE|->` (GitHub Releases or crates.io JSON, max 1 MiB) to compare against the installed version; omit both to receive endpoint metadata (`status: "check_required"`). Live `curl` version checks and interactive TTY auto-upgrade prompts (with `cargo install rustport --locked` + `setup --refresh`) are automatically suppressed on `--json`, non-TTY streams, `--release-json -`, `--no-prompt`, and MCP `update` (which remains strictly offline-only).

```json
{
  "schema_version": 1,
  "tool": "rustport",
  "current_version": "0.3.2",
  "latest_version": "0.3.3",
  "status": "update_available",
  "update_available": true,
  "release_url": "<releases_page_url>/tag/v0.3.3",
  "releases_api_url": "<github_releases_latest_api>",
  "crates_io_api_url": "<crates_io_crate_api>",
  "check_command": "curl --proto '=https' --tlsv1.2 -fsSL <github_releases_latest_api> | rustport update --release-json - --json",
  "upgrade_commands": [
    "cargo install rustport --locked",
    "Download prebuilt binaries from <releases_page_url>"
  ]
}
```

## `setup --json`

Non-destructive standalone MCP config snippet and optional `SKILL.md` installer (`rustport setup [-a|--agent <ID|all>]... [-g|--global] [--mcp] [--plugin] [--skip-mcp] [--skip-plugin] [--copy|--symlink] [--refresh [--update-local-plugins]] [--all] [-l|--list] [-y|--yes] [--dry-run] [--force] [--no-prompt] [--json]`). Defaults to **project-level** scope (global with `-g`/`--global`). Never modifies existing user agent configuration files directly.

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | number | Always `1`. |
| `tool` | string | Always `"rustport"`. |
| `command` | string | Always `"setup"`. |
| `scope` | string | `"project"` (default) or `"global"` (`-g`/`--global`). |
| `config_dir` | string | Target snippet directory (`<cwd>/.rustport` or global `<config>/rustport`, `/` separators). |
| `marker_path` | string | Path to the one-time `onboarding_seen` marker file. |
| `dry_run` | boolean | True when no directories or files were written. |
| `mcp` | boolean | Whether standalone MCP snippets were selected. |
| `plugin` | boolean | Whether optional `SKILL.md` plugin files were selected. |
| `install_mode` | string | `"copy"` (default dedicated copy) or `"symlink"` (canonical `.agents/skills/rustport` + relative symlinks). Always present in JSON; applies when `plugin` is `true` (omitted in human output when `plugin` is `false`). |
| `items` | object[] | `{agent, label, kind, detected, snippet_path, target_hint, action, snippet}` per selected target/component (`kind` is `"mcp"` or `"plugin"`, `action` is `"would_write"`, `"written"`, `"would_symlink"`, `"symlinked"`, `"copied_fallback"`, `"skip_exists"`, `"already_configured"` for read-only native MCP detection, or `"already_installed"` for read-only plugin bundle / alternate skill path detection). In `"symlink"` mode without an active target owning `.agents/skills/rustport`, a synthetic `agent: "canonical"` item is emitted for `.agents/skills/rustport/SKILL.md`; `snippet_path` is the symlink directory path for `"would_symlink"`/`"symlinked"` and the `SKILL.md` (or detected native config/plugin) file path otherwise. |

Passing `-l`/`--list` with `--json` returns `{schema_version, tool, command, scope, agents}` where each entry holds `{agent, label, detected, plugin_installed, mcp_installed, mcp_snippet, skill_dir, target_hint}` across all 8 harnesses (`claude`, `gemini`, `codex`, `cursor`, `antigravity`, `opencode`, `hermes`, `generic`).

## `setup --refresh --json`

Scans already-installed `SKILL.md` files (canonical `.agents/skills/rustport/SKILL.md`, primary and alternate/legacy per-agent skill paths) and existing standalone MCP snippets across project/global scopes, updating only outdated files without creating new harness directories. Also validates managed canonical symlinks (`symlink_ok`) and performs strictly read-only detection of harness-managed plugin bundles (`external_plugin`) and native MCP configs (`native_mcp_ok`) without modifying user files.

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | number | Always `1`. |
| `tool` | string | Always `"rustport"`. |
| `command` | string | Always `"setup"`. |
| `mode` | string | Always `"refresh"`. |
| `scopes` | string[] | Scopes scanned (`["project", "global"]` by default, or `["global"]` with `-g`/`--global`). |
| `dry_run` | boolean | True when no files were modified. |
| `mcp` | boolean | Whether standalone MCP snippets were included in the refresh scan. |
| `plugin` | boolean | Whether installed `SKILL.md` plugin files were included in the refresh scan. |
| `updated_count` | number | Count of outdated files updated (or planned in `--dry-run`). Eligible local plugin bundles refreshed via `--update-local-plugins` transition from `external_outdated` to `updated` (or `would_update` in `--dry-run`) and increment `updated_count`. |
| `up_to_date_count` | number | Count of unblocked items already current or satisfied without modification (`up_to_date`, `symlink_ok`, `external_plugin`, or `native_mcp_ok` with no `blocked_reason`). Malformed or identity-mismatched manifests (`blocked_reason` present) are excluded. |
| `outdated_external_count` | number | Count of detected external harness plugin bundles whose `plugin.json` version is strictly older than the running binary (`action: "external_outdated"`). Excluded from `up_to_date_count`. |
| `items` | object[] | `{scope, agent, label, kind, path, action, blocked_reason?}` per discovered installation (`kind` is `"mcp"` or `"plugin"`; `action` is `"updated"`, `"would_update"`, `"up_to_date"`, `"symlink_ok"`, `"external_plugin"`, `"external_outdated"`, or `"native_mcp_ok"`). Optional `blocked_reason` is emitted when a read-only check or `--update-local-plugins` safety gate blocks mutation (`"marketplace_managed"`, `"remote_sync_managed"`, `"git_checkout"`, `"symlink_or_reparse_point"`, `"identity_mismatch"`, `"malformed_manifest"`, or `"write_locked"`). |

Example (`setup --refresh --update-local-plugins --dry-run --json` with a marketplace-managed block):

```json
{
  "schema_version": 1,
  "tool": "rustport",
  "command": "setup",
  "mode": "refresh",
  "scopes": ["project", "global"],
  "dry_run": true,
  "mcp": true,
  "plugin": true,
  "updated_count": 0,
  "up_to_date_count": 1,
  "outdated_external_count": 1,
  "items": [
    {"scope": "global", "agent": "antigravity", "label": "Antigravity", "kind": "plugin", "path": "/home/user/.gemini/config/plugins/rustport/plugin.json", "action": "external_outdated", "blocked_reason": "marketplace_managed"},
    {"scope": "global", "agent": "antigravity", "label": "Antigravity", "kind": "mcp", "path": "/home/user/.gemini/config/plugins/rustport/mcp_config.json", "action": "native_mcp_ok"}
  ]
}
```

## Monorepo workspace fields (`v0.3.3`, additive under `schema_version: 1`)

- **`scan --json`**: When a root `package.json` `"workspaces"` field or `pnpm-workspace.yaml` is discovered, an additive `"workspace"` object is emitted (omitted on single-project repositories so existing key sets remain unchanged):
  ```json
  "workspace": {
    "kind": "pnpm",
    "orchestrator": "turbo",
    "truncated": false,
    "members": [
      {
        "rel_path": "apps/web",
        "package_name": "@acme/web",
        "role": "WebFrontend",
        "detected_stacks": ["React (Web)"],
        "internal_deps": ["@acme/shared"]
      }
    ]
  }
  ```
  - `kind`: `"npm"` or `"pnpm"`.
  - `orchestrator`: `"turbo"`, `"nx"`, or `null` (read-only marker only).
  - `truncated`: `true` when more than `64` (`MAX_WORKSPACE_MEMBERS`) members matched and discovery truncated deterministically in lexicographical order.
  - `role`: `"WebFrontend"`, `"BackendApi"`, `"DesktopShell"`, or `"SharedLib"`.
- **`port --json` & MCP `port` (`workspace: Option<bool>`)**: Default `rustport port` remains single-crate (printing a concise `stderr` hint when `>= 2` workspace members are detected and `--no-workspace` is not set). When `--workspace` or `[workspace] mode = "multi"` in `rustport.toml` v2 is active, multi-crate mode scaffolds each member crate layout (`Cargo.toml`, starter entry file, and internal sibling dependency wiring under `crates/<slug>/`) without per-member source file lowering, and emits an additive `"workspace_crates"` array:
  ```json
  "workspace_crates": [
    {
      "rel_path": "apps/web",
      "package_name": "@acme/web",
      "crate_name": "web",
      "crate_dir": "crates/web",
      "role": "WebFrontend",
      "framework": "dioxus",
      "sibling_deps": ["shared"]
    }
  ]
  ```
  - `rel_path` (string): POSIX `/` workspace member path.
  - `package_name` (string | null): Discovered `package.json` `"name"`.
  - `crate_name` (string): Collision-safe, case-insensitive & `-`/`_`-unique Cargo package slug (`<= 64` bytes).
  - `crate_dir` (string): Relative scaffold directory (`crates/<crate_name>`).
  - `role` (string): `"WebFrontend"`, `"BackendApi"`, `"DesktopShell"`, or `"SharedLib"`.
  - `framework` (string | null): Resolved target framework (`null` for `SharedLib`).
  - `sibling_deps` (string[]): Sorted internal sibling crate names wired via `{ path = "../<dep>" }`.

## MCP structuredContent

`rustport mcp` tool results include `structuredContent` whenever the tool
text is a JSON object (scan, port, status, verify, update, doctor, frameworks). It is the same
object as the CLI JSON above, and `schema_version: 1` is guaranteed: an
object without the marker gains it as the first key. Other convert tools (`convert_jsx`, `convert_sfc`) return
Rust source text only and have no `structuredContent`; `convert_html` returns a `schema_version: 1` JSON envelope (see below). All MCP tool outputs enforce a cumulative `32 KiB` (`32_768` bytes) cap: when a JSON tool payload exceeds `32 KiB` even after compact serialization, file and diagnostic arrays are deterministically truncated from the tail and additive `output_truncated` (boolean `true`) and `truncated_files_count` (number of dropped array entries across file and diagnostic arrays) fields are added to both text and `structuredContent`. The MCP server also advertises `prompts` (`prompts/list`, `prompts/get`) with built-in dry-run-first workflows (`port-project`, `continue-port`).

## Exit codes

| Code | Meaning | Agent action |
|---|---|---|
| `0` | Success. | Parse JSON stdout and proceed. |
| `1` | Runtime error (I/O failure, `doctor` check failure, or `verify --strict` drift). | Log stderr / inspect `verify` JSON, fix drift or permissions, stop. |
| `2` | Usage error or safety block (traversal, system dir, source/output overlap, symlink root, oversize convert input, malformed resume state, malformed `rustport.toml`). | Do not bypass or retry blindly; fix arguments. |

When selective porting flags (`--only <GLOB>` / `--file <PATH>`, or MCP `port`
`only` / `file` parameters) are supplied, non-matching UI files are recorded in
`skipped_with_reason` with reason `"filtered_by_only"`.

Errors (and optional one-line `hint:` suggestions on exit code `2`) go to stderr;
JSON is only emitted on success with zero ANSI escape sequences, so a non-zero
exit never carries a partial JSON object on stdout.

## MCP `convert_html` Response Envelope (`schema_version: 1`)

MCP `convert_html` returns a structured JSON object (automatically populated into `structuredContent` and bounded under the `32 KiB` MCP cap, with `warnings` registered in `priority_arrays`). CLI `convert-html` continues writing raw generated code directly to stdout.

```json
{
  "schema_version": 1,
  "framework": "leptos",
  "mode": "snippet",
  "code": "view! {\n    <button class=\"sb-item\" type=\"button\">\"Home\"</button>\n}\n",
  "warnings": [
    "interactive: 1 unwired interactive element(s) (1 <button>) lack event handlers"
  ]
}
```

| Field | Type | Meaning |
| --- | --- | --- |
| `schema_version` | number | `1`. |
| `framework` | string | Resolved target id (`dioxus`, `leptos`, `yew`, `egui`, `iced`, `slint`). |
| `mode` | string | Requested output mode (`component` or `snippet`). |
| `code` | string | Generated Rust or Slint UI source code. |
| `warnings` | string[] | Deterministic diagnostics (capped at 64 entries): accessibility gaps, unwired interactive elements, static `active` class hints, desktop `mode`/`interactive` no-op notes, native GUI `lowering_losses`, and undefined CSS classes when stateless `known_classes` (`<= 1,024` entries, `<= 128` chars) is supplied. |
