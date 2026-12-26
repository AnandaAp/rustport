# Porting Plan: source -> Leptos

- **Source (read-only):** `\\?\examples\ported-release-studio-app\source`
- **Detected stack:** Electron (Desktop), Nuxt (Web), Vue (Web), Node.js Backend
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
- `src/converted/artifact_card.rs`
- `src/converted/channel_nav.rs`
- `src/converted/channels.rs`
- `src/converted/index.rs`
- `src/converted/id.rs`

## Styles
Copied stylesheets and the converted modules whose source markup references classes (same directory tree heuristic):
- `assets/css/main.css` -> `assets/assets/css/main.css` [Tailwind entry] (no converted module references classes)
- `assets/css/status.module.css` -> `assets/assets/css/status.module.css` (no converted module references classes)

## Assets
- `assets/css/main.css` -> `assets/assets/css/main.css` (unreferenced)
- `assets/css/status.module.css` -> `assets/assets/css/status.module.css` (unreferenced)
- `public/studio-icon.svg` -> `assets/public/studio-icon.svg` (referenced by: `src/converted/channel_nav.rs`, `src/converted/index.rs`)

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `components/ArtifactCard.vue`
- [ ] `components/ChannelNav.vue`
- [ ] `electron/main.ts`
- [ ] `electron/preload.ts`
- [ ] `pages/channels.vue`
- [ ] `pages/index.vue`
- [ ] `pages/releases/[id].vue`
- [ ] `server/index.ts`
- [ ] `server/routes/channels.ts`
- [ ] `server/routes/releases.ts`
- [ ] `tailwind.config.js`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
