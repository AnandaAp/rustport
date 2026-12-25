# Design

## Context

See `proposal.md` (`## Why`) for motivation and `specs/<capability>/spec.md` for behavioral contracts.

In `v0.3.0`, `rustport` is a pure-`std`, zero-dependency, zero-`unsafe`, MSRV `1.70` Rust CLI and 10-tool MCP server (`Cargo.lock` contains only `rustport`). Existing source conversion lives in `src/html_parser.rs`, `src/html_convert.rs`, `src/jsx_convert.rs`, and `src/sfc_convert.rs`; framework metadata lives in `src/frameworks.rs`; security/path helpers live in `src/safety.rs`; project scanning lives in `src/scanner.rs`; project orchestration lives under `src/porter/` (`mod.rs`, `plan.rs`, `manifest.rs`, `state.rs`, `gui_hints.rs`, `assets.rs`, `routes.rs`, `backend_routes.rs`, `tauri_ipc.rs`); scaffolding templates live in `src/templates.rs` (currently pinning `eframe = "0.31"` and `iced = "0.13"`); verification lives in `src/verify.rs`; and MCP transport lives in `src/mcp.rs`. Generated files such as `src/ui_hints.rs`, `src/routes.rs`, and `src/commands.rs` reside in the user's target ported crate, distinct from `rustport`'s own `src/porter/*.rs` modules.

All `v0.3.1` changes must preserve five standing invariants:
- Zero external crate dependencies (pure-`std`, `--locked` builds).
- Zero `unsafe` blocks anywhere in `rustport`.
- MSRV `1.70` for the `rustport` CLI binary (generated desktop crates target their pinned upstream `eframe 0.31` / `iced 0.13` MSRV).
- `std::process::Command` remains isolated to `src/update.rs` (the self-updater).
- Additive `schema_version: 1` compatibility across `PORTING_MANIFEST.json`, `PORTING_STATE.json`, CLI JSON, and MCP `structuredContent`.

## Goals / Non-Goals

**Goals:**
- Define module boundaries for Tailwind compilation (`src/tailwind.rs`), target-agnostic Native GUI IR (`src/gui_ir.rs`), and pinned `eframe 0.31` (`egui`) / `iced 0.13` code generation (`src/gui_emit.rs`).
- Specify single-pass `O(n)` scanner caps, `OpaqueSpan` fallback semantics, and output sanitization boundaries shared across HTML, CSS, JS, Tailwind, and React hook parsers.
- Define additive manifest persistence (`framework`, `target_crate_version`, `tailwind_version`, bounded `lowering_losses`) and bounded MCP summary output structures.
- Establish the PR #1 hardening and artifact-gated `verify` sequence so `v0.3.0` repositories without generated `routes.rs`/`commands.rs`/`ui_hints.rs` pass on upgrade.

**Non-Goals:**
- Implementing `slint` (`ui/*.slint`, `build.rs`, multi-artifact `outputs: Vec<ArtifactEntry>`) or monorepo multi-crate workspaces (`v0.3.2`).
- Loading user-defined custom mapping rule files (`v0.3.3`), though static lookup tables are ordered so `v0.3.3` can prepend overrides without rewriting emitters.
- Transpiling arbitrary JavaScript/TypeScript control flow inside `<script>` or `useEffect` bodies.
- Emulating CSS-only visual effects (`backdrop-blur`, `animate-*`, `before:`/`after:`, `prose`, arbitrary `calc()`) in desktop GUI widgets.

## Architecture

### Module Layout & Data Flow

