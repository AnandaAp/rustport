# Porting Plan: source -> Slint

- **Source (read-only):** `\\?\examples\ported-login-slint\source`
- **Detected stack:** Static HTML/CSS/JS (Web)
- **Target framework:** **Slint** (`slint`) -> Desktop + Embedded + Web WASM
- **Targets:** desktop, embedded, web-wasm

## Plus
- Very lightweight footprint for desktop and embedded devices
- Clear separation between UI markup (.slint) and Rust logic
- Live preview and strong tooling support

## Minus
- Requires learning the .slint DSL
- Does not convert HTML/CSS directly
- Commercial licensing terms should be reviewed (GPL / Royalty-free)

## Converted HTML/JSX/SFC Modules
- _(none -> convert/design UI manually for this framework)_

## Skipped With Reason
- `login.html` (framework_no_html_target)
- `styles/kiosk.css` (copy_assets_not_requested)

## Native GUI Layout & Widget Mapping Hints
Detected HTML/JSX/SFC, Qt, and Tkinter/Tk layout & widget patterns mapped to **Slint** (starter reference table generated at `src/ui_hints.rs`):

| Category | Source Pattern | Source Kind | Target Mapping | Notes | Count | Source Files |
| --- | --- | --- | --- | --- | --- | --- |
| layout | `<form>` | HTML/JSX/SFC | `GridBox { Row { ... } }` | 2D aligned rows and columns | 1 | `login.html` |
| layout | `ColumnLayout` | Qt | `VerticalBox { ... }` | Top-to-bottom container layout | 1 | `ui/LoginWindow.qml` |
| layout | `RowLayout` | Qt | `HorizontalBox { ... }` | Left-to-right container layout | 1 | `ui/LoginWindow.qml` |
| widget | `Button` | Qt | `Button { text: "Label"; clicked => { ... } }` | Clickable action trigger | 3 | `ui/LoginWindow.qml` |
| widget | `<input>` | HTML/JSX/SFC | `LineEdit { text <=> root.value; }` | Editable single-line string field | 2 | `login.html` |
| widget | `TextField` | Qt | `LineEdit { text <=> root.value; }` | Editable single-line string field | 2 | `ui/LoginWindow.qml` |
| widget | `<button>` | HTML/JSX/SFC | `Button { text: "Label"; clicked => { ... } }` | Clickable action trigger | 1 | `login.html` |
| widget | `<label>/<h1-h6>/<p>/<span>` | HTML/JSX/SFC | `Text { text: "Text"; }` | Static or dynamic text display | 1 | `login.html` |
| widget | `CheckBox` | Qt | `CheckBox { text: "Label"; checked <=> root.checked; }` | Boolean toggle control | 1 | `ui/LoginWindow.qml` |
| widget | `ComboBox` | Qt | `ComboBox { model: [...]; current-value <=> root.selected; }` | Select one value from a list | 1 | `ui/LoginWindow.qml` |

## Source Files Pending Manual / Agent-Assisted Porting
- _(no code files detected)_

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
