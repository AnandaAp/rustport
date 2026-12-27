# monorepo-workspaces-and-config-v2 Specification

## Purpose

Define bounded monorepo workspace discovery, explicit opt-in multi-crate Cargo workspace scaffolding, and backward-compatible `rustport.toml` v2 configuration (including opt-in target-crate Rust edition selection).

## Requirements

### Requirement: Bounded Monorepo Workspace Discovery

The system MUST detect package membership read-only from root `package.json` `"workspaces"` and `pnpm-workspace.yaml` (detecting `turbo.json` and `nx.json` as read-only `orchestrator` metadata markers only) without following symlinks/junctions/reparse points, bound traversal depth to `4` skipping `node_modules`/`.git`, sort members lexicographically, classify discovered members (`WebFrontend`, `BackendApi`, `DesktopShell`, `SharedLib`) up to a hard cap of `MAX_WORKSPACE_MEMBERS = 64` (setting `workspace.truncated = true` with a warning when exceeded), and expose additive `workspace` metadata in `scan --json` under `schema_version: 1`.

#### Scenario: pnpm monorepo with web, api, and shared packages is discovered
- **WHEN** `rustport scan --json` runs on a repo with `pnpm-workspace.yaml`, `apps/web` (React), `apps/api` (Express), and `packages/shared` (TS lib)
- **THEN** the report includes `workspace.kind = "pnpm"` and all 3 classified members under `schema_version: 1`

#### Scenario: Monorepo exceeding 64 members truncates deterministically with warning
- **WHEN** a workspace manifest matches more than `64` member packages
- **THEN** discovery retains the first `64` lexicographically sorted members, sets `workspace.truncated = true`, and emits a warning without crashing

### Requirement: Explicit Multi-Crate Cargo Workspace Scaffolding

The system MUST keep single-crate scaffolding as the default `rustport port` behavior (emitting a concise `stderr` hint when `>= 2` workspace members are detected and `--no-workspace` is not set), MUST scaffold a root `[workspace]` `Cargo.toml` with per-member crates under `crates/<slug>/`, collision-resistant & case-insensitive unique crate slugs, and internal sibling `{ path = "../<slug>" }` dependencies ONLY when `--workspace` or `[workspace] mode = "multi"` is active, MUST reject `--workspace` + `--no-workspace` together with exit code `2`, and MUST expose optional `workspace: Option<bool>` in the MCP `port` tool schema.

#### Scenario: Default port on a monorepo stays single-crate and prints a hint
- **WHEN** `rustport port --source ./mono --target ./out` runs without `--workspace` and without `mode = "multi"`
- **THEN** the system scaffolds a single-crate project matching `v0.3.2` behavior and prints a hint suggesting `--workspace`

#### Scenario: Opt-in --workspace scaffolds multi-crate Cargo workspace with collision-safe slugs
- **WHEN** `rustport port --source ./mono --target ./out --workspace` runs on a monorepo containing `apps/api` and `packages/api`
- **THEN** the system generates a root `[workspace]` `Cargo.toml` with distinct case-insensitive unique slugs (`crates/apps_api/` and `crates/packages_api/`) and wires internal sibling `{ path = "../..." }` dependencies

### Requirement: Backward-Compatible rustport.toml v2 and Target-Crate Scaffold Edition

The system MUST accept all `v1` flat keys unchanged with zero warnings while supporting additive `config_version = 2`, target-crate `edition = "2021" | "2024"` (default `"2021"`, emitting a note/warning that `edition = "2024"` requires `rustc >= 1.85`), `[workspace]` (`mode = "single" | "multi"`, `shared_crate`), and `[workspace.members."<rel_path>"]` tables (`framework`, `crate_name`) under precedence `CLI > member > [workspace] > root > v1`, normalizing member keys to POSIX `/`, rejecting traversal paths (`..`, `\`, absolute, drive letters), duplicate headers, and invalid crate names with exit code `2`, and warning to `stderr` only on unknown keys.

#### Scenario: Opt-in edition 2024 applies strictly to generated scaffold Cargo.toml
- **WHEN** `rustport.toml` specifies `config_version = 2` and `edition = "2024"`
- **THEN** generated scaffold `Cargo.toml` files emit `edition = "2024"` while the `rustport` CLI itself stays `edition = "2021"` (MSRV `1.70`)

#### Scenario: Traversal key in workspace.members is rejected with exit code 2
- **WHEN** `rustport.toml` contains `[workspace.members."../escape"]` or `[workspace.members."apps\\web"]`
- **THEN** config loading fails with exit code `2` before any scaffold files are written

### Requirement: Custom Mapping Tables in rustport.toml v2
The system MUST parse `[mappings.components]`, `[mappings.attributes]`, and `[mappings.gui_tags]` by splitting on the first unquoted `=` and decoding quoted LHS keys via `parse_string()`, enforce `MAX_MAPPING_ENTRIES = 256` and `128`-char limits, reject control/BiDi chars, invalid syntax, forbidden tags, or canonicalized duplicates with exit code `2`, and warn when non-empty `[mappings.*]` tables are used with `config_version < 2`.

#### Scenario: Quoted special-character keys parse inside mappings.attributes
- **WHEN** `rustport.toml` sets `config_version = 2` and defines `[mappings.attributes]` with `"xlink:href" = "href"`, `'v-bind:class' = "class"`, and `"UiButton.variant" = "data-variant"`
- **THEN** config loading succeeds with zero new warnings and stores each rule under its exact lookup tier

#### Scenario: Exceeding global MAX_MAPPING_ENTRIES cap fails with exit code 2
- **WHEN** a `rustport.toml` file defines more than `256` total entries combined across `[mappings.components]`, `[mappings.attributes]`, and `[mappings.gui_tags]`
- **THEN** config loading fails with exit code `2` naming the `256` cap and offending line number before any files are written

#### Scenario: Forbidden tags, control/BiDi escapes, and invalid Component.attr shapes fail with exit code 2
- **WHEN** `[mappings.gui_tags]` maps from `script` or `html`, a quoted key decodes to a control or BiDi character, or `[mappings.attributes]` uses `"A.B.c"` or `"UiButton."`
- **THEN** config loading rejects the rule with exit code `2` and reports the offending line number

#### Scenario: Canonicalized duplicate mapping key fails fast with line number
- **WHEN** `[mappings.gui_tags]` defines both `UiButton = "button"` and `uibutton = "span"`, or `[mappings.attributes]` defines both `"UiButton.rawBody"` and `"UiButton.rawbody"`
- **THEN** config loading rejects the shadowed duplicate with exit code `2` reporting the offending line number

#### Scenario: Using mappings with config_version < 2 emits non-fatal warning
- **WHEN** a `rustport.toml` file defines non-empty `[mappings.components]` entries without setting `config_version = 2`
- **THEN** config loading succeeds and emits a non-fatal `stderr` warning recommending `config_version = 2`, while valid v1 files without `[mappings.*]` emit no new warnings