```text
  [.html / .jsx / .tsx / .vue / .svelte] + [tailwind.config.* / *.css]
                       │
                       ▼
    Bounded O(n) Parsers & Extractors (hard byte / depth / item caps)
    ├─ src/html_parser.rs   (HTML elements, inline style="", <style>/<script> summaries, on*)
    ├─ src/html_convert.rs  (HTML Living Standard srcset tokenizer, web conversion)
    ├─ src/jsx_convert.rs   (JSX/TSX tree + bounded React hooks: useEffect/Memo/Callback/Context)
    ├─ src/sfc_convert.rs   (Vue/Svelte SFC template/script extraction)
    └─ src/tailwind.rs      (v3/v4 detector, @theme/config token extractor, token compiler)
                       │
         ┌─────────────┴─────────────┐
         ▼                           ▼
  Web Targets                  Native GUI Targets
  (dioxus / leptos / yew)      (egui / iced)
  - Verbatim Tailwind class    - src/gui_ir.rs: Two-Tier Closed IR
    preservation                 * NodeMeta { style, padding, responsive_rules }
  - v3 content glob / v4         * LayoutNode (Container, Grid, Scroll, Leaf)
    @source + config hooks       * InteractionContract (StateSlot[], ActionSignature[])
  - Bounded hook lowering &      * Single-child unstyled wrapper collapse pass
    TODO(rustport) stubs         * Deduplicated LoweringLoss + OpaqueSpan records
                               - src/gui_emit.rs: Pinned .rs Emitters
                                 * eframe 0.31 / egui (struct State + immediate-mode UI)
                                 * iced 0.13 (struct + enum Message + update/view + responsive)
                       │                           │
                       └─────────────┬─────────────┘
                                     ▼
               src/porter/ (manifest.rs, state.rs, mod.rs)
               - 1-to-1 PORTING_STATE.json (.rs outputs only)
               - Additive PORTING_MANIFEST.json (framework, target_crate_version, tailwind_version, bounded lowering_losses)
               - src/porter/gui_hints.rs keeps target src/ui_hints.rs read-only diagnostic
               - src/verify.rs (artifact-gated audit: routes.rs, commands.rs, ui_hints.rs, hook stubs)
               - src/mcp.rs (compact summary under 32 KiB cumulative output byte cap)
```

### 1. Pure-`std` Tailwind Compiler (`src/tailwind.rs`)

- **Project Detection (`src/scanner.rs` + `src/tailwind.rs`):** Detects Tailwind v3 (`tailwind.config.{js,cjs,mjs,ts}`, `@tailwind` directives) and v4 (`@import "tailwindcss"`, `@theme`, `@utility`), recording `tailwind_version` (`"v3"` | `"v4"` | `null`) additively in `PORTING_MANIFEST.json`.
- **Web Target Wiring (`src/templates.rs` + `src/porter/`):** Preserves all utility class tokens verbatim (arbitrary values, stacked variants, dynamic `cn`/`clsx`/ternary expressions). Writes config files only (never invoking Tailwind subprocesses, preserving `src/update.rs` `Command` isolation): Tailwind v3 adds `content: ["./src/**/*.rs"]` to `tailwind.config.*`, while Tailwind v4 adds `@source "./src/**/*.rs";` to the CSS entry. Wires framework build-hook config entries in `Dioxus.toml` (`dioxus`), `Cargo.toml` `[package.metadata.leptos]` (`leptos`), or `Trunk.toml` (`yew`).
- **Native GUI Token Tables:** Implemented as static ordered lookup slices (`&[(&str, TokenValue)]`) plus formula parsers so `v0.3.3` Custom Mapping Rules can prepend user-provided slice overrides before built-in tables without changing emitter code:
  - **Colors:** Complete default Tailwind palette (`slate` through `rose` x `50..950`, `white`, `black`, `transparent`), `/N` alpha modifier, and arbitrary `#RGB`/`#RRGGBB`/`#RRGGBBAA` hex parsed to `[u8; 4]` RGBA.
  - **Spacing & Sizing:** Formula `n * 4.0` px for numeric scale tokens (`0`, `0.5`, `1..96`), percentage fractions (`w-1/2`, `w-2/3`), `w-full`/`h-full`, and arbitrary `[Npx]`/`[Nrem]` values.
  - **Typography, Borders & Layout:** `text-xs..9xl`, font weight/alignment, `rounded-*`, `border-*`, `flex`, `flex-row`/`col`/`wrap`, `flex-1`, `items-*`, `justify-*`, `grid-cols-1..12`, `overflow-y-auto`, `hidden`, `opacity-*`.
  - **Variants & Breakpoints:** Splits colon-delimited prefix chains in a single pass and normalizes stacked prefixes into canonical order (`dark:` -> responsive breakpoint -> interactive state `hover:`/`active:`/`focus:`/`disabled:`). Canonical Tailwind pixel thresholds are `sm: 640.0`, `md: 768.0`, `lg: 1024.0`, `xl: 1280.0`, and `2xl: 1536.0`. Layout-changing breakpoints (`flex-row`/`flex-col`, `grid-cols-*`, `hidden`/`flex`/`block`/`grid`/`inline`) attach as `ResponsiveLayoutRule` entries on `NodeMeta`; cosmetic/sizing breakpoints resolve statically using largest-defined-breakpoint precedence (`2xl > xl > lg > md > sm > base`) and log overridden tokens in `LoweringLoss`.
  - **Custom Token Extractor:** Bounded `O(n)` scanner reading CSS `@theme` custom properties (`--color-*`, `--spacing-*`) and static string/numeric literal key-value pairs inside `theme.extend.colors` and `theme.extend.spacing` in `tailwind.config.*` (merging over built-in defaults) into a per-project `CustomTokenMap` queried before built-in tables. Dynamic JS expressions, spreads, imports, or functions inside `tailwind.config.*` emit `OpaqueSpan` and skip safely.

