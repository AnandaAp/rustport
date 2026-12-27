# Design: v0.3.4 Custom Mapping Rules, Slint AppWindow Callback Wiring, and Stateless `convert_html` Ergonomics

## Context

See `proposal.md` for motivation and `specs/` for normative behavioral contracts.

In `v0.3.3`, five structural constraints shape this design:

- **Config parser (`src/config.rs`)**: Hand-rolled pure-`std` TOML parser bounded by `MAX_CONFIG_BYTES = 64 KiB` and `MAX_CONFIG_LINES = 2_000`. `Config::config_version: u8` defaults to `1`. `ActiveSection` has `Root`, `Workspace`, and `WorkspaceMember`. Line splitting currently uses `line.find('=')` (`src/config.rs:524`), key parsing rejects characters outside `[A-Za-z0-9_-]`, `parse_string()` (`src/config.rs:694–733`) already decodes both `"..."` and `'...'` strings, and `has_unquoted_char` (`src/config.rs:854`) provides quote-aware scanning.
- **Web & native GUI converters (`src/html_convert.rs`, `src/jsx_convert.rs`, `src/sfc_convert.rs`, `src/gui_ir.rs`)**: `html_convert` runs built-in attribute mappers (`map_attr_name` / `dioxus_attr_name`) and security filters (`is_url_attr`, `dangerous_url_attr_scheme`, `is_raw_html_sink_attr`); both the Dioxus emitter (`src/html_convert.rs:1371`) and Leptos/Yew emitter (`src/html_convert.rs:1766`) guard URL sanitization with `if !is_component && is_url_attr(k)`. `sfc_convert` delegates HTML template lowering to `html_convert`. `gui_ir::lower_html` (`src/gui_ir.rs:258`) and `gui_ir::lower_element` map leaf tags onto a closed 6-variant Tier 1 `LeafKind` (`Text`, `Heading`, `Button`, `Input`, `Checkbox`, `ImagePlaceholder`) and map container/landmark tags (`div`, `section`, `nav`, `ul`, `li`, etc.) onto layout containers (`LayoutNode`).
- **Slint emitter & templates (`src/gui_emit.rs`, `src/templates.rs`, `src/porter/state.rs`, `src/verify.rs`)**: Private `emit_slint` (`src/gui_emit.rs:1328`, called via `pub fn emit_gui_module` at `src/gui_emit.rs:35` and `src/porter/mod.rs:702`) emits `in-out property` and `callback` declarations inside `ui/converted/*.slint`—lowering deterministic `onClick` handlers (`SetLiteral` / `ToggleBool`) inline and emitting `callback` declarations for non-deterministic handlers—but discards the list of emitted callback identifiers (`action_idents`) and returns only `String`. `src/gui_emit.rs:1161` already provides `sanitize_slint_ident` (enforcing `SLINT_RESERVED_KEYWORDS`, `SLINT_COMMON_PROPERTIES`, lowercase, `-` -> `_`, and `_2`/`_3` dedupe), and `src/safety.rs:1261` already provides `is_rust_reserved_ident`. `templates::main_rs` (`src/templates.rs:521`) is called at `src/frameworks.rs:65`; `templates::main_rs_with_styles` (`src/templates.rs:524`) is called at `src/porter/mod.rs:1099, 1826` (plus 4 tests in `src/templates.rs`); and `templates::slint_app_file` (`src/templates.rs:847`) is called at `src/porter/mod.rs:1150, 1845` (plus 2 tests) and derives local import aliases with `used_aliases`. `count_status_hook_todos` in `src/porter/state.rs:662-721` scans only `converted_modules` + `preexisting_modules` (`ui/converted/*.slint` for Slint) and never opens `src/main.rs`, whereas `src/verify.rs` scans all `src/**/*.rs` + `ui/**/*.slint`.
- **Stateless `convert_html` (`src/mcp.rs`, `src/main.rs`)**: `html_target` (`src/mcp.rs:892`) and CLI `convert-html` only accept `dioxus | leptos | yew`, `allowed_args_for_tool` (`src/mcp.rs:917`) shares `"convert_html" | "convert_jsx"`, MCP `convert_html` returns raw text `Ok((code, false))` (`src/mcp.rs:1004, 1014`), output is always wrapped in a standalone `#[component]` function, single-text leaf nodes format across multiple lines, and no `warnings[]` are returned.
- **Manifest & MCP bounds (`src/porter/manifest.rs`, `src/mcp.rs`)**: `PORTING_MANIFEST.json` uses additive `schema_version: 1` capped at `MAX_MANIFEST_BYTES = 16 MiB` and follows the bounded aggregate-summary pattern used for lowering losses in `src/tailwind.rs`. `src/mcp.rs:324–415` (`enforce_mcp_output_cap`) enforces `MAX_MCP_TOOL_OUTPUT_BYTES = 32 KiB`, automatically populates `structuredContent` when the tool returns a JSON object, and truncates **top-level** `Value::Array` fields listed in `priority_arrays` (where `"warnings"` is already registered at `src/mcp.rs:373`).
- **Standing invariants**: Pure-`std` (`Cargo.lock` = 1 package), zero `unsafe`, MSRV `1.70`, `std::process::Command` isolated to `src/update.rs`, and zero filesystem access or config loading in stateless `convert-*` commands.

