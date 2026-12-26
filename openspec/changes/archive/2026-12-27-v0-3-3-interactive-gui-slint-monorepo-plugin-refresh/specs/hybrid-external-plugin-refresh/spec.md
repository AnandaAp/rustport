# hybrid-external-plugin-refresh Specification

## Purpose

Define read-only semver drift detection and opt-in atomic refresh for local unmanaged harness plugin bundles (such as Antigravity `~/.gemini/config/plugins/rustport/`) without mutating marketplace-managed plugins or user MCP configs.

## ADDED Requirements

### Requirement: Read-Only Semver Drift Detection on External Plugins

The system MUST parse `"name"` and `"version"` read-only (bounded by `MAX_REFRESH_FILE_BYTES`) from detected harness plugin manifests (e.g., `plugin.json`) using `crate::json::parse` and `crate::update::SemVer::parse` (`Ord`) during `setup --refresh`, reporting action `"external_outdated"` (excluded from `up_to_date_count` and counted in additive `outdated_external_count`) whenever `"name" == "rustport"` and installed version is strictly older than `CARGO_PKG_VERSION`, and failing closed to `"external_plugin"` with `blocked_reason` on malformed or mismatched manifests.

#### Scenario: Outdated Antigravity plugin reports external_outdated instead of up_to_date
- **WHEN** `~/.gemini/config/plugins/rustport/plugin.json` contains `"name": "rustport"` and `"version": "0.3.1"` while the running binary is `0.3.3`
- **THEN** `rustport setup --refresh --dry-run --json` reports action `"external_outdated"`, increments `outdated_external_count`, and does NOT count the item in `up_to_date_count`

#### Scenario: Current Antigravity plugin reports external_plugin
- **WHEN** `~/.gemini/config/plugins/rustport/plugin.json` matches `CARGO_PKG_VERSION`
- **THEN** `rustport setup --refresh --dry-run` reports action `"external_plugin"` and counts it in `up_to_date_count`

#### Scenario: Malformed plugin.json fails closed read-only
- **WHEN** `plugin.json` contains invalid JSON or a non-semver `"version"`
- **THEN** `rustport setup --refresh` does not panic or mutate files and records `blocked_reason: "malformed_manifest"`

### Requirement: Opt-In Atomic Refresh for Local Unmanaged Plugin Bundles

The system MUST only modify a detected local plugin bundle when `--update-local-plugins` is explicitly supplied with `--refresh` (or confirmed `[y/N]` on `stderr` in a TTY during `rustport update`; non-TTY/EOF defaults to `N`), MUST validate canonical paths (rejecting relative, `..`, UNC/device prefixes, and out-of-root paths), MUST hard-block mutation if the plugin is marketplace-managed (`config.json` `installedFrom` or `remote_plugin_sync_state.json`), inside a `.git` checkout, or behind any symlink/Windows reparse point, MUST write only the fixed `LOCAL_PLUGIN_REFRESH_FILES` list via staged no-follow atomic writes without `std::process::Command`, and MUST leave `mcp_config.json` strictly read-only.

#### Scenario: Local unmanaged plugin updates atomically when opted in
- **WHEN** `rustport setup --refresh --update-local-plugins` runs against a non-marketplace, non-git, non-symlink `~/.gemini/config/plugins/rustport/` on an older version
- **THEN** the system atomically updates `plugin.json` and `skills/rustport/SKILL.md` (plus present `AGENTS.md`, `README.md`, `commands/update.md`, `commands/update.toml`), leaves `mcp_config.json` untouched, and reports action `"updated"`

#### Scenario: Marketplace-managed plugin is never mutated even with --update-local-plugins
- **WHEN** `rustport` has a non-empty `installedFrom` entry in `~/.gemini/config/config.json` or an entry in `~/.gemini/config/remote_plugin_sync_state.json`
- **THEN** `rustport setup --refresh --update-local-plugins` leaves all files untouched and reports `"external_outdated"` with `blocked_reason: "marketplace_managed"` or `"remote_sync_managed"`

#### Scenario: Symlink or Windows reparse point blocks refresh
- **WHEN** any ancestor directory or target file inside `~/.gemini/config/plugins/rustport/` is a symlink or Windows reparse point
- **THEN** `rustport setup --refresh --update-local-plugins` leaves all files untouched and reports `blocked_reason: "symlink_or_reparse_point"`

#### Scenario: --update-local-plugins without --refresh is rejected
- **WHEN** a user invokes `rustport setup --update-local-plugins` without `--refresh`
- **THEN** the CLI rejects the invocation with exit code `2`