### 2. Closed Two-Tier Native GUI IR (`src/gui_ir.rs`) & Emitters (`src/gui_emit.rs`)

- **Shared `NodeMeta`:** `{ style: StyleFrame, padding: Edges, responsive_rules: Vec<ResponsiveLayoutRule> }` attached uniformly to every `LayoutNode` variant so leaves (`hidden md:inline`), grids (`hidden md:grid bg-slate-900`), and scroll regions carry styling and responsive visibility without artificial wrappers.
- **Tier 1 (`LayoutNode`):** Pure visual topology — `Container { meta, axis, wrap, align, justify, gap, children }`, `Grid { meta, cols, gap, responsive_cols, children }`, `Scroll { meta, vertical, horizontal, child }`, and `Leaf { meta, kind (Text, Button, Input, Checkbox, ImagePlaceholder), label, action_id: Option<String>, state_slot_id: Option<String> }`. Contains zero `egui`- or `iced`-specific fields.
- **Tier 2 (`InteractionContract`):** Behavioral contract — `StateSlot { ident, value_type: StateValueType, initial_literal }` where `StateValueType` is the closed enum `Bool | Int | Float | String` with escaped Rust literal serialization for `initial_literal`, and `ActionSignature { ident, source_event, comment_summary }`.
- **Normalization Pass:** Collapses single-child unstyled `Container` nodes (empty `NodeMeta` and no layout/responsive rules) recursively (bounded by max tree depth) before emission so generated Rust widget trees avoid redundant nesting.
- **Emitters (`src/gui_emit.rs`):**
  - `egui` (`eframe = "0.31"` re-exporting `egui`): Generates `pub struct <Component>State` holding `StateSlot` fields and `pub fn show(&mut self, ui: &mut egui::Ui)`. Lowers `ActionSignature` to `if response.clicked() { // TODO(rustport): ... }` (always escaped single-line `//` comments, never `/* ... */`), `dark:` to `ui.visuals().dark_mode`, interactive variants to `response.hovered()` / `ui.add_enabled(...)`, and layout breakpoints to `if ui.available_width() >= <bp_px>`. Pins `eframe = "0.31"` in generated `Cargo.toml`.
  - `iced` (`iced = "0.13"`): Generates `pub struct <Component>`, `pub enum Message`, `pub fn update(&mut self, message: Message) -> iced::Task<Message>` (returning `Task::none()`), and `pub fn view(&self) -> iced::Element<'_, Message>` targeting `iced 0.13` (`iced::application`). Lowers interactive button states to `button::Status` closures and layout breakpoints to `iced::widget::responsive`. Pins `iced = "0.13"` in generated `Cargo.toml`.
- **Single-File & Diagnostic Boundaries:** `convert-html` and `convert-jsx` continue returning pure Rust snippets without project scaffolding; `src/porter/gui_hints.rs` keeps target `src/ui_hints.rs` read-only diagnostic output when structural native modules are written under `src/converted/*.rs`.

### 3. Bounded Scanner, Sanitization, Diagnostics & Token Economics (`src/safety.rs`, `src/mcp.rs`)

