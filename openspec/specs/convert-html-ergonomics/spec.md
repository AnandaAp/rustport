# convert-html-ergonomics Specification

## Purpose

Extend stateless `convert_html` (MCP tool and CLI `convert-html`) with native desktop GUI targets (`egui`, `iced`, `slint`), `snippet` vs. `component` output modes, compact inline leaf formatting, opt-in `interactive` button stubs, deterministic `warnings[]` diagnostics, and optional MCP-only stateless `known_classes` CSS drift checks.

## Requirements

### Requirement: Native GUI Targets in Stateless convert_html
The system MUST accept `egui`, `iced`, and `slint` alongside `dioxus`, `leptos`, and `yew` in MCP `convert_html` and CLI `convert-html --target`, reusing `gui_ir::lower_html` and `gui_emit::emit_gui_module` to return a single self-contained Rust or Slint output string without reading or writing filesystem files.

#### Scenario: MCP convert_html converts sidebar HTML to egui layout code
- **WHEN** MCP `convert_html` is called with `framework = "egui"` and HTML containing `<aside>`, `<nav>`, `<button>`, and divider elements
- **THEN** the tool succeeds and returns syntactically valid `egui` Rust code in `code` using `ui.vertical`/`ui.button` along with any `lowering_losses` reported in `warnings[]`

#### Scenario: CLI convert-html supports iced and slint targets
- **WHEN** `rustport convert-html --target slint` runs on standalone HTML input
- **THEN** stdout contains a valid `.slint` component definition without requiring a project directory

### Requirement: Snippet vs. Component Output Mode and Compact Leaf Formatting
For web targets (`dioxus`, `leptos`, `yew`), `convert_html` MUST accept an optional `mode` parameter (`"component"` default, or `"snippet"` emitting only the inner `view!`/`rsx!`/`html!` macro block) and MUST render short single-text leaf elements (no newlines, `<= 80` chars) inline on one line; desktop targets MUST treat `mode = "snippet"` as a no-op with a non-fatal MCP warning.

#### Scenario: Snippet mode returns raw Leptos view! block for existing component refactors
- **WHEN** `convert_html` runs with `framework = "leptos"` and `mode = "snippet"` on `<button class="sb-item" type="button">Home</button>`
- **THEN** the output contains `view! {` and inline `<button class="sb-item" type="button">"Home"</button>` with no `use leptos::prelude::*;` or `#[component] pub fn` wrapper

#### Scenario: Default mode preserves backward-compatible component wrapper
- **WHEN** `convert_html` runs without specifying `mode`
- **THEN** the output wraps the markup in the standard `#[component]` function signature identically to `v0.3.3`

### Requirement: Opt-In Interactive Button Stubs
For web targets, `convert_html` MUST accept an optional `interactive: bool` parameter (default `false`); when `true`, it MUST emit compiling click-handler stubs (`TODO(rustport)`) on `<button>` elements lacking `on*` handlers without inventing domain types or loops. Desktop targets MUST treat `interactive = true` as a no-op with a non-fatal MCP warning.

#### Scenario: Interactive mode adds click stubs to unwired HTML buttons
- **WHEN** `convert_html` runs with `framework = "leptos"` and `interactive = true` on `<button class="sb-item" type="button">Home</button>`
- **THEN** the emitted button includes a compiling `on:click` stub containing a `TODO(rustport)` marker for manual wiring

#### Scenario: Default interactive false keeps static buttons unchanged
- **WHEN** `convert_html` runs without `interactive = true` on `<button type="button">Home</button>`
- **THEN** no `on:click` handler stub is injected into the button element

### Requirement: Deterministic Warnings and Optional Stateless known_classes Check
MCP `convert_html` MUST return a JSON object `{"schema_version": 1, "framework", "mode", "code", "warnings"}` (populated into `structuredContent` under the `32 KiB` cap) reporting accessibility gaps, unwired interactive elements, static `active` classes, and native GUI `lowering_losses`, and MUST accept optional MCP-only `known_classes` (`<= 1_024` entries, `<= 128` chars) while CLI `convert-html` keeps raw stdout.

#### Scenario: Sidebar HTML surfaces accessibility, unwired button, and undefined class warnings
- **WHEN** MCP `convert_html` runs on sidebar HTML containing `<aside class="nada-sidebar">`, `<button class="sb-item active">Home</button>`, and `<div class="sb-footer">` with `known_classes = ["nada-sidebar", "sb-item"]`
- **THEN** `warnings[]` reports the missing `aria-label` on `<aside>`, unwired `<button>` count, static `active` class, and undefined classes `active` and `sb-footer` without accessing the filesystem

#### Scenario: Exceeding known_classes cap is rejected cleanly
- **WHEN** MCP `convert_html` receives more than `1_024` entries in `known_classes`
- **THEN** the tool returns a structured validation error naming the `1_024` limit
