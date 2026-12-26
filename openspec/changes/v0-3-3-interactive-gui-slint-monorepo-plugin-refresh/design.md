# Design: v0.3.3 Interactive Native GUI, Slint Emitter, Monorepo Workspaces & Hybrid Plugin Refresh

## 1. Hybrid External Plugin Version Check & Opt-In Local Refresh (Section 1 / PR #1)

### 1.1 Read-Only Version Detection (`external_outdated`)
- Reuse existing symbols: `MAX_REFRESH_FILE_BYTES: u64 = 1024 * 1024` (`src/setup.rs`), `crate::json::parse`, and `crate::update::SemVer::parse` + `Ord` (`src/update.rs`).
- Resolve home directory cross-platform via existing `resolve_home_dir()` (`HOME`, then `USERPROFILE` on Windows, with `HOMEDRIVE`+`HOMEPATH` fallback).
- When `find_existing_external_plugin` locates a harness plugin manifest (e.g., `~/.gemini/config/plugins/rustport/plugin.json`), read bounded by `MAX_REFRESH_FILE_BYTES` and parse top-level `"name"` and `"version"` (both must be JSON strings):
  - If `"name" != "rustport"`, JSON is malformed, file exceeds `MAX_REFRESH_FILE_BYTES`, or `"version"` fails `SemVer::parse`: fail closed to read-only `"external_plugin"` with `blocked_reason: Some("malformed_manifest")` (or `"identity_mismatch"`), without guessing or panicking.
  - Compare `installed_semver.cmp(&current_semver)` (`CARGO_PKG_VERSION`):
    - `Ordering::Less`: emit action `"external_outdated"` (excluded from `up_to_date_count`, counted in additive `SetupRefreshReport::outdated_external_count: usize`).
    - `Ordering::Equal | Ordering::Greater`: keep action `"external_plugin"` (counted in `up_to_date_count`).
- **Additive `SetupRefreshReport` JSON contract (`schema_version: 1`)**:
  - Top-level additive field: `outdated_external_count: usize`.
  - Per-entry additive optional field: `blocked_reason: Option<&'static str>` with closed values: `"marketplace_managed"`, `"remote_sync_managed"`, `"git_checkout"`, `"symlink_or_reparse_point"`, `"identity_mismatch"`, `"malformed_manifest"`, `"write_locked"`.