- **Shared `O(n)` Scanner Caps (in `src/safety.rs`):**
  - `MAX_BLOCK_SCAN_BYTES`: `64 KiB` per `<style>`, `<script>`, or Tailwind config block.
  - `MAX_NESTING_DEPTH`: `64` levels for HTML/JSX trees, CSS blocks, and JS hook expressions.
  - `MAX_EXTRACTED_ITEMS`: `256` items per block (style declarations, handler summaries, custom tokens).
  - `MAX_SRCSET_CANDIDATES`: `32` candidates per `srcset` attribute.
  - `MAX_SRCSET_URL_BYTES`: `2048` bytes per `srcset` URL.
  - Exceeding any cap halts scanning of that span immediately in `O(1)` cleanup and emits an `OpaqueSpan { kind: StyleBlock | ScriptBlock | TailwindConfig | HookDeps | Srcset, byte_offset: usize, reason: ByteCap | DepthCap | ItemCap | UnsupportedSyntax }` record.
- **Diagnostic Schemas (`LoweringLoss`):**
  - `LoweringLoss { category: CssEffect | CosmeticBreakpoint | InlineStyle | UnmappedToken, token: String, occurrences: usize }`.
  - Per-file unmapped Tailwind comments cap at `12` unique tokens plus `// ... +K more unmapped classes (see PORTING_MANIFEST.json)`.
  - `PORTING_MANIFEST.json` stores `lowering_losses` bounded to per-category totals plus at most `64` unique sample tokens per project so manifest size stays bounded on large repositories.
- **Output Sanitization (`src/safety.rs`):**
  - All generated Rust identifiers pass through an ASCII `[A-Za-z0-9_]` sanitizer: empty post-sanitization strings fall back to `item`; identifiers starting with a digit or matching Rust keywords / strict reserved identifiers (`self`, `Self`, `super`, `crate`, `_`) are prefixed with `r_`; per-scope deterministic collision disambiguation appends `_2`, `_3`, ... when normalized identifiers collide.
  - All emitted Rust string literals (`Leaf.label`, `StateSlot.initial_literal`, class strings) pass through mandatory Rust string-literal escaping (`escape_debug()`).
  - Control characters (`\x00..=\x1F`, `\x7F`), Unicode BiDi overrides (`U+202A..=U+202E`, `U+2066..=U+2069`), and zero-width characters (`U+200B..=U+200D`, `U+FEFF`) are stripped from all emitted strings and comments.
  - Unparsed source excerpts and `LoweringLoss` notes are emitted solely as escaped single-line `//` comments (newlines normalized to spaces, never `/* ... */`).
- **MCP Output Bounds (`src/mcp.rs`):**
  - MCP tool responses return compact structured summaries (`LoweringLoss` counts by category, output paths, line ranges, hook stub totals) enforcing a `32 KiB` cumulative output byte cap. When per-file summary entries would exceed `32 KiB`, remaining entries are omitted deterministically and `truncated_files_count` is included in `structuredContent`.

### 4. PR #1 Hardening, `srcset`, React Hooks & Artifact-Gated `verify`

- **HTML Living Standard `srcset` Tokenizer (`src/html_convert.rs`):** Replaces naive `.split(',')` with a single-pass state machine matching the HTML Living Standard image candidate string algorithm (skip leading ASCII whitespace, scan URL up to whitespace unless trailing comma separates candidates, parse width `w` or pixel density `x` descriptor), enforcing `MAX_SRCSET_CANDIDATES = 32`, `MAX_SRCSET_URL_BYTES = 2048`, and an explicit URI scheme allowlist (`http`, `https`, and relative paths; rejecting `javascript:`, `data:`, and `vbscript:` unconditionally in `v0.3.1`).
- **Bounded React Hook Lowering (`src/jsx_convert.rs`):** Single-pass scanner matches `useEffect`, `useMemo`, `useCallback`, and `useContext`. For `useEffect`, distinguishes `[]` (mount-only effect), omitted dependency array (every-render with `TODO(rustport)` note), and `[a, b]` (tracked identifier dependencies), and detects top-level `return () =>` / `return function` cleanup while tracking brace depth and skipping string literals and comments to emit target-appropriate reactive effect blocks (`use_effect` / `create_effect` / `use_effect_with`) with a tagged cleanup skeleton comment. Complex dependency expressions fall back to `OpaqueSpan` / `TODO(rustport)`. `useMemo`, `useCallback`, and `useContext` emit tagged `// TODO(rustport): hook <name> [deps]` stubs counted by scanning emitted `.rs` files in `rustport status` and `rustport verify`.
- **Artifact-Gated `verify` (`src/verify.rs`):** Audits generated `src/routes.rs`, `src/commands.rs`, and `src/ui_hints.rs` only when each file exists on disk or is listed in `PORTING_MANIFEST.json`, checking brace/syntax balance and unresolved `TODO(rustport)` placeholders, and reports additive `hook_todo_count` and `lowering_loss_count` fields under `schema_version: 1`.

