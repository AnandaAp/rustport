# Porting Plan: source -> egui (eframe)

- **Source (read-only):** `\\?\examples\ported-login-egui\source`
- **Detected stack:** JavaScript/TypeScript
- **Target framework:** **egui (eframe)** (`egui`) -> Desktop + Web WASM (Immediate Mode)
- **Targets:** desktop, web-wasm

## Plus
- Fast to build internal tools, dashboards, inspectors, and editors
- Runs on both native Desktop and Web WASM from one codebase
- Minimal setup and fast iteration for a Rust GUI framework

## Minus
- Not suited for pixel-perfect HTML/CSS layouts or SEO websites
- Complex visual styling is more limited than web CSS
- Less suited for consumer mobile apps

## Converted HTML/JSX/SFC Modules
- `src/converted/index.rs`
- `src/converted/mfa_dialog.rs`

## Skipped With Reason
- `src/auth.css` (copy_assets_not_requested)

## Native GUI Layout & Widget Mapping Hints
Detected HTML/JSX/SFC, Qt, and Tkinter/Tk layout & widget patterns mapped to **egui (eframe)** (starter reference table generated at `src/ui_hints.rs`):

| Category | Source Pattern | Source Kind | Target Mapping | Notes | Count | Source Files |
| --- | --- | --- | --- | --- | --- | --- |
| layout | `<form>` | HTML/JSX/SFC | `egui::Grid::new("id").show(ui, \|ui\| { ... })` | 2D aligned rows and columns | 1 | `index.html` |
| layout | `<nav>/<header>/<aside>` | HTML/JSX/SFC | `egui::TopBottomPanel / egui::SidePanel` | Persistent chrome around main content | 1 | `index.html` |
| layout | `CSS grid / grid-cols-*` | HTML/JSX/SFC | `egui::Grid::new("id").show(ui, \|ui\| { ... })` | 2D aligned rows and columns | 1 | `index.html` |
| layout | `flex-col / column` | HTML/JSX/SFC | `ui.vertical(\|ui\| { ... })` | Top-to-bottom container layout | 1 | `index.html` |
| widget | `<label>/<h1-h6>/<p>/<span>` | HTML/JSX/SFC | `ui.label("Text") / ui.heading("Title")` | Static or dynamic text display | 8 | `index.html, src/mfa-dialog.html` |
| widget | `<button>` | HTML/JSX/SFC | `if ui.button("Label").clicked() { ... }` | Clickable action trigger | 3 | `index.html, src/mfa-dialog.html` |
| widget | `<input>` | HTML/JSX/SFC | `ui.text_edit_singleline(&mut state.text)` | Editable single-line string field | 3 | `index.html, src/mfa-dialog.html` |
| widget | `<input type="checkbox">` | HTML/JSX/SFC | `ui.checkbox(&mut state.checked, "Label")` | Boolean toggle control | 1 | `index.html` |
| widget | `<select>` | HTML/JSX/SFC | `egui::ComboBox::from_label("Pick").selected_text(...)` | Select one value from a list | 1 | `index.html` |

## Source Files Pending Manual / Agent-Assisted Porting
- _(no code files detected)_

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
