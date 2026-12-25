# native-gui-lowering Specification

## Purpose

Define the behavioral contract for lowering standalone HTML, JSX/TSX, and SFC user interfaces through a target-agnostic intermediate representation into pinned `eframe 0.31` (`egui`) and `iced 0.13` Rust modules while preserving single-file snippet behavior and additive state compatibility.

## Requirements

### Requirement: Multi-Input UI Ingestion into Target-Agnostic Representation

The system MUST accept standalone `.html` files (including allowlisted inline `style=""` layout properties, bounded `<style>` and `<script>` summaries, and `on*` event attributes), JSX/TSX components, and SFC files, lowering them into a closed two-tier representation separating layout topology from state slots and action signatures.

#### Scenario: Standalone HTML with inline styles and onclick lowers to IR
- **WHEN** a standalone `.html` file contains `<div style="display:flex; gap:12px"><button onclick="submitForm()">Save</button></div>`
- **THEN** the system lowers the container into a horizontal layout node with `12.0` spacing and records `submit_form` as an action signature without target-specific fields

#### Scenario: JSX component with state and handler lowers to IR
- **WHEN** a JSX/TSX component declares local state and a button click handler
- **THEN** the system lowers the visual tree into layout nodes and records the state slot and action signature in the interaction contract

### Requirement: Pinned egui and iced Rust Module Emission

The system MUST emit pure `.rs` modules under `src/converted/*.rs` for `egui` (immediate-mode struct state and widget trees pinning `eframe = "0.31"`) and `iced` (struct state, `enum Message`, `update()`, and `view()` using `iced = "0.13"` `iced::application` and `Task::none()`), pinning those versions explicitly in generated `Cargo.toml`.

#### Scenario: egui target emits pinned immediate-mode Rust module
- **WHEN** a UI file is ported with target `egui`
- **THEN** the system writes a `.rs` module with a state struct and immediate-mode rendering method, and pins `eframe = "0.31"` in the generated `Cargo.toml`

#### Scenario: iced target emits pinned iced 0.13 MVU Rust module
- **WHEN** a UI file is ported with target `iced`
- **THEN** the system writes a `.rs` module with `enum Message`, `update()`, and `view()` wired to `iced::application` and `Task::none()`, and pins `iced = "0.13"` in the generated `Cargo.toml`

### Requirement: Resolved Target Persistence and 1-to-1 State Compatibility

The system MUST persist resolved UI target options (`framework` and `target_crate_version`) in `PORTING_MANIFEST.json` under additive `schema_version: 1` and maintain a 1-to-1 source-to-`.rs` mapping in `PORTING_STATE.json` so `--resume` runs do not drift.

#### Scenario: Manifest persists resolved native GUI target metadata
- **WHEN** a project is ported to `egui` or `iced`
- **THEN** `PORTING_MANIFEST.json` records `framework` and `target_crate_version` additively and `PORTING_STATE.json` maps each source file to one `.rs` artifact

#### Scenario: Resumed port reuses persisted target version
- **WHEN** a user runs `rustport port --resume` on an existing native GUI port
- **THEN** the system reads the persisted target options from `PORTING_MANIFEST.json` and emits code consistent with the pinned crate version

### Requirement: Wrapper Collapse and Read-Only Diagnostics Boundary

The system MUST collapse single-child unstyled wrapper nodes in generated native GUI code, keep `convert-html` and `convert-jsx` returning pure snippet output, and keep generated `src/ui_hints.rs` read-only diagnostic output when structural native code is emitted.

#### Scenario: Single-child unstyled wrapper node is collapsed
- **WHEN** a source tree wraps a single text or button node inside redundant unstyled `<div>` elements
- **THEN** the emitted `egui` or `iced` code omits the redundant wrapper containers and renders the child directly

#### Scenario: Single-file converter returns pure snippet output
- **WHEN** a user runs `rustport convert-html` or `rustport convert-jsx` on a single file
- **THEN** the command returns the converted Rust snippet directly without generating project scaffolding or modifying `ui_hints.rs`

### Requirement: Compact MCP Summary Output Bounds

When invoked through MCP tools, the system MUST return compact structured summaries (`LoweringLoss` counts by category, output file paths, and line ranges) bounded by a `32 KiB` cumulative output byte cap, deterministically truncating excess per-file entries and reporting `truncated_files_count`.

#### Scenario: MCP port response stays within 32 KiB cumulative byte cap
- **WHEN** an MCP client ports a project containing many Tailwind classes and unmapped CSS effects
- **THEN** the full scaffold and deduplicated comments are written to disk while the MCP response stays within `32 KiB` and reports `truncated_files_count` if entries were truncated