## Goals / Non-Goals

**Goals:**
- Route all three `[mappings.*]` tables through one immutable `ConversionContext` / `MappingRules` seam so every web and GUI conversion entry point shares identical pre-sanitization ordering (including recomputing `is_component` from the rewritten tag) and local hit-count tracking.
- Reuse existing codebase helpers (`parse_string`, `has_unquoted_char`, `sanitize_slint_ident`, `safety::is_rust_reserved_ident`, `gui_ir::lower_html`, `gui_emit::emit_gui_module`, top-level `priority_arrays`) rather than duplicating parsers or keyword lists.
- Share one sorted `SlintAppCallbackPlan` derived from `SlintComponentInterface` between `ui/app.slint` and `src/main.rs` so callback names never drift across files, and track unwired Slint stubs truthfully via additive `slint_callback_todo_count`.
- Improve stateless `convert_html` ergonomics (`egui`/`iced`/`slint`, `mode: "snippet" | "component"`, compact inline leaves, opt-in `interactive` button stubs, deterministic `warnings[]`, and stateless `known_classes`) without breaking its stateless sandbox boundary.

**Non-Goals:**
- Parsing JS/TS/SFC imports or emitting `use` statements (`[mappings.imports]`).
- Bundling static design-system presets (`shadcn`, `mui`, `chakra`, `antd`) into the binary.
- Lifting Slint `in-out property` declarations or `export global Theme` palettes into `AppWindow`.
- Adding JSX/SFC AST parsing to default `rustport scan` or speculative heuristic `gui_tags` guessing.
- Adding filesystem reads, repo CSS scanning, or Rust AST helper detection (`icons::*`, i18n) inside stateless `convert_html`, or inventing domain types/loops from static HTML.
- Supporting regex/glob mapping selectors or opening Tier 1 `gui_ir::LeafKind`.

## Architecture & Data Flow

### 1. `rustport.toml` v2 `[mappings.*]` Parsing (`src/config.rs`)

Extend `ActiveSection` with `MappingsComponents`, `MappingsAttributes`, and `MappingsGuiTags`.

Key splitting, decoding, and validation:
- **Quote-aware `=` split & quoted LHS keys**: Inside `[mappings.*]` sections, locate the first **unquoted** `=` using quote-aware scanning (matching `has_unquoted_char` at `src/config.rs:854`) so quoted LHS keys containing `=` do not split prematurely. If the trimmed LHS starts with `"` or `'`, decode it using existing `parse_string()` (matching `[workspace.members.*]`); otherwise restrict bare keys to ASCII `[A-Za-z0-9_-]`. Reject any decoded control, BiDi (`U+202A..=U+202E`, `U+2066..=U+2069`, `U+200E`, `U+200F`), or zero-width characters in mapping keys or values with exit code `2`.
- **Per-table allowlists and bounds**:
  - Global cap: `MAX_MAPPING_ENTRIES = 256` combined across all three tables. Exceeding `256` fails fast with exit code `2` naming the `256` cap and offending line number.
  - Per-key and per-value length cap: `<= 128` characters.
  - `[mappings.components]`: Source keys allow valid HTML/JSX component tag characters (ASCII letters, digits, `_`, `-`, `.`, `:`, starting with an ASCII letter); target values allow valid web element tag characters (`[a-zA-Z0-9_-]`, non-empty) and reject forbidden tags (`html`, `body`, `head`, `script`, `style`).
  - `[mappings.attributes]`: Strictly two-tier exact keys:
    1. Scoped `"Component.attr"`: contains **exactly** one `.` separating a non-empty validated component segment and a non-empty validated attribute segment (no wildcards, globs, or regexes).
    2. Global `"attr"`: validated attribute segment (allows `:`, `-`, `_`, ASCII alphanumerics, e.g., `"xlink:href"`, `'v-bind:class'`).
    Target value is either a validated attribute name (rename) or `""` (drop).
  - `[mappings.gui_tags]`: Source key is a validated component tag (forbidding `html`, `body`, `head`, `script`, `style`); target value MUST match the closed 26-tag ASCII-lowercase allowlist: leaf tags (`h1`..`h6`, `p`, `span`, `label`, `a`, `button`, `input`, `textarea`, `img`, `svg`) and container/landmark tags (`div`, `section`, `main`, `header`, `footer`, `nav`, `article`, `aside`, `ul`, `ol`, `li`).
