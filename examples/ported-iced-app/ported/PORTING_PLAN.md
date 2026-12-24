# Porting Plan: source -> iced

- **Source (read-only):** `examples\ported-iced-app\source`
- **Detected stack:** Electron (Desktop)
- **Target framework:** **iced** (`iced`) -> Desktop + Web WASM (Retained / Elm-like)
- **Targets:** desktop, web-wasm

## Plus
- Clean, predictable Elm-style unidirectional state architecture
- Smooth native GPU rendering with low memory usage
- Battle-tested in large projects (e.g. COSMIC Desktop)

## Minus
- Smaller widget ecosystem than web or Qt
- Requires UI redesign when porting from HTML/CSS
- API still sees breaking changes across releases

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
