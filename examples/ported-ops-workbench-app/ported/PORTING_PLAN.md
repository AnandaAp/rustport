# Porting Plan: source -> Dioxus

- **Source (read-only):** `\\?\examples\ported-ops-workbench-app\source`
- **Detected stack:** React (Web), Vite (Web)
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
- `src/converted/incident_row.rs`
- `src/converted/metric_card.rs`
- `src/converted/sidebar.rs`
- `src/converted/ops_context.rs`
- `src/converted/main.rs`
- `src/converted/dashboard.rs`
- `src/converted/deployments.rs`
- `src/converted/settings.rs`

## Styles
Copied stylesheets and the converted modules whose source markup references classes (same directory tree heuristic):
- `src/styles/badge.module.css` -> `assets/src/styles/badge.module.css` (no converted module references classes)
- `src/styles/theme.css` -> `assets/src/styles/theme.css` [Tailwind entry] (no converted module references classes)

## Assets
- `public/brand-mark.svg` -> `assets/public/brand-mark.svg` (referenced by: `src/converted/index.rs`, `src/converted/sidebar.rs`)
- `public/robots.txt` -> `assets/public/robots.txt` (unreferenced)
- `src/styles/badge.module.css` -> `assets/src/styles/badge.module.css` (unreferenced)
- `src/styles/theme.css` -> `assets/src/styles/theme.css` (referenced by: `src/converted/main.rs`)

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `src/App.tsx`
- [ ] `src/api/opsClient.ts`
- [ ] `src/components/IncidentRow.tsx`
- [ ] `src/components/MetricCard.tsx`
- [ ] `src/components/Sidebar.tsx`
- [ ] `src/context/OpsContext.tsx`
- [ ] `src/main.tsx`
- [ ] `src/pages/Dashboard.tsx`
- [ ] `src/pages/Deployments.tsx`
- [ ] `src/pages/Settings.tsx`
- [ ] `src/store/incidentStore.ts`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