## Decisions

1. **Defer `slint` structural lowering to `v0.3.2`**
   - *Choice:* Keep `v0.3.1` Native GUI outputs `.rs`-only (`eframe 0.31` / `egui` and `iced 0.13`) under `src/converted/*.rs`.
   - *Rationale:* Preserves 1-to-1 `PORTING_STATE.json` and `--resume` semantics without prematurely introducing `outputs: Vec<ArtifactEntry>`, static `build.rs` generation, or triple-license notices before monorepo workspace root support lands.
   - *Alternative Considered:* Ship `slint` (`ui/*.slint` + `build.rs`) in `v0.3.1` — Rejected by author: breaks 1-to-1 `PORTING_STATE.json`, risks clobbering user `build.rs` files before workspace root awareness exists, and adds a third GUI target API to maintain alongside Tailwind lowering.

2. **Sequence `v0.3.0` hardening & API pinning as PR #1 inside `v0.3.1`**
   - *Choice:* Land `srcset` tokenizer, shared `O(n)` scanner caps/sanitizers, artifact-gated `verify`, and pinned `eframe 0.31` / `iced 0.13` versions as the first PR of `v0.3.1`.
   - *Rationale:* Establishes security guardrails and verification baseline before new Tailwind and GUI emitters are built on top, avoiding an extra patch release cycle.
   - *Alternative Considered:* Cut a separate `v0.3.0.1` patch release first — Rejected by author: adds release/CI overhead for a single-maintainer project when `v0.3.1` is immediately next in sequence.

3. **Pure-`std` `src/tailwind.rs` compiler with static ordered lookup tables**
   - *Choice:* Build a table-driven, pure-`std` Tailwind compiler supporting verbatim Web v3/v4 class preservation and Native GUI (`egui`/`iced`) lowering across palette colors, formula spacing/sizing, typography, borders/radius, layout/grid/scroll, interactive/dark variants, and hybrid breakpoints, with deduplicated `LoweringLoss` for CSS-only effects.
   - *Rationale:* Delivers Tailwind porting without violating the zero-dependency invariant, while static slice ordering lets `v0.3.3` Custom Mapping Rules prepend overrides without modifying emitters.
   - *Alternative Considered:* Minimal Tailwind allowlist (spacing/colors only) — Rejected by author: omits layout, interactive/dark variants, responsive breakpoints, and custom tokens needed for desktop GUI porting.

4. **Hybrid responsive breakpoint strategy for Native GUI**
   - *Choice:* Lower layout-changing breakpoints (`flex-col md:flex-row`, `grid-cols-1 lg:grid-cols-3`, `hidden md:flex`) to runtime viewport width checks (`ui.available_width()` / `iced::widget::responsive`), and resolve cosmetic/sizing breakpoints (`p-4 md:p-6`, `text-sm lg:text-base`) statically using largest-defined-breakpoint precedence with overridden tokens logged in `LoweringLoss`.
   - *Rationale:* Preserves runtime desktop window resizing behavior where layout structure changes, while avoiding combinatorial `if/else` branching across spacing/font tokens.
   - *Alternative Considered:* Pure runtime branching for all breakpoints or pure static resolution for all breakpoints — Rejected by author: pure runtime bloats generated Rust code across every padding/text token, while pure static breaks responsive layout switches when resizing desktop windows.

