# Proposal

## Why

In `v0.3.0`, `rustport` emits only flat widget summary comments (`src/ui_hints.rs` in generated target crates, produced by `src/porter/gui_hints.rs`) for Native GUI targets (`egui`, `iced`, `slint`), skips inline `<style>` and `<script>` bodies in standalone `.html` files, and maps `useEffect` without dependency arrays or cleanup structure. Users porting Tailwind web apps or standalone HTML/CSS/JS pages to `egui`, `iced`, or Rust web frameworks (`dioxus`, `leptos`, `yew`) need structural UI and Tailwind lowering, pinned target crate versions, and bounded parser hardening without breaking `rustport`'s pure-`std`, zero-`unsafe`, MSRV `1.70`, and additive `schema_version: 1` invariants.

## What Changes

- **PR #1 — Hardening Baseline & API Pinning (`v0.3.0` carry-over):**
  - Replace naive comma splitting in `src/html_convert.rs` (`srcset`) with an HTML Living Standard `srcset` tokenizer enforcing 32-candidate and 2048-byte URL caps plus `http`/`https`/relative scheme allowlisting.
  - Extend `rustport verify` to audit generated `src/routes.rs`, `src/commands.rs`, and `src/ui_hints.rs`, gated on artifact presence or manifest registration so existing `v0.3.0` repos without those files pass on upgrade.
  - Pin generated Native GUI crate versions explicitly (`iced = "0.13"` using `iced::application` and `Task::none()`, and `eframe = "0.31"` re-exporting `egui`) and persist resolved UI target options (`framework`, `target_crate_version`) in `PORTING_MANIFEST.json` to prevent `--resume` drift.
  - Document that MSRV `1.70` applies to the `rustport` CLI binary, not generated desktop crates.
- **Tailwind Porting (`src/tailwind.rs` — pure-`std`, `O(n)`, table-driven):**
  - **Web targets (`dioxus`, `leptos`, `yew`):** Tailwind v3 (`tailwind.config.*`, `@tailwind`) and v4 (`@import "tailwindcss"`, `@theme`, `@utility`) detection, verbatim preservation of all Tailwind utility class tokens (arbitrary values, variants, dynamic `cn`/`clsx`/ternary expressions), v3 `content: ["./src/**/*.rs"]` or v4 `@source "./src/**/*.rs";` wiring, and framework config pre-build hooks (`Dioxus.toml`, `Cargo.toml` `[package.metadata.leptos]`, `Trunk.toml`).
  - **Native GUI targets (`egui`, `iced`):** Default Tailwind color palette (`slate`..`rose` x `50..950`, `white`/`black`/`transparent`, opacity `/N`, arbitrary hex), formula-based spacing and sizing (`n * 4.0` px, fractions, `w-full`, arbitrary px), typography, borders/radius, layout/grid/scroll, interactive states (`hover:`, `active:`, `focus:`, `disabled:`), `dark:` mode, bounded `@theme` and static `tailwind.config.*` `theme.extend` custom token extraction, and **hybrid responsive breakpoints** (runtime width checks via `ui.available_width()` / `iced::widget::responsive` for layout-changing breakpoints such as `flex-col md:flex-row` and `hidden md:flex`; largest-defined-breakpoint static resolution for cosmetic/sizing breakpoints such as `p-4 md:p-6`), with deduplicated `LoweringLoss` records for non-mappable CSS effects.
- **Unified Structural UI & State Lowering (`egui` & `iced`):**
  - Introduce a closed Two-Tier IR (`LayoutNode` + `InteractionContract`) accepting standalone `.html` (inline `style=""` layout allowlist, bounded `<style>`/`<script>` summaries, `on*` handlers), JSX/TSX, and SFC inputs into `egui` (`struct State` + immediate-mode tree) and `iced` (`struct` + `enum Message` + `update()`/`view()`), keeping outputs `.rs`-only under `src/converted/*.rs` and preserving 1-to-1 `PORTING_STATE.json`.
  - Keep single-file converters (`convert-html`, `convert-jsx`) returning pure snippet output, and keep generated `src/ui_hints.rs` read-only diagnostic output when structural native code is emitted.
