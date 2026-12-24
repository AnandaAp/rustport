# Porting Plan: source -> Yew

- **Source (read-only):** `examples\ported-yew-app\source`
- **Detected stack:** React (Web)
- **Target framework:** **Yew** (`yew`) -> Web (WASM)
- **Targets:** web-wasm, ssr

## Plus
- Extensive community documentation and real-world examples
- Stable, straightforward component architecture
- Supports automatic HTML/JSX/SFC -> html! conversion in rustport

## Minus
- Feature cadence is slower than Dioxus and Leptos
- Virtual DOM overhead is heavier than fine-grained signals
- Does not target native desktop directly

## Converted HTML/JSX/SFC Modules
- `src/converted/index.rs`
- `src/converted/app.rs`

## Styles
Copied stylesheets and the converted modules whose source markup references classes (same directory tree heuristic):
- `src/style.css` -> `assets/src/style.css` (used by: `src/converted/app.rs`)

## Assets
- `src/style.css` -> `assets/src/style.css` (unreferenced)

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `src/App.tsx`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