5. **Closed Two-Tier IR (`LayoutNode` + `InteractionContract`) in `src/gui_ir.rs`**
   - *Choice:* Separate visual layout topology from state slots and action signatures in a target-agnostic IR shared across `.html`, JSX/TSX, and SFC inputs.
   - *Rationale:* Allows immediate-mode (`egui`) and MVU (`iced`) emitters to consume one normalized tree without duplicating front-end parsers.
   - *Alternative Considered:* Direct per-input emission from HTML/JSX/SFC directly to `egui`/`iced` strings — Rejected by author: creates an `M x N` matrix of duplicated layout, wrapper-collapse, and Tailwind lowering logic.

## Risks / Trade-offs

- **Downstream `eframe`/`egui` and `iced` API churn across minor versions** → Mitigated by pinning explicit versions (`iced = "0.13"` with `iced::application` + `Task::none()`, `eframe = "0.31"` re-exporting `egui`) in generated `Cargo.toml`, persisting `target_crate_version` in `PORTING_MANIFEST.json`, and documenting that MSRV `1.70` applies to the `rustport` CLI binary rather than generated desktop crates.
- **Parser DoS or Rust comment/string-literal injection from untrusted `.html`/`<style>`/`<script>`/`on*` inputs** → Mitigated by `O(n)` single-pass scanners with hard byte/depth/item caps (`OpaqueSpan` fallback), `[A-Za-z0-9_]` identifier allowlisting with collision disambiguation, mandatory `escape_debug()` string escaping, control/BiDi/zero-width stripping, and escaped single-line `//`-only comments.
- **MCP context window inflation on large Tailwind projects** → Mitigated by single-child unstyled wrapper collapse, deduplicated per-file TODO comments capped at `12` unique tokens + `+K more`, bounded `PORTING_MANIFEST.json` `lowering_losses` (64 unique samples max), and compact MCP summaries under a `32 KiB` cumulative output byte cap with `truncated_files_count`.
- **Mixed responsive classes on one element (layout + cosmetic)** → Layout switches dynamically at runtime while cosmetic padding/text resolves statically; overridden cosmetic tokens are recorded in `LoweringLoss` so developers can audit them.
- **Delayed hardening fixes for `v0.3.0` users until `v0.3.1` ships** → Accepted trade-off from sequencing hardening as PR #1 of `v0.3.1` rather than a separate `v0.3.0.1` release.

## Migration Plan

1. **PR #1 (Hardening & Verify Baseline):** Land `srcset` tokenizer, shared `O(n)` scanner caps and output sanitizers in `src/safety.rs`, artifact-gated `verify` coverage, and pinned `eframe 0.31` / `iced 0.13` versions + additive manifest fields (`framework`, `target_crate_version`). Verify all existing `v0.3.0` tests and fixture repos pass without migration steps, including a unit test confirming `v0.3.0`'s hand-rolled JSON parser ignores additive fields on downgrade.
2. **PR #2 (`src/tailwind.rs`):** Land Tailwind v3/v4 detection, Web verbatim class preservation + v3 `content` / v4 `@source` + framework config-hook wiring, Native GUI token tables, bounded `@theme` and static `tailwind.config.*` `theme.extend` extractor, hybrid breakpoints, and `LoweringLoss`.
3. **PR #3 (Unified Native GUI IR & Emitters + React Hooks + MCP Bounds):** Land `src/gui_ir.rs`, `src/gui_emit.rs`, standalone `.html`/JSX/SFC ingestion, bounded React hook lowering (`useEffect` + `TODO(rustport)` stubs), compact `32 KiB`-capped MCP summaries, and `docs/ROADMAP.md` update (`slint` moved to `v0.3.2`).
4. **Verification & Rollback:** Because all JSON/manifest additions are additive under `schema_version: 1` and `PORTING_STATE.json` stays 1-to-1, users can downgrade to `v0.3.0` or re-run `rustport port --resume` without state corruption. Every PR must pass `cargo test --locked`, `cargo clippy --all-targets -- -D warnings`, `cargo doc --no-deps`, and `python3 _tools/sync_check.py`.
