# Proposal: v0.3.3 Interactive Native GUI, Slint Emitter, Monorepo Workspaces & Hybrid Plugin Refresh

## Why

`v0.3.1` introduced the unified Two-Tier Native GUI IR (`src/gui_ir.rs`) and pure-`std` `egui`/`iced` emitters, and `v0.3.2` added read-only native MCP detection across 8 agent harnesses including Hermes Agent. Real-world usage and dogfooding surfaced four concrete gaps that block smoother end-to-end porting and daily CLI upgrades:

1. **Static native GUI handlers & noisy disabled widgets**: `egui` and `iced` modules currently emit `// TODO(rustport):` stubs even for trivial literal/toggle `onClick` state setters (e.g., `setView("dashboard")`, `setDarkMode(!darkMode)`), emit redundant click blocks on statically `disabled` buttons, and render bare text placeholders for `<img>` elements.
2. **Slint lacks a real emitter**: `slint` still only generates `src/ui_hints.rs` diagnostics and an inline `slint::slint!` stub instead of lowering `GuiDocument` into idiomatic `.slint` components wired via a single standard `build.rs` + `ui/app.slint` layout.
3. **Monorepos collapse into single-crate scaffolds**: Multi-package repositories (`package.json` `"workspaces"`, `pnpm-workspace.yaml`) currently fall back to a flat 1-level scan and emit a single `Cargo.toml` instead of offering an explicit multi-crate Cargo `[workspace]` with per-member crates and `rustport.toml` v2 overrides.
4. **False `up_to_date` on outdated external plugins**: `rustport setup --refresh` (also triggered by `rustport update`) treats harness-managed plugin bundles such as `~/.gemini/config/plugins/rustport/plugin.json` as read-only `external_plugin` and counts them in `up_to_date_count` without checking `"version"`, misleading users into thinking their Antigravity plugin updated when it is still on an older release.

## What Changes

- **Hybrid External Plugin Refresh (`src/setup.rs`, `src/update.rs`, `src/completions.rs`)**: Read-only semver comparison on `external_plugin` manifests (`external_outdated` instead of false `up_to_date`) plus an opt-in `--update-local-plugins` flag (and TTY-only interactive `[y/N]` prompt during `rustport update`) to atomically refresh local unmanaged Antigravity plugin bundles while hard-blocking marketplace-managed plugins, `.git` checkouts, symlinks/reparse points, and keeping `mcp_config.json` read-only.
- **Native GUI Interactive Lowering & Cleaner Emission (`src/gui_ir.rs`, `src/gui_emit.rs`)**: Lower top-level React `useState` / Vue `ref` declarations into typed `*State` fields (`egui`/`iced`) and type-checked deterministic literal/toggle `onClick` setters into runnable Rust / `Message::update` arms; suppress redundant click TODOs on statically `disabled` buttons; include minor `egui_extras`/`TextureHandle` comment hints for `<img>`.
- **Slint Native GUI Emitter (`src/gui_emit.rs`, `src/templates.rs`, `src/porter/`, `src/verify.rs`)**: Add `NativeGuiTarget::Slint` using one consistent standard Slint layout (`build.rs` with `slint-build = "1.9"` + `ui/app.slint` + `slint::include_modules!()`, plus `ui/converted/*.slint` when UI components are converted), with single-pass Slint `\{...}` escaping, reserved-keyword & `-`/`_` identifier sanitization, and pure-`std` `verify` auditing.
- **Monorepo Workspaces & `rustport.toml` v2 (`src/scanner.rs`, `src/config.rs`, `src/porter/`, `src/templates.rs`, `src/mcp.rs`)**: Bounded read-only discovery of `package.json` `"workspaces"` and `pnpm-workspace.yaml` (with `turbo.json`/`nx.json` detected as metadata markers only), explicit opt-in multi-crate Cargo workspace scaffolding (`--workspace` / `[workspace] mode = "multi"`, default single-crate with automatic discovery hint), internal sibling `{ path = "../<crate>" }` wiring, and backward-compatible `rustport.toml` v2 (`config_version = 2`, opt-in target-crate `edition = "2021" | "2024"`).

## Capabilities

### Modified Capabilities
- `native-gui-lowering`: Extend `egui`/`iced` lowering with interactive state fields, type-checked deterministic literal/toggle `onClick` lowering, cleaner `disabled` button emission, `<img>` texture hints, and additive `.slint` artifact tracking in `PORTING_STATE.json`.

### New Capabilities
- `hybrid-external-plugin-refresh`: Read-only semver drift detection (`external_outdated`) and opt-in atomic refresh (`--update-local-plugins`) for local unmanaged harness plugin bundles.
- `slint-native-gui-emitter`: Target-agnostic `GuiDocument` emission to one standard `build.rs` + `ui/app.slint` (+ `ui/converted/*.slint`) layout with interpolation-safe escaping and pure-`std` `verify` auditing.
- `monorepo-workspaces-and-config-v2`: Bounded monorepo workspace discovery, explicit multi-crate Cargo workspace generation, and `rustport.toml` v2 schema (`config_version = 2`).

## Impact & Standing Invariants

- **Zero external dependencies**: `Cargo.lock` remains 1 package (`rustport`), pure-`std`.
- **Zero `unsafe` & isolated `Command`**: No `unsafe` blocks in `src/`; `std::process::Command` stays strictly isolated to `src/update.rs`.
- **Additive `schema_version: 1` vs `config_version = 2`**: JSON envelopes (`PORTING_MANIFEST.json`, `PORTING_STATE.json`, CLI/MCP JSON outputs) remain strictly additive `schema_version: 1`; `config_version = 2` applies only to `rustport.toml`.
- **MSRV `1.70`**: The `rustport` CLI crate keeps `edition = "2021"` and MSRV `1.70`; `edition = "2024"` (requiring `rustc >= 1.85`) and `slint = "1.9"` apply strictly to generated target crates.
