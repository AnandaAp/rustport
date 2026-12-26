# Porting Plan: source -> Yew

- **Source (read-only):** `\\?\examples\ported-login-yew\source`
- **Detected stack:** Astro (Web), Vue (Web)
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
- `src/converted/login_card.rs`
- `src/converted/login.rs`

## Routes
Detected file-based page routes (starter router stub generated at `src/routes.rs` for Dioxus, Leptos, and Yew):

| Route | Source Page | Converted Module | Source Framework |
| --- | --- | --- | --- |
| `/login` | `src/pages/login.astro` | `src/converted/login.rs` | Astro |

## Styles
Copied stylesheets and the converted modules whose source markup references classes (same directory tree heuristic):
- `src/styles/auth.css` -> `assets/src/styles/auth.css` [Tailwind entry] (no converted module references classes)

## Assets
- `public/lock.svg` -> `assets/public/lock.svg` (referenced by: `src/converted/login_card.rs`)
- `src/styles/auth.css` -> `assets/src/styles/auth.css` (unreferenced)

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `src/components/LoginCard.vue`
- [ ] `src/pages/login.astro`
- [ ] `tailwind.config.js`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
