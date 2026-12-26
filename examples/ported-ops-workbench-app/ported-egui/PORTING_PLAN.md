# Porting Plan: source -> egui (eframe)

- **Source (read-only):** `\\?\C:\Users\anand\StudioProjects\LocalMachine\rustport\examples\ported-ops-workbench-app\source`
- **Detected stack:** React (Web), Vite (Web)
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
- `src/converted/app.rs`
- `src/converted/incident_row.rs`
- `src/converted/metric_card.rs`
- `src/converted/sidebar.rs`
- `src/converted/ops_context.rs`
- `src/converted/main.rs`
- `src/converted/dashboard.rs`
- `src/converted/deployments.rs`
- `src/converted/settings.rs`

## Native GUI Layout & Widget Mapping Hints
Detected HTML/JSX/SFC, Qt, and Tkinter/Tk layout & widget patterns mapped to **egui (eframe)** (starter reference table generated at `src/ui_hints.rs`):

| Category | Source Pattern | Source Kind | Target Mapping | Notes | Count | Source Files |
| --- | --- | --- | --- | --- | --- | --- |
| layout | `flex-col / column` | HTML/JSX/SFC | `ui.vertical(\|ui\| { ... })` | Top-to-bottom container layout | 16 | `src/App.tsx, src/components/IncidentRow.tsx, src/components/MetricCard.tsx, src/components/Sidebar.tsx, src/pages/Dashboard.tsx, src/pages/Deployments.tsx (+1 more)` |
| layout | `<nav>/<header>/<aside>` | HTML/JSX/SFC | `egui::TopBottomPanel / egui::SidePanel` | Persistent chrome around main content | 8 | `index.html, src/App.tsx, src/components/Sidebar.tsx, src/pages/Dashboard.tsx, src/pages/Deployments.tsx, src/pages/Settings.tsx` |
| layout | `CSS grid / grid-cols-*` | HTML/JSX/SFC | `egui::Grid::new("id").show(ui, \|ui\| { ... })` | 2D aligned rows and columns | 3 | `src/pages/Dashboard.tsx` |
| layout | `overflow-scroll/auto` | HTML/JSX/SFC | `egui::ScrollArea::vertical().show(ui, \|ui\| { ... })` | Overflow scrolling container | 2 | `src/pages/Dashboard.tsx, src/pages/Deployments.tsx` |
| layout | `flex / flex-row` | HTML/JSX/SFC | `ui.horizontal(\|ui\| { ... })` | Left-to-right container layout | 1 | `index.html` |
| widget | `<label>/<h1-h6>/<p>/<span>` | HTML/JSX/SFC | `ui.label("Text") / ui.heading("Title")` | Static or dynamic text display | 38 | `index.html, src/components/IncidentRow.tsx, src/components/MetricCard.tsx, src/components/Sidebar.tsx, src/context/OpsContext.tsx, src/pages/Dashboard.tsx (+2 more)` |
| widget | `<button>` | HTML/JSX/SFC | `if ui.button("Label").clicked() { ... }` | Clickable action trigger | 21 | `src/App.tsx, src/components/IncidentRow.tsx, src/components/Sidebar.tsx, src/context/OpsContext.tsx, src/pages/Dashboard.tsx, src/pages/Deployments.tsx (+1 more)` |
| widget | `<input type="checkbox">` | HTML/JSX/SFC | `ui.checkbox(&mut state.checked, "Label")` | Boolean toggle control | 4 | `src/components/IncidentRow.tsx, src/pages/Dashboard.tsx, src/pages/Deployments.tsx, src/pages/Settings.tsx` |
| widget | `<input>` | HTML/JSX/SFC | `ui.text_edit_singleline(&mut state.text)` | Editable single-line string field | 3 | `src/pages/Dashboard.tsx, src/pages/Settings.tsx` |
| widget | `<img>/<svg>/<canvas>` | HTML/JSX/SFC | `ui.image(...) / ui.allocate_painter(...)` | Raster image, vector graphic, or custom drawing | 2 | `index.html, src/components/Sidebar.tsx` |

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
