# tailwind-compiler Specification

## Purpose

Define the behavioral contract for detecting Tailwind CSS v3 and v4 configurations, preserving utility class tokens verbatim for Rust web targets, and lowering Tailwind classes into native GUI layout, styling, interactive states, theme variants, and hybrid responsive behavior for `egui` and `iced`.

## Requirements

### Requirement: Tailwind v3 and v4 Project Detection

The system MUST detect Tailwind CSS v3 (`tailwind.config.*`, `@tailwind` directives) and v4 (`@import "tailwindcss"`, `@theme`, `@utility`) configurations in source projects and record the detected Tailwind version in `PORTING_MANIFEST.json` under additive `schema_version: 1`.

#### Scenario: Tailwind v3 configuration detected
- **WHEN** a source project contains `tailwind.config.js` or CSS files with `@tailwind utilities`
- **THEN** the system records Tailwind v3 in the manifest and enables Tailwind v3 build wiring for web targets

#### Scenario: Tailwind v4 CSS entry detected
- **WHEN** a source project contains CSS files with `@import "tailwindcss"` or `@theme` blocks
- **THEN** the system records Tailwind v4 in the manifest and enables Tailwind v4 build wiring for web targets

### Requirement: Web Target Tailwind Class Preservation and Build Wiring

For `dioxus`, `leptos`, and `yew` targets, the system MUST preserve all Tailwind utility class tokens verbatim—including arbitrary values, variants, and dynamic expressions (`cn`, `clsx`, ternaries)—and write config-only Rust source scanning (`content: ["./src/**/*.rs"]` for v3; `@source "./src/**/*.rs";` for v4) plus framework CSS hooks (`Dioxus.toml`, `Cargo.toml`, or `Trunk.toml`).

#### Scenario: Arbitrary values and dynamic class expressions preserved
- **WHEN** a web component contains arbitrary values (`bg-[#1e293b]`, `w-[320px]`), stacked variants (`dark:hover:bg-slate-800`), or `clsx`/`cn` expressions
- **THEN** the emitted Rust web component retains those class tokens and dynamic class logic verbatim

#### Scenario: Version-appropriate source scanning and config hook written
- **WHEN** a Tailwind v3 or v4 project is ported to `dioxus`, `leptos`, or `yew`
- **THEN** the generated configuration adds `./src/**/*.rs` via `content` (v3) or `@source` (v4) and writes the target framework's CSS hook config without spawning external subprocesses

### Requirement: Native GUI Core Tailwind Token Lowering

For `egui` and `iced` targets, the system MUST lower default Tailwind colors (`slate` through `rose` across `50`–`950`, `white`, `black`, `transparent`, `/N` opacity, arbitrary hex), formula spacing and sizing (`n * 4.0` px, fractions, `w-full`, arbitrary px), typography, borders, radius, and flex/grid/scroll/visibility classes into native GUI primitives.

#### Scenario: Palette colors and arbitrary hex lower to native color values
- **WHEN** an element specifies `bg-slate-900/80` and `text-[#38bdf8]` for `egui` or `iced`
- **THEN** the system resolves exact RGBA color values using the built-in Tailwind palette and emits native `Color32` (`egui`) or `Color` (`iced`) expressions

#### Scenario: Formula spacing and flex layout lower to native containers
- **WHEN** a container specifies `flex flex-row gap-4 p-6 items-center w-full`
- **THEN** the system lowers spacing using `n * 4.0` px (`16.0` gap, `24.0` padding) and emits a horizontal full-width aligned container in `egui` or `iced`

### Requirement: Interactive and Dark Theme Variant Lowering

For `egui` and `iced` targets, the system MUST normalize stacked variants (`dark:` -> responsive -> interactive) and lower `hover:`, `active:`, `focus:`, `disabled:`, and `dark:` utility variants into target-appropriate state checks and theme branches.

#### Scenario: Interactive variants lower to native control status branches
- **WHEN** a button specifies `bg-blue-600 hover:bg-blue-700 disabled:opacity-50`
- **THEN** `iced` output lowers the states into `button::Status` styling branches and `egui` output lowers them into `response.hovered()` and `ui.add_enabled(...)` checks

#### Scenario: Dark mode variant lowers to runtime theme check
- **WHEN** an element specifies `bg-white dark:bg-slate-900`
- **THEN** `egui` output branches on `ui.visuals().dark_mode` and `iced` output branches on the active theme mode

### Requirement: Hybrid Responsive Breakpoint Lowering

Using canonical Tailwind thresholds (`sm: 640`, `md: 768`, `lg: 1024`, `xl: 1280`, `2xl: 1536` px), the system MUST lower layout-changing breakpoints (axis, grid columns, visibility) to runtime width checks, and MUST resolve cosmetic or sizing breakpoints statically using largest-defined-breakpoint precedence while recording overridden classes in `LoweringLoss`.

#### Scenario: Layout-changing breakpoint lowers to runtime width check
- **WHEN** a container specifies `flex-col md:flex-row` or `hidden md:flex`
- **THEN** `egui` output branches on `ui.available_width() >= 768.0` and `iced` output wraps the subtree in `iced::widget::responsive`

#### Scenario: Cosmetic breakpoint resolves statically with LoweringLoss
- **WHEN** an element specifies `p-4 md:p-6 text-sm lg:text-base`
- **THEN** the system applies the largest defined breakpoint value (`p-6`, `text-base`) statically and records the overridden mobile tokens in `LoweringLoss`

### Requirement: Bounded Custom Token Extraction

The system MUST extract custom brand color and spacing tokens from CSS `@theme` blocks and static string/numeric literal key-value pairs in `tailwind.config.*` `theme.extend` within bounded scan limits, emitting `OpaqueSpan` and falling back to built-in defaults on dynamic JS expressions or cap hits.

#### Scenario: Custom CSS theme token resolves in native GUI output
- **WHEN** a stylesheet defines `--color-brand: #0ea5e9;` inside `@theme` and a component uses `bg-brand`
- **THEN** the system resolves `bg-brand` to `#0ea5e9` when emitting `egui` or `iced` code

#### Scenario: Static tailwind.config.js theme.extend token resolves and dynamic JS falls back safely
- **WHEN** `tailwind.config.js` defines static literals under `theme.extend.colors` alongside a dynamic JS expression
- **THEN** the extractor resolves the static literal color token and records `OpaqueSpan` for the dynamic expression without failing

#### Scenario: Oversized Tailwind config hits scan cap safely
- **WHEN** a `tailwind.config.js` file exceeds the 64 KiB block scan cap
- **THEN** the extractor stops at the cap, emits an `OpaqueSpan` warning, and continues lowering using the default Tailwind tables

### Requirement: Deduplicated LoweringLoss Reporting for Non-Mappable Effects

For Tailwind classes without a direct native GUI equivalent (such as `backdrop-blur`, `animate-*`, `before:`/`after:`, `prose`, and arbitrary `calc()`), the system MUST emit deduplicated `LoweringLoss` records, cap per-file unmapped comments to `12` unique tokens plus `+K more`, and bound manifest sample tokens to `64` per project.

#### Scenario: Unmappable CSS effect emits deduplicated LoweringLoss record
- **WHEN** a native GUI component repeats `backdrop-blur-md` and `animate-pulse` across multiple elements
- **THEN** the system records each unique unmapped token once in `LoweringLoss` and emits deduplicated single-line `//` comments capped at 12 unique tokens per file
