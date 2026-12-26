# native-gui-lowering Specification (v0.3.3 Delta)

## Purpose

Extend the canonical `native-gui-lowering` specification with interactive state fields, type-checked deterministic literal/toggle `onClick` lowering, cleaner disabled button emission, `<img>` texture-loader hints for `egui` and `iced`, and additive `.slint` artifact tracking in `PORTING_STATE.json`.

## ADDED Requirements

### Requirement: Deterministic State & onClick Lowering for egui and iced

The system MUST extract top-level React `useState` and Vue `<script setup>` `ref` literal declarations in bounded `O(n)` time into typed fields (`bool`, `i64`, `f64`, `String`) on generated `egui` `*State` and `iced` structs, and lower deterministic literal-assignment (`SetLiteral`) and boolean-toggle (`ToggleBool`) `onClick` handlers into runnable Rust updates (`egui`) and deduplicated `PascalCase` `Message` / `update()` arms returning `Task::none()` (`iced`), degrading any slot-type mismatch or complex handler to `deterministic_effect: None` with an explicit `// TODO(rustport):` marker and `LoweringLoss` entry.

#### Scenario: Literal and toggle onClick setters lower to runnable egui/iced code
- **WHEN** a TSX component declares `const [dark, setDark] = useState(false)` and `<button onClick={() => setDark(!dark)}>Toggle</button>`
- **THEN** `egui` emits `self.dark = !self.dark;` inside the button click branch and `iced` emits a `Message` variant handled in `update()` returning `Task::none()`

#### Scenario: Mismatched state slot type degrades safely to TODO
- **WHEN** a handler attempts to toggle a `StateValueType::String` slot or assign a string literal to a `StateValueType::Int` slot
- **THEN** `deterministic_effect` resolves to `None`, a `LoweringLoss` entry is recorded, and the emitter outputs an explicit `// TODO(rustport):` stub instead of uncompilable Rust

#### Scenario: Complex handler preserves explicit TODO marker
- **WHEN** a button uses `<button onClick={() => handleRollback(id)}>Rollback</button>`
- **THEN** the emitter preserves a `// TODO(rustport):` marker without fabricating business logic

### Requirement: Cleaner Disabled Buttons and Image Texture Hints

The system MUST omit redundant click-TODO blocks on statically `disabled` buttons without custom click handlers (preserving handlers on dynamically disabled expressions) and emit escaped single-line `egui_extras` / `TextureHandle` loader hints for `<img>` elements.

#### Scenario: Statically disabled button omits redundant click TODO
- **WHEN** an HTML/JSX button has a static `disabled` attribute and no `onClick` handler
- **THEN** the emitted `egui` code renders a disabled button without an empty `if response.clicked() { // TODO(rustport): ... }` block

## MODIFIED Requirements

### Requirement: Resolved Target Persistence and 1-to-1 State Compatibility

The system MUST persist resolved UI target options (`framework` and `target_crate_version`) in `PORTING_MANIFEST.json` under additive `schema_version: 1`, maintain a 1-to-1 source-to-`.rs` mapping in `PORTING_STATE.json` for `egui`/`iced` targets, and additively track generated `ui/converted/<module>.slint` modules in `PORTING_STATE.json` (while tracking `ui/app.slint` and `build.rs` in `written_files` and auditing them directly on disk in `rustport verify`) so `--resume` and `verify` runs do not drift.

#### Scenario: Manifest persists resolved native GUI target metadata
- **WHEN** a project is ported to `egui`, `iced`, or `slint`
- **THEN** `PORTING_MANIFEST.json` records `framework` and `target_crate_version` additively under `schema_version: 1`, and `PORTING_STATE.json` tracks each source file's emitted `src/converted/<module>.rs` or `ui/converted/<module>.slint` artifact (while `build.rs` and `ui/app.slint` are verified directly on disk) without false orphan warnings

#### Scenario: Resumed port reuses persisted target version
- **WHEN** a user runs `rustport port --resume` on an existing native GUI port
- **THEN** the system reads the persisted target options from `PORTING_MANIFEST.json` and emits code consistent with the pinned crate version
