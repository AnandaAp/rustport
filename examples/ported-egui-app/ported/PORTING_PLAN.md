# Porting Plan: source -> egui (eframe)

- **Source (read-only):** `examples\ported-egui-app\source`
- **Detected stack:** Electron (Desktop)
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
- _(none -> convert/design UI manually for this framework)_

## Skipped With Reason
- `index.html` (framework_no_html_target)

## Source Files Pending Manual / Agent-Assisted Porting
- _(no code files detected)_

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
