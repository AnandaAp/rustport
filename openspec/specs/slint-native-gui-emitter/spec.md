# slint-native-gui-emitter Specification

## Purpose

Define target-agnostic lowering from `GuiDocument` into one consistent standard Slint project layout (`build.rs` + `ui/app.slint` + optional `ui/converted/*.slint`, pinning `slint = "1.9"` and `slint-build = "1.9"`) with single-pass interpolation escaping, identifier sanitization, and pure-`std` `verify` auditing.

## Requirements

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

### Requirement: AppWindow Callback Forwarding and Main Stubs
When emitting Slint components, the system MUST derive `ui/app.slint` callback forwarding and `src/main.rs` stubs from one `SlintComponentInterface` per component sorted by module stem, forwarding only non-deterministic callbacks (excluding inline `SetLiteral`/`ToggleBool` handlers), deduplicating via `sanitize_slint_ident` and `is_rust_reserved_ident`, and capping at `MAX_APPWINDOW_CALLBACKS = 256`.

#### Scenario: Non-deterministic component callbacks forward to AppWindow and main.rs
- **WHEN** `rustport port --framework slint` converts a component whose `onClick` handler cannot be lowered inline as a literal assignment or boolean toggle
- **THEN** `ui/converted/<module>.slint` declares the callback, `ui/app.slint` forwards it onto `AppWindow` using the unique sanitized module stem prefix, and `src/main.rs` emits a matching `app.on_<ident>(|| { ... })` stub

#### Scenario: Colliding module-callback combinations deduplicate deterministically
- **WHEN** converted modules `a_b` with callback `c` and `a` with callback `b_c` (or hyphen/underscore equivalents) are forwarded onto `AppWindow`
- **THEN** the system sorts components by `mod_name` and assigns distinct collision-free `AppWindow` callback identifiers that match 1-to-1 between `ui/app.slint` and `src/main.rs`

#### Scenario: Forwarded callbacks exceeding MAX_APPWINDOW_CALLBACKS truncate cleanly
- **WHEN** converted Slint components collectively expose more than `256` non-deterministic callbacks
- **THEN** `ui/app.slint` and `src/main.rs` forward the first `256` callbacks in sorted module order and emit a single overflow `// TODO(rustport):` comment

### Requirement: Slint Callback Resume Drift Warnings and Aligned TODO Counting
The system MUST tag generated Slint `src/main.rs` callback stubs with `// TODO(rustport): slint-callback`, report aligned `hook_todo_count` plus additive `slint_callback_todo_count` across `status --json` and `verify --json` under `schema_version: 1`, persist `slint_callbacks_fingerprint` in `PORTING_MANIFEST.json`, and emit a non-fatal `--resume` drift warning when preserved `ui/app.slint` or `src/main.rs` diverges from the planned callback fingerprint.

#### Scenario: Slint main.rs callback stubs report aligned counts in status and verify
- **WHEN** `rustport status --json` and `rustport verify --json` run on a Slint target project whose `src/main.rs` contains `N` `// TODO(rustport): slint-callback` stubs
- **THEN** `status` and `verify` report the same `hook_todo_count` and both report `slint_callback_todo_count = N`

#### Scenario: Resume warns when converted component callbacks drift from preserved app.slint
- **WHEN** `rustport port --framework slint --resume` converts an updated component whose callback fingerprint differs from `slint_callbacks_fingerprint` in `PORTING_MANIFEST.json` while preserving existing `ui/app.slint` and `src/main.rs`
- **THEN** the existing `ui/app.slint` and `src/main.rs` remain untouched and `rustport` emits a non-fatal drift warning noting that `--force` or manual wiring is needed
