# slint-native-gui-emitter Specification

## Purpose

Define target-agnostic lowering from `GuiDocument` into one consistent standard Slint project layout (`build.rs` + `ui/app.slint` + optional `ui/converted/*.slint`, pinning `slint = "1.9"` and `slint-build = "1.9"`) with single-pass interpolation escaping, identifier sanitization, and pure-`std` `verify` auditing.

## ADDED Requirements

### Requirement: Standard Slint Layout and build.rs Wiring

The system MUST always emit one consistent Slint scaffold layout for `--framework slint`: `build.rs` (`slint_build::compile("ui/app.slint").unwrap()`), `ui/app.slint` exporting `AppWindow`, `[dependencies] slint = "1.9"` and `[build-dependencies] slint-build = "1.9"` in generated `Cargo.toml`, and `slint::include_modules!()` in `src/main.rs`. When UI files are converted, the system MUST emit `ui/converted/<module>.slint` and import them in `ui/app.slint` in deterministic lexicographical order using POSIX `/` separators; when 0 UI files are converted, `ui/app.slint` MUST be a minimal starter `AppWindow` (no inline `slint::slint!` fallback branch). On `--resume`, existing `ui/app.slint` MUST be preserved unless `--force` is passed.

#### Scenario: Converting HTML/JSX to slint emits .slint components and build.rs
- **WHEN** a project with HTML/JSX UI files is ported with `--framework slint`
- **THEN** the output contains `ui/app.slint` with sorted POSIX `/` imports, `ui/converted/*.slint`, `build.rs`, `slint = "1.9"` and `slint-build = "1.9"` in `Cargo.toml`, and `slint::include_modules!()` in `src/main.rs`

#### Scenario: Empty Slint scaffold uses the same standard build.rs layout
- **WHEN** a project with no convertible UI files is ported with `--framework slint`
- **THEN** the output still uses `build.rs`, a minimal starter `ui/app.slint`, and `slint::include_modules!()` in `src/main.rs` without branching to an inline `slint::slint!` macro

### Requirement: Slint Interpolation Escaping, Keyword Sanitization, and Pure-Std Verify Auditing

The system MUST escape `\`, `"`, `\n`, `\r`, `\t`, `\0`, and `\{` in a single pass (neutralizing both `\{expr}` and `\\{expr}`), strip BiDi/zero-width characters, sanitize Slint reserved keywords, leading digits, and `-`/`_` identifier equivalence collisions deterministically, and audit `ui/**/*.slint` during `rustport verify` using pure-`std` lexical checks (balanced `{}` outside strings/comments, zero unescaped `\{`, exact lowercase `.slint` suffix, symlink/reparse-point rejection, no external Slint binary).

#### Scenario: Hostile string with Slint interpolation syntax is neutralized
- **WHEN** source markup contains text `Hello \{root.secret}` or `Path \\{root.secret}`
- **THEN** the emitted `.slint` file escapes the characters in a single pass so Slint renders them as literal text without evaluating an interpolation expression

#### Scenario: Hyphen and underscore identifier collision is deduplicated
- **WHEN** a source component defines both `foo-bar` and `foo_bar` state or callback identifiers
- **THEN** `sanitize_slint_ident()` emits distinct deterministic Slint identifiers so `slint-build` does not fail on duplicate symbols
