# Porting Plan: source -> Leptos

- **Source (read-only):** `\\?\examples\ported-login-leptos\source`
- **Detected stack:** SvelteKit (Web)
- **Target framework:** **Leptos** (`leptos`) -> Web Fullstack (WASM)
- **Targets:** web-wasm, ssr, hydration

## Plus
- High web runtime performance without a virtual DOM
- Integrated SSR, hydration, and server functions
- Supports automatic HTML/JSX/SFC -> view! conversion in rustport
- Clean, ergonomic signal-based state management

## Minus
- Web-focused rather than native desktop GUI
- Steeper learning curve for macros, lifetimes, and signals
- Longer compile times on large projects

## Converted HTML/JSX/SFC Modules
- `src/converted/page.rs`
- `src/converted/page_2.rs`

## Routes
Detected file-based page routes (starter router stub generated at `src/routes.rs` for Dioxus, Leptos, and Yew):

| Route | Source Page | Converted Module | Source Framework |
| --- | --- | --- | --- |
| `/login` | `src/routes/login/+page.svelte` | `src/converted/page.rs` | SvelteKit |
| `/reset-password` | `src/routes/reset-password/+page.svelte` | `src/converted/page_2.rs` | SvelteKit |

## Styles
Copied stylesheets and the converted modules whose source markup references classes (same directory tree heuristic):
- `src/app.css` -> `assets/src/app.css` [Tailwind entry] (used by: `src/converted/page.rs`, `src/converted/page_2.rs`)

## Assets
- `src/app.css` -> `assets/src/app.css` (unreferenced)
- `static/shield.svg` -> `assets/static/shield.svg` (unreferenced)

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `src/routes/login/+page.svelte`
- [ ] `src/routes/reset-password/+page.svelte`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