- **Unambiguous canonical key domain (used identically for duplicate detection and runtime lookup)**:
  - `[mappings.components]`: exact case of decoded key.
  - `[mappings.attributes]`: scoped `(exact Component, attr.to_ascii_lowercase())` and global `attr.to_ascii_lowercase()` (ensuring `"UiButton.rawBody"` and `"UiButton.rawbody"` fail fast as duplicates with line number and exit code `2`, matching HTML/sink case-insensitive lookup).
  - `[mappings.gui_tags]`: ASCII-lowercase decoded source tag.
- **Version warning**: If any `[mappings.*]` table contains at least one entry and `config.config_version < 2` (whether `config_version` was omitted or explicitly `1`), emit one non-fatal `stderr` warning recommending `config_version = 2`. Empty `[mappings.*]` headers without entries do not warn.

### 2. Single Conversion Seam, Pre-Sanitization Ordering, and `MappingStats`

Introduce a `MappingRules` struct (`BTreeMap`-backed for deterministic iteration and FNV-1a fingerprinting) wrapped inside `ConversionContext`:

```text
MappingRules {
    components: BTreeMap<String, String>,                  // exact source tag -> target tag
    attributes_scoped: BTreeMap<(String, String), String>, // (exact Component, lowercase attr) -> target or ""
    attributes_global: BTreeMap<String, String>,           // lowercase attr -> target or ""
    gui_tags: BTreeMap<String, String>,                    // lowercase source -> closed 26-tag allowlist
}

ConversionContext<'a> {
    rules: &'a MappingRules,
    stats: Option<&'a mut MappingStats>,
}
```

Data flow and security ordering:
1. **Web targets (`html_convert`, `jsx_convert`, and `sfc_convert` via `html_convert`)**:
   - Capture `original_tag` before rewriting (used for `"Component.attr"` lookup and `unmapped_components` counting).
   - If `original_tag` is an unrecognized PascalCase tag not matched by `[mappings.components]` (non-PascalCase custom tags like kebab-case `<my-button>` are intentionally excluded from discovery), increment `MappingStats::unmapped_counts` up to `MAX_UNMAPPED_TRACKED = 1_024` distinct keys (when full, stop inserting new distinct keys while continuing to increment already-tracked keys). Emit top-15 sorted by `(count desc, tag asc)`.
   - Apply `[mappings.components]` lookup first (recording a rule hit if matched) and **recompute `is_component` from the rewritten tag name** (so renaming `<UiLink>` to `<a>` sets `is_component = false`).
   - For each attribute on the element, run `[mappings.attributes]` two-tier lookup using `attr.to_ascii_lowercase()`: check `(original_tag, attr_lower)` in `attributes_scoped` first, falling back to `attr_lower` in `attributes_global` (recording a hit on the matched rule). If mapped to `""`, drop the attribute immediately.
   - Pass the **rewritten** tag, recomputed `is_component`, and rewritten attribute names into existing built-in mappers (`map_attr_name` / `dioxus_attr_name`) and security filters (`is_url_attr`, `dangerous_url_attr_scheme`, `is_raw_html_sink_attr`).
