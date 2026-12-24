# Porting Plan: source -> Dioxus

- **Source (read-only):** `examples/ported-react-app/source`
- **Detected stack:** React (Web)
- **Target framework:** **Dioxus** (`dioxus`) -> Cross-platform (Web WASM + Desktop + Mobile)
- **Targets:** web-wasm, desktop, mobile, ssr

## Plus
- Single codebase for Web (WASM), Desktop, and Mobile
- RSX syntax and hooks feel familiar to React/JS developers
- Supports automatic HTML/JSX/SFC -> RSX conversion in rustport
- Fullstack SSR and server functions available out of the box

## Minus
- Ready-made UI component ecosystem is smaller than React/npm
- Compile times are heavier than JS/Vite toolchains
- WASM bundle size is larger than vanilla JS frontends

## Converted HTML/JSX/SFC Modules
- `src/converted/index.rs`
- `src/converted/app.rs`

## Styles
Copied stylesheets and the converted modules whose source markup references classes (same directory tree heuristic):
- `src/style.css` -> `assets/src/style.css` (used by: `src/converted/app.rs`)

## Assets
- `public/logo.svg` -> `assets/public/logo.svg` (referenced by: `src/converted/app.rs`)
- `src/style.css` -> `assets/src/style.css` (unreferenced)

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `src/App.tsx`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