### 1.2 Opt-In Local Bundle Refresh (`--update-local-plugins`)
- **CLI & Prompt Contract (`src/main.rs`, `src/setup.rs`, `src/update.rs`, `src/completions.rs`)**:
  - `--update-local-plugins` requires `--refresh` (passing it without `--refresh` exits with code `2`).
  - With `--dry-run`: runs all safety gates and reports `"would_update"` (or `"external_outdated"` + `blocked_reason`) without writing any file.
  - With `--json`: never prints prompts to `stdout`; all interactive prompts go strictly to `stderr`.
  - In `rustport update`: prompt `[y/N]` ONLY when `stdin` & `stderr` are TTYs and `--no-prompt`/`--json` are not set; on non-TTY, EOF, or `n`/`N`, stay read-only (`external_outdated`) and exit `0`.
  - No `std::process::Command` is ever invoked during plugin refresh (`Command` remains strictly isolated to `src/update.rs`'s binary upgrade flow).
- **Mandatory Fail-Closed Safety Gates** (any failure leaves all files untouched and reports `"external_outdated"` + `blocked_reason`):
  1. **Canonical path validation**: Reject any path from external JSON (`plugins.rustport.installedFrom`) or candidate bundle root that is relative, contains `..`, uses UNC/device prefixes (`\\?\`, `\\.\`, `//`), or resolves outside the user's known plugin root (`~/.gemini/config/plugins/rustport`).
  2. **Not marketplace-managed**: Read `~/.gemini/config/config.json` and `~/.gemini/config/remote_plugin_sync_state.json` (each bounded by `MAX_REFRESH_FILE_BYTES`). Missing files are treated as "not managed"; malformed JSON fails closed (`"malformed_manifest"`). Block if `config.json` has a non-empty `plugins.rustport.installedFrom` (`"marketplace_managed"`) or `remote_plugin_sync_state.json` has a `plugins.rustport` entry (`"remote_sync_managed"`).
  3. **Not a git checkout or symlink/reparse point**: Block if `<bundle_dir>/.git` exists (directory or worktree file -> `"git_checkout"`). Validate every ancestor component up to the bundle root AND every leaf target file via `validate_config_dir_no_symlink` + Windows `FILE_ATTRIBUTE_REPARSE_POINT` check (`"symlink_or_reparse_point"`).
  4. **Identity & no-downgrade**: Require `"name" == "rustport"` and `installed_version < CARGO_PKG_VERSION`.
- **Single-Source Write Surface & Atomicity**:
  - Define one constant `LOCAL_PLUGIN_REFRESH_FILES: &[&str] = &["plugin.json", "skills/rustport/SKILL.md", "AGENTS.md", "README.md", "commands/update.md", "commands/update.toml"]` in `src/setup.rs` (update optional docs/commands only if already present in the bundle; `mcp_config.json` is **never** opened for write).
  - Write each file via `write_or_plan_file` backed by `safety::open_staged_write_nofollow` (temp file in the same verified directory + atomic replace). On Windows `ERROR_ACCESS_DENIED` / `ERROR_SHARING_VIOLATION`, clean up the temp file, leave the prior file intact, report `"write_locked"` without corrupting existing files, and allow idempotent re-run.
  - Print a concise `stderr` hint to restart/reload Antigravity Desktop if its UI caches the previous manifest version.

## 2. Native GUI Interactive State & `onClick` Lowering (Section 2 / PR #2)

### 2.1 Deterministic Setter Recognition & Type-Safety Invariant (`src/gui_ir.rs`)
- Define explicit closed IR types:
  ```rust
  pub enum StateLiteral { Bool(bool), Int(i64), Float(f64), String(String) }
  pub enum DeterministicEffect {
      SetLiteral { slot_ident: String, value: StateLiteral },
      ToggleBool { slot_ident: String },
  }
  ```
- Extend `ActionSignature` with `pub deterministic_effect: Option<DeterministicEffect>`.
- **Type-Safety Invariant**: Before setting `deterministic_effect: Some(...)`, verify that `slot_ident` matches an extracted `StateSlot::ident` AND that the effect type matches `StateSlot::value_type` (`ToggleBool` requires `StateValueType::Bool`; `SetLiteral` variant must match `Bool`/`Int`/`Float`/`String`). Any mismatch or unresolved identifier MUST degrade to `deterministic_effect: None` and record a `LoweringLoss` entry rather than emitting uncompilable Rust/Slint.
- **Bounded `O(n)` Extraction Scope**: Extract `useState` (`const [x, setX] = useState(init)` or `useState<T>(init)`) and Vue `<script setup>` `ref(init)` strictly at top-level component scope; skip nested helper functions, shadowed identifiers, destructured aliases, and non-literal initializers (function calls, objects, arrays).

### 2.2 Cleaner `egui` & `iced` Emission (`src/gui_emit.rs`)
- **Locked Rust Types for `StateValueType`**: `Bool -> bool`, `Int -> i64`, `Float -> f64`, `String -> String`.
- **`egui` (`eframe 0.31`)**: Emit typed fields on `*State` initialized in `Default`; emit concrete mutations (`self.<slot> = <literal>;` or `self.<slot> = !self.<slot>;`) inside `if response.clicked() { ... }`. Fall back to `// TODO(rustport):` when `deterministic_effect` is `None`.
- **`iced 0.13`**: Emit typed fields on the view struct, derive `PascalCase` `Message` enum variants from `ActionSignature::ident` with deterministic `_2`/`_3` collision suffixing, and emit concrete mutations in `update()` returning `Task::none()`.
- **Disabled buttons**: Detect static boolean `disabled` attributes only (dynamic expressions keep handlers). When a button is statically `disabled` and has no custom click handler, omit the redundant `if response.clicked() { // TODO(rustport): ... }` block.
- **Image hints (minor improvement)**: For `LeafKind::Image { src, alt }`, emit a single-line escaped `// TODO(rustport): load texture via egui_extras::install_image_loaders / TextureHandle` comment alongside the fallback frame.

## 3. Slint Native GUI Emitter (Section 2 / PR #2)

### 3.1 Single Standard Slint Layout (`build.rs` + `ui/app.slint`)
- Add `NativeGuiTarget::Slint` in `src/gui_emit.rs` (update module doc comments in `src/gui_emit.rs` to cover `Egui`, `Iced`, and `Slint`).
- **One Consistent Layout (No Dual-Layout Branching)**:
  - For every `--framework slint` scaffold, ALWAYS emit `build.rs` calling `slint_build::compile("ui/app.slint").unwrap()`, `ui/app.slint` exporting `AppWindow`, `[dependencies] slint = "1.9"` + `[build-dependencies] slint-build = "1.9"` in `Cargo.toml`, and `slint::include_modules!();` in `src/main.rs`.
  - When UI files lower into Slint components: emit `ui/converted/<module>.slint` and import them into `ui/app.slint` in deterministic lexicographical order using POSIX `/` separators (never `\` on Windows).
  - When 0 UI files are converted: `ui/app.slint` is a minimal starter `AppWindow` (no inline `slint::slint!` fallback branch).
  - During `rustport port --resume`: preserve existing `ui/app.slint` unless `--force` is passed (consistent with `src/main.rs` preservation).
  - Keep `src/ui_hints.rs` additive when `.qml`/`.ui`/Tk hint sources exist.
  - Document in `verify`/doctor notes that `slint = "1.9"` + native libs (`fontconfig`/`freetype`/`xkbcommon` on Linux) are *target crate* build prerequisites, distinct from `rustport`'s MSRV `1.70`.

### 3.2 Slint Mapping, Escaping & Pure-`std` `verify` Auditing
- `LayoutNode` maps to `VerticalLayout`, `HorizontalLayout`, `GridLayout` (`Row { ... }`), `ScrollView`, `Rectangle`, `Text`, `Button`, `LineEdit` (`text <=> root.field`), `CheckBox` (`checked <=> root.flag`), and `Image`.
- `StateSlot` maps to `in-out property <string|bool|int|float> <ident>: <literal>;`.
- `ActionSignature` maps to `callback on_<action>();` or inline `root.<slot> = ...;` for type-checked `DeterministicEffect`.
- **Single-Pass `escape_slint_string()`**: Iterate char-by-char in one pass: strip control chars (`\0` etc.) and BiDi/zero-width overrides; escape `\` -> `\\`, `"` -> `\"`, `\n` -> `\n`, `\r` -> `\r`, `\t` -> `\t`; neutralize `\{` so literal `\{expr}` and `\\{expr}` never trigger Slint interpolation.
- **`sanitize_slint_ident()`**: Handle empty strings (`item`), leading digits (`_` prefix), full Slint reserved keyword list (`root`, `parent`, `self`, `component`, `export`, `import`, `global`, `property`, `callback`, `in`, `out`, `in-out`, `private`, `pure`, `if`, `else`, `for`, `return`, `true`, `false`, `animate`, `states`, `transitions`), and Slint's `-`/`_` identifier equivalence (`foo-bar` == `foo_bar`) with deterministic deduplication.
- **`PORTING_STATE.json` & `verify` (`src/verify.rs`, `src/porter/state.rs`)**:
  - Track `ui/converted/<module>.slint`, `ui/app.slint`, and `build.rs` additively under `schema_version: 1` so `--resume` and `verify` do not report missing `.rs` files for Slint targets.
  - Pure-`std` `verify` audit on `ui/**/*.slint` (no external Slint binary): reuse `check_no_symlink_components` + `is_reparse_or_symlink`, bound recursion depth and file count, match exact lowercase `.slint` suffix, and run a pure-`std` lexical check confirming balanced `{}` outside string/comment literals and zero unescaped `\{` interpolation injections.

## 4. Monorepo Workspaces & `rustport.toml` v2 (Section 3 / PR #3)

### 4.1 Bounded Workspace Discovery (`src/scanner.rs`)
- Discover package membership read-only without following symlinks/junctions/reparse points:
  - Root `package.json` `"workspaces"` (array or `{"packages": [...]}`)
  - `pnpm-workspace.yaml` (`packages:` glob list with `!` exclusions)
- Detect `turbo.json` and `nx.json` strictly as read-only metadata markers (`orchestrator: Option<"turbo" | "nx">`) — do NOT write bespoke pipeline/Nx parsers.
- Bound directory traversal (max depth `4`, skip `node_modules` and `.git`, reject `..` and symlinks/reparse points, sort lexicographically for cross-OS determinism).
- Classify each member (`WebFrontend`, `BackendApi`, `DesktopShell`, `SharedLib`) and cap at `MAX_WORKSPACE_MEMBERS = 64`: if more than 64 members exist, deterministically truncate at 64, set `workspace.truncated = true`, and emit a `stderr`/report warning (never crash).
- Expose additive `workspace` object in `ScanReport` (`scan --json`, `schema_version: 1`).

### 4.2 Explicit Multi-Crate Cargo Workspace Scaffolding (`src/porter/`, `src/templates.rs`, `src/mcp.rs`)
- **Explicit Opt-In (Zero-Surprise Default)**:
  - Default `rustport port` ALWAYS generates a single-crate project (100% backward-compatible with `v0.3.2`).
  - Multi-crate Cargo workspace (`[workspace]` root `Cargo.toml` + `crates/<slug>/`) is generated ONLY when `--workspace` is passed or `[workspace] mode = "multi"` is set in `rustport.toml`.
  - `--workspace` and `--no-workspace` are mutually exclusive (exit code `2`).
  - When `rustport port` runs in default single-crate mode on a repo where `scan` discovered `>= 2` workspace members (and `--no-workspace` was not passed), print a concise `stderr` hint suggesting `--workspace` or `mode = "multi"`.
  - Add optional `workspace: Option<bool>` parameter to the `port` tool schema in `src/mcp.rs`.
- **Collision-Resistant Crate Naming & Sibling Dependencies**:
  - Derive deterministic crate slugs; disambiguate colliding basenames (`apps_api` vs `packages_api`) and scoped package names (`@scope/ui` vs `@other/ui`), enforcing case-insensitive uniqueness across all discovered members (preventing Windows/macOS collisions like `Apps/Web` vs `apps/web`).
  - Detect internal sibling package references (`workspace:*` or matching sibling `package.json` `"name"`) and wire `<dep> = { path = "../<slug>" }` in member `Cargo.toml` + document the dependency graph in `PORTING_PLAN.md`.

### 4.3 `rustport.toml` v2 (`src/config.rs`)
- **Schema Delta on `Config`**:
  - Preserve existing v1 fields (`framework`, `copy_assets`, `max_files`, `exclude`, `warnings`, `path`) with zero warnings on v1 files.
  - Add `config_version: u8` (default `1`; accepts `1` or `2`), `edition: String` (`"2021"` or `"2024"`, default `"2021"`), `workspace: Option<WorkspaceConfig>` (`mode: "single" | "multi"`, `shared_crate: Option<String>`), and `workspace_members: BTreeMap<String, MemberConfig>` (`framework: Option<String>`, `crate_name: Option<String>`).
- **Precedence**: CLI flags > `[workspace.members."<rel_path>"]` > `[workspace]` > root v2 keys > root v1 keys > defaults.
- **Hand-Rolled Parser Safety Bounds**: Stay within `MAX_CONFIG_BYTES = 64 KiB` and `MAX_CONFIG_LINES = 2000`. Support quoted dotted headers (`[workspace.members."apps/web"]`), preserve `#` inside quoted strings while stripping trailing unquoted comments, reject duplicate table headers and invalid `config_version`/`edition`/`mode` values with exit code `2`, and emit `stderr`-only warnings for unknown keys.
- **Path-Key Normalization & MSRV Guardrail**: Normalize member keys to canonical POSIX `/` relative paths (strip leading `./`; reject `\`, `..`, absolute paths, drive letters `C:`, trailing `/`) and validate `crate_name` as a safe Cargo identifier. `edition = "2024"` applies strictly to generated target crates (never `rustport` itself) and emits a preflight note/warning when targeting `edition = "2024"` (`rustc >= 1.85` required).