2. **Native GUI targets (`gui_ir::lower_element`)**:
   - Before matching `tag_lower`, perform a single-hop, ASCII-case-insensitive lookup in `rules.gui_tags` (recording a hit if matched).
   - If an unrecognized PascalCase tag is not matched by `rules.gui_tags`, record it in `MappingStats::unmapped_counts` (same `MAX_UNMAPPED_TRACKED = 1_024` bound).
   - Feed the resolved semantic tag into `gui_ir::lower_element`: leaf tags (`h1`..`h6`, `p`, `span`, `label`, `a`, `button`, `input`, `textarea`, `img`, `svg`) lower to the closed 6-variant Tier 1 `LeafKind` (`Heading`, `Text`, `Button`, `Input`, `Checkbox`, `ImagePlaceholder`), while container/landmark tags (`div`, `section`, `main`, `header`, `footer`, `nav`, `article`, `aside`, `ul`, `ol`, `li`) lower to layout containers (`LayoutNode`) with their existing vertical/horizontal/list layout semantics.
3. **Zero-hit warnings & bounded Levenshtein (`<= 2`)**:
   - After `porter::run_port` finishes processing files (including `--dry-run`), iterate all configured rules in deterministic `BTreeMap` order.
   - For any rule with `hits == 0`, emit a non-fatal warning `unused mapping in this port run: <table.key>`.
   - For `components`, `gui_tags`, and the `Component` prefix of scoped `attributes`, compare the unused key against observed unmapped tags using a pure-`std` bounded Levenshtein distance (`max_dist = 2`, skipping candidates where `len > 64` or `abs_diff > 2`). If a closest match exists (tie-broken lexicographically), append `(did you mean '<tag>'?)`.

### 3. Slint `SlintComponentInterface` & `AppWindow` Callback Wiring

Expose `pub fn emit_slint_with_interface(doc: &GuiDocument) -> SlintEmitOutput` in `src/gui_emit.rs` (keeping `pub fn emit_gui_module` delegating to it for single-string callers and updating `src/porter/mod.rs:702` to collect `SlintComponentInterface` during Slint ports):

```text
SlintEmitOutput {
    slint_source: String,
    interface: SlintComponentInterface,
}

SlintComponentInterface {
    mod_name: String,        // unique sanitized module stem `mod_name` (e.g. "header_bar")
    comp_ident: String,      // PascalCase component ident inside ui/converted/<mod_name>.slint
    callbacks: Vec<String>,  // sanitized non-deterministic callback idents emitted on the component
}
```

Here, **deterministic callbacks** are top-level `onClick` literal-assignment (`SetLiteral`) and boolean-toggle (`ToggleBool`) handlers lowered inline inside `ui/converted/*.slint`; **non-deterministic callbacks** are all remaining handlers emitted as `callback <ident>();` declarations on the component.

