# Porting Plan: source -> iced

- **Source (read-only):** `\\?\C:\Users\anand\StudioProjects\LocalMachine\rustport\examples\ported-ops-workbench-app\source`
- **Detected stack:** React (Web), Vite (Web)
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
Detected HTML/JSX/SFC, Qt, and Tkinter/Tk layout & widget patterns mapped to **iced** (starter reference table generated at `src/ui_hints.rs`):

| Category | Source Pattern | Source Kind | Target Mapping | Notes | Count | Source Files |
| --- | --- | --- | --- | --- | --- | --- |
| layout | `flex-col / column` | HTML/JSX/SFC | `column![...].spacing(8)` | Top-to-bottom container layout | 16 | `src/App.tsx, src/components/IncidentRow.tsx, src/components/MetricCard.tsx, src/components/Sidebar.tsx, src/pages/Dashboard.tsx, src/pages/Deployments.tsx (+1 more)` |
| layout | `<nav>/<header>/<aside>` | HTML/JSX/SFC | `container(row![...]) / container(column![...])` | Persistent chrome around main content | 8 | `index.html, src/App.tsx, src/components/Sidebar.tsx, src/pages/Dashboard.tsx, src/pages/Deployments.tsx, src/pages/Settings.tsx` |
| layout | `CSS grid / grid-cols-*` | HTML/JSX/SFC | `column![row![...], row![...]]` | 2D aligned rows and columns | 3 | `src/pages/Dashboard.tsx` |
| layout | `overflow-scroll/auto` | HTML/JSX/SFC | `scrollable(column![...])` | Overflow scrolling container | 2 | `src/pages/Dashboard.tsx, src/pages/Deployments.tsx` |
| layout | `flex / flex-row` | HTML/JSX/SFC | `row![...].spacing(8)` | Left-to-right container layout | 1 | `index.html` |
| widget | `<label>/<h1-h6>/<p>/<span>` | HTML/JSX/SFC | `text("Text")` | Static or dynamic text display | 38 | `index.html, src/components/IncidentRow.tsx, src/components/MetricCard.tsx, src/components/Sidebar.tsx, src/context/OpsContext.tsx, src/pages/Dashboard.tsx (+2 more)` |
| widget | `<button>` | HTML/JSX/SFC | `button("Label").on_press(Message::Clicked)` | Clickable action trigger | 21 | `src/App.tsx, src/components/IncidentRow.tsx, src/components/Sidebar.tsx, src/context/OpsContext.tsx, src/pages/Dashboard.tsx, src/pages/Deployments.tsx (+1 more)` |
| widget | `<input type="checkbox">` | HTML/JSX/SFC | `checkbox("Label", state.checked).on_toggle(Message::Toggled)` | Boolean toggle control | 4 | `src/components/IncidentRow.tsx, src/pages/Dashboard.tsx, src/pages/Deployments.tsx, src/pages/Settings.tsx` |
| widget | `<input>` | HTML/JSX/SFC | `text_input("Placeholder", &state.text).on_input(Message::Changed)` | Editable single-line string field | 3 | `src/pages/Dashboard.tsx, src/pages/Settings.tsx` |
| widget | `<img>/<svg>/<canvas>` | HTML/JSX/SFC | `image(...) / svg(...) / canvas(&state.program)` | Raster image, vector graphic, or custom drawing | 2 | `index.html, src/components/Sidebar.tsx` |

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