- **Bounded Structural React Hook Lowering (Web targets):**
  - Extract simple identifier dependency arrays (`[]`, omitted, `[a, b]`) and top-level cleanup presence (`return () => ...`) for `useEffect`, and emit tagged `TODO(rustport)` stubs for `useMemo`, `useCallback`, and `useContext` (counted in `rustport status` and `verify`).
- **Parser DoS/Injection Guardrails & MCP Token Bounds:**
  - Use `O(n)` single-pass streaming byte scanners with hard caps on bytes scanned per block, nesting depth, and extracted item counts (`OpaqueSpan` fallback).
  - Allowlist `[A-Za-z0-9_]` for generated identifiers with deterministic collision disambiguation, escape emitted Rust string literals, strip control and Unicode BiDi/zero-width characters, and emit unparsed source text only in escaped single-line `//` comments (never `/* ... */`).
  - Collapse single-child unstyled wrapper nodes, deduplicate unmapped Tailwind TODOs per file (capped at 12 unique tokens + `+K more`), and return compact structured summaries in MCP responses under a 32 KiB cumulative output byte cap.
- **Roadmap Reordering (`docs/ROADMAP.md`):**
  - Move `slint` structural lowering (`ui/*.slint`, static `build.rs`, multi-artifact state tracking, triple-license notice) to `v0.3.2` alongside Monorepo Multi-Crate Workspaces and `rustport.toml` v2, followed by Custom Mapping Rules in `v0.3.3` (overriding `src/tailwind.rs` lookup tables) and Static HTML Reports in `v0.3.4`.

## Capabilities

### New Capabilities

- `tailwind-compiler`: Pure-`std` Tailwind v3/v4 token compiler, bounded `@theme` and static `tailwind.config.*` extractor, Web class/config-hook parity, and Native GUI (`egui`/`iced`) layout, style, variant, and hybrid responsive breakpoint lowering with deduplicated `LoweringLoss`.
- `native-gui-lowering`: Closed Two-Tier IR (`LayoutNode` + `InteractionContract`) lowering standalone `.html` (inline `style=""`, bounded `<style>`/`<script>` summaries, `on*` handlers), JSX/TSX, and SFC inputs into pinned `eframe 0.31` (`egui`) and `iced 0.13` `.rs` modules.
- `react-hook-lowering`: Bounded single-pass structural lowering for web React hooks (`useEffect` dependency forms and top-level cleanup detection, plus tagged `TODO(rustport)` stubs for `useMemo`, `useCallback`, and `useContext`).
- `parser-hardening-and-verify`: HTML-spec `srcset` tokenizer, single-pass `O(n)` bounded parser DoS/injection guardrails, and artifact-gated `rustport verify` coverage for generated `routes.rs`, `commands.rs`, and `ui_hints.rs`.

### Modified Capabilities

## Impact

- **Codebase:** New `src/tailwind.rs`, `src/gui_ir.rs`, and `src/gui_emit.rs` modules, plus updates to `src/safety.rs`, `src/scanner.rs`, `src/frameworks.rs`, `src/html_parser.rs`, `src/html_convert.rs`, `src/jsx_convert.rs`, `src/sfc_convert.rs`, `src/porter/`, `src/templates.rs`, `src/verify.rs`, `src/mcp.rs`, and `src/main.rs`.
- **Schemas & Compatibility:** Existing CLI flags and JSON schemas remain additive under `schema_version: 1`; behavioral deltas are limited to `srcset` scheme filtering and artifact-gated `verify` checks on pre-existing `src/routes.rs`, `src/commands.rs`, or `src/ui_hints.rs` files.
- **Dependencies & Invariants:** Zero external crates (`Cargo.lock` = 1 package), zero `unsafe`, MSRV `1.70` for the CLI binary, `--locked` builds, and `_tools/sync_check.py` parity across all manifests and docs.