Single-source-of-truth wiring across `ui/app.slint` and `src/main.rs`:
- **Deterministic `AppWindow` callback allocation (`plan_slint_app_callbacks`)**:
  - Sort `interfaces` lexicographically by `mod_name` ascending (preserving each component's callback order) before allocating names or truncating at `MAX_APPWINDOW_CALLBACKS = 256` (recording `overflow_count`).
  - Seed one `AppWindow`-scoped `HashSet<String>` with `Window`-specific built-ins (`title`, `icon`, `default_font_size`, `no_frame`, `always_on_top`, `close_requested`). For each candidate `{mod_name}_{cb_ident}` (derived from unique sanitized module stem `mod_name`, never the aliased `comp_ident`), call existing `gui_emit::sanitize_slint_ident` (which enforces `SLINT_RESERVED_KEYWORDS`, `SLINT_COMMON_PROPERTIES`, lowercase, `-` -> `_`, and `_2`/`_3` deduplication) and additionally guard against Rust keywords via existing `safety::is_rust_reserved_ident`.
  - Keep `templates::slint_app_file`'s existing `used_aliases` map for local import aliases while extending `templates::slint_app_file` with `slint_callbacks: Option<&SlintAppCallbackPlan>` (updating `src/porter/mod.rs:1150, 1845` and its 2 tests in `src/templates.rs`) and using `mod_name` as the join key between each instantiated component and its `SlintAppCallbackPlan` bindings.
- **Template seam (`MainRsOptions`)**: Keep the 3-arg `templates::main_rs` wrapper (used by `src/frameworks.rs:65`), and replace `templates::main_rs_with_styles` with `templates::main_rs_with_options(opts: &MainRsOptions)` (updating `src/porter/mod.rs:1099, 1826` and the 4 unit tests in `src/templates.rs`) carrying existing style/config fields plus `slint_callbacks: Option<&SlintAppCallbackPlan>`.
  - `templates::slint_app_file` declares `callback <app_ident>();` on `AppWindow` and wires `<comp_callback> => { root.<app_ident>(); }` inside each component block, appending one `// TODO(rustport): <N> additional callbacks omitted (cap 256)` comment when `overflow_count > 0`.
  - `templates::main_rs_with_options` emits `app.on_<app_ident>(|| { // TODO(rustport): slint-callback });` for each planned callback before `app.run()?;` (plus the single overflow comment if `overflow_count > 0`).
- **Aligned TODO counting & `--resume` fingerprint drift**:
  - Keep `SLINT_CALLBACK_TODO_NEEDLE` (`"// TODO(rustport): slint-callback"`) distinct from `HOOK_TODO_NEEDLE` (`"// TODO(rustport): hook"`) so `hook_todo_count` stays aligned across `status` and `verify`, AND expose an additive `slint_callback_todo_count: usize` (`skip_serializing_if` when `0`, `schema_version: 1`) counted via a shared bounded `src/main.rs` scan helper (reusing `safety::open_file_nofollow`, `ensure_no_symlink_components`, and `MAX_FILE_BYTES`, returning `0` when `src/main.rs` is missing) in both `status --json` and `verify --json`.
  - Persist `slint_callbacks_fingerprint: Option<String>` (using the same pure-`std` FNV-1a 64-bit helper as `mappings_fingerprint`) in `PORTING_MANIFEST.json`. On `--resume`, when `ui/app.slint` or `src/main.rs` is preserved (without `--force`) and the newly planned callback fingerprint differs from the stored fingerprint, emit a non-fatal drift warning (zero `.slint` or `.rs` re-parsing).

### 4. Manifest Summary & MCP `32 KiB` Cap

- **`PORTING_MANIFEST.json` (`schema_version: 1`)**: Add optional, `skip_serializing_if` additive fields:
  - `custom_mappings_applied`: `{ components: usize, attributes: usize, gui_tags: usize, total: usize }` — each field counts **total rewrite applications** across converted files (`total = components + attributes + gui_tags`). Per-rule arrays are omitted from the manifest because unused rules are already reported at runtime via `stderr` warnings.
  - `unmapped_components`: top-level `Vec<{ tag: String, count: usize }>` (top-15, sorted by descending count then tag).
  - `mappings_fingerprint`: `Option<String>` (pure-`std` FNV-1a 64-bit hex digest of sorted `[mappings.*]` entries, omitted when empty).
  - `slint_callbacks_fingerprint`: `Option<String>` (pure-`std` FNV-1a 64-bit hex digest of sorted `SlintAppCallbackPlan` bindings, omitted when empty).
- **MCP `priority_arrays` (`src/mcp.rs`)**: Register top-level `"unmapped_components"` in `enforce_mcp_output_cap`'s `priority_arrays` list (reusing the already-registered `"warnings"` entry at `src/mcp.rs:373`) so responses stay `<= 32 KiB` using the existing top-level array truncator (tail-truncating `unmapped_components` while keeping highest-count tags first and preserving aggregate `custom_mappings_applied` totals).

### 5. Stateless `convert_html` Ergonomics (`src/html_convert.rs`, `src/gui_ir.rs`, `src/gui_emit.rs`, `src/mcp.rs`, `src/main.rs`)

- **Native GUI targets**: Extend `html_target` in `src/mcp.rs` and CLI `convert-html --target` to accept `egui`, `iced`, and `slint` alongside `dioxus`, `leptos`, and `yew`. For native GUI targets, invoke `gui_ir::lower_html` (with an empty `CustomTokenMap`), `NativeGuiTarget::from_framework_id`, and `gui_emit::emit_gui_module`, surfacing any `LoweringLoss` items in MCP `warnings[]`.
- **`mode: "component" | "snippet"`, compact inline leaves, and desktop no-op behavior**: Add `ConvertHtmlOptions { mode, interactive }` in `src/html_convert.rs`. In `"snippet"` mode (web targets), emit only the inner `view! { ... }` / `rsx! { ... }` / `html! { ... }` macro block without `use` imports or `#[component] pub fn ...` wrapper. Format single-text leaf elements (1 `Node::Text` child, no `\n`/`\r`, total rendered line `<= 80` chars) inline on one line. For desktop GUI targets (`egui`, `iced`, `slint`), `mode = "snippet"` and `interactive = true` are deterministic no-ops that emit a non-fatal warning in MCP `warnings[]` (since desktop targets emit full GUI modules with built-in interactive lowering).
- **Opt-in `interactive: bool` (default `false`)**: When `true` on web targets, inject a compiling click-handler stub (`on:click=move |_| { /* TODO(rustport): wire <label> */ }` for Leptos, `onclick: move |_| { /* TODO(rustport): wire <label> */ }` for Dioxus, `onclick={Callback::from(|_| { /* TODO(rustport): wire <label> */ })}` for Yew) on `<button>` elements lacking `on*` handlers, without inventing unverified domain types or list loops.
- **MCP `convert_html` argument split, JSON envelope, `warnings[]`, and MCP-only `known_classes`**: Split `"convert_html"` from `"convert_jsx"` in `allowed_args_for_tool` (`src/mcp.rs:917`) and update its MCP tool JSON schema (`mode`, `interactive`, `known_classes`). MCP `convert_html` returns a consistent JSON object `{"schema_version": 1, "framework": string, "mode": string, "code": string, "warnings": string[]}` so `enforce_mcp_output_cap` automatically populates `structuredContent` and tail-truncates `warnings[]` under the `32 KiB` cap (documenting this MCP envelope update in `docs/JSON_SCHEMA.md`; CLI `convert-html` adds `--mode` and `--interactive` only and continues writing raw code to stdout without `warnings[]`/`known_classes`, and MCP `convert_jsx`/`convert_sfc` remain unchanged). Add a single read-only pass over parsed HTML nodes to emit bounded `warnings[]` (capped at `64` entries):
  1. Missing accessibility attributes (`<aside>`/`<nav>` without `aria-label`/`aria-labelledby`, unlabeled `<button>`, `<img>` without `alt`).
  2. Unwired interactive elements (count of `<button>`/`<input>`/`<form>` lacking `on*` handlers).
  3. Static `active` class usage on interactive elements (hinting dynamic active-state wiring).
  4. Native GUI `lowering_losses` and desktop `mode`/`interactive` no-op notes (when target is `egui`/`iced`/`slint`).
  5. Optional MCP-only stateless `known_classes: Vec<String>` (capped at `MAX_KNOWN_CLASSES = 1_024`, `<= 128` chars each, rejecting control chars): flag sorted unique HTML class tokens absent from `known_classes`.

## Decisions

1. **Single `ConversionContext` / `MappingRules` seam applied before security sanitization (with `is_component` recomputed)**
   - *Choice*: Pass one immutable `MappingRules` reference (plus optional mutable `MappingStats`) into `html_convert`, `jsx_convert`, `sfc_convert`, and `gui_ir`, recomputing `is_component` from the rewritten tag before URL-scheme and raw-HTML sink checks.
   - *Alternatives considered*:
     - Threading separate maps via new `*_with_mappings` overloads -> Rejected because it multiplies positional overloads across 4 converter modules and risks inconsistent sanitization order.
     - Evaluating `is_component` on the original tag -> Rejected because renaming `<UiLink>` to `<a>` with `goTo = "href"` would skip `dangerous_url_attr_scheme`.
2. **Exclude `[mappings.imports]` and built-in binary presets from `v0.3.4`**
   - *Choice*: Ship `[mappings.components]`, `[mappings.attributes]`, and `[mappings.gui_tags]`, plus copy-paste starter TOML snippets in `docs/` / `examples/` only.
   - *Alternatives considered*:
     - Including `[mappings.imports]` -> Rejected by author: emitting live `use <rust_path>;` breaks `cargo check` (`E0432`/`unused_imports`) without matching `Cargo.toml`/module resolution, while comment-only output does not justify a 5-syntax pure-`std` import extractor.
     - Built-in `presets = ["shadcn", "mui", "chakra", "antd"]` -> Rejected by author: rapid upstream churn bloats the binary and over-promises fidelity on a closed 6-variant `LeafKind`.
3. **Flat aggregate `custom_mappings_applied` + top-level `unmapped_components` in `PORTING_MANIFEST.json`**
   - *Choice*: Omit per-rule arrays from `PORTING_MANIFEST.json` (zero-hit warnings already emit at runtime), keeping `custom_mappings_applied` as 4 aggregate counts and `unmapped_components` as a top-level array registered in `src/mcp.rs` `priority_arrays`.
   - *Alternatives considered*: Nesting `rules: Vec<...>` inside `custom_mappings_applied` -> Rejected because `enforce_mcp_output_cap` only truncates top-level arrays and per-rule persistence duplicates runtime `stderr` warnings.
4. **`SlintComponentInterface` + sorted `SlintAppCallbackPlan` + `slint_callbacks_fingerprint` + additive `slint_callback_todo_count`**
   - *Choice*: Reuse `sanitize_slint_ident` + `safety::is_rust_reserved_ident`, keep 3-arg `main_rs` while replacing `main_rs_with_styles` with `main_rs_with_options(&MainRsOptions)`, detect `--resume` drift via `slint_callbacks_fingerprint` in `PORTING_MANIFEST.json`, and expose additive `slint_callback_todo_count` alongside aligned `hook_todo_count`.
   - *Alternatives considered*:
     - Re-parsing generated `ui/converted/*.slint` or `ui/app.slint` -> Rejected by author to prevent parser duplication and drift.
     - Lifting Slint `in-out property` or `export global Theme` into `AppWindow` -> Rejected by author for `v0.3.4` due to cross-component collisions and `--resume` ownership complexity.
     - Hiding Slint callback TODOs completely from `status`/`verify` -> Rejected because freshly ported projects with dozens of unwired callbacks would report zero remaining wiring work.
5. **Keep `convert_html` stateless with opt-in `interactive` stubs, structured MCP JSON envelope, and optional `known_classes`**
   - *Choice*: Reuse `gui_ir::lower_html` + `gui_emit::emit_gui_module` for desktop targets, add `mode: "component" | "snippet"`, opt-in `interactive` button stubs, compact leaf formatting, deterministic `warnings[]` inside a structured MCP JSON envelope, and optional MCP-only stateless `known_classes` (`<= 1_024`).
   - *Alternatives considered*:
     - Scanning the host filesystem or parsing Rust ASTs for `icons::*` / i18n inside `convert_html` -> Rejected because it breaks `convert_html`'s stateless sandbox boundary and requires a pure-`std` Rust AST parser.
     - Inventing domain types (`Route`, `Playlist`) or `.map()` loops from static HTML -> Rejected because static HTML lacks state/type metadata and guessed types fail `cargo check`.

## Risks / Trade-offs

- **[Downgrade incompatibility on quoted special-character keys]** -> Document in release notes and `README.md` that downgrading a `rustport.toml` containing quoted special-character keys (`"xlink:href"`, `"UiButton.variant"`) to `v0.3.3` requires `--no-config`.
- **[Untrusted `rustport.toml` attempting XSS/injection via remapped attributes or GUI tags]** -> Mitigated by pre-sanitization ordering with `is_component` recomputed from the rewritten tag, closed 26-tag `[mappings.gui_tags]` allowlist, forbidden document/script tags, and control/BiDi rejection.
- **[`--resume` drift after editing `[mappings.*]` or adding Slint callbacks]** -> Mitigated by storing `mappings_fingerprint` and `slint_callbacks_fingerprint` in `PORTING_MANIFEST.json` and emitting explicit non-fatal drift warnings while preserving user-edited `ui/app.slint` and `src/main.rs` unless `--force` is passed.
- **[MCP `convert_html` response envelope change]** -> MCP `convert_html` moves from raw text to a structured JSON object (`{"schema_version": 1, "framework", "mode", "code", "warnings"}`) so `structuredContent` and `32 KiB` `priority_arrays` work uniformly with other MCP tools; CLI `convert-html` raw stdout remains unchanged, and the MCP envelope update is documented in `docs/JSON_SCHEMA.md`.
- **[Large Slint projects hitting slow `slint-build` compilation]** -> Mitigated by hard-capping `AppWindow` forwarded callbacks at `MAX_APPWINDOW_CALLBACKS = 256` in sorted `mod_name` order with one overflow `// TODO(rustport):` comment.

## Migration Plan

1. Implement `v0.3.4` additively under `schema_version: 1` (existing `rustport.toml` v1 and v2 configs without `[mappings.*]` work with zero behavior change and zero new warnings; existing `convert_html` calls default to `mode = "component"` and `interactive = false`, with MCP `convert_html` documented in `docs/JSON_SCHEMA.md`).
2. Add copy-paste starter `rustport.toml` snippets in `README.md` / `examples/` without adding runtime preset code.
3. Verify `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo doc --no-deps`, and checked-in examples before tagging `v0.3.4`.
