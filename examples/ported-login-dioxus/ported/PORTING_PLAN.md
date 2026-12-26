# Porting Plan: source -> Dioxus

- **Source (read-only):** `\\?\examples\ported-login-dioxus\source`
- **Detected stack:** Next.js (Web), React (Web)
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
- `src/converted/page.rs`
- `src/converted/page_2.rs`
- `src/converted/auth_badge.rs`

## Routes
Detected file-based page routes (starter router stub generated at `src/routes.rs` for Dioxus, Leptos, and Yew):

| Route | Source Page | Converted Module | Source Framework |
| --- | --- | --- | --- |
| `/login` | `app/login/page.tsx` | `src/converted/page.rs` | Next.js App Router |
| `/register` | `app/register/page.tsx` | `src/converted/page_2.rs` | Next.js App Router |

## Styles
Copied stylesheets and the converted modules whose source markup references classes (same directory tree heuristic):
- `src/styles/theme.css` -> `assets/src/styles/theme.css` [Tailwind entry] (no converted module references classes)

## Assets
- `public/brand-mark.svg` -> `assets/public/brand-mark.svg` (referenced by: `src/converted/page.rs`)
- `src/styles/theme.css` -> `assets/src/styles/theme.css` (unreferenced)

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `app/login/page.tsx`
- [ ] `app/register/page.tsx`
- [ ] `src/components/AuthBadge.tsx`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
