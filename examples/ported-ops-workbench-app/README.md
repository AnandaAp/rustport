# Ported Ops Workbench App Example (Medium-Scale Multi-Target)

A medium-scale, full-featured **Cloud Incident & Deployment Workbench**
(React 19 + TypeScript + Vite + Tailwind CSS v4) ported end-to-end across
three Rust target frameworks from the same source tree:

- `source/` — 16-file application tree:
  - `package.json`, `index.html` (responsive `srcset`, `<style>`, `<script>`, inline `style="..."`)
  - `src/styles/theme.css` (`@import "tailwindcss";` + `@theme` design tokens `--color-brand`, `--color-surface`, `--color-accent`, `--color-danger`, `--spacing-card`, `--radius-panel`)
  - `src/styles/badge.module.css` (CSS Module, copied as asset without global wiring)
  - `src/context/OpsContext.tsx`, `src/App.tsx`, `src/main.tsx`
  - `src/components/Sidebar.tsx` (`hidden md:flex` responsive nav), `MetricCard.tsx` (`dark:*`, `shadow-md`, `backdrop-blur-sm`), `IncidentRow.tsx` (HTML `disabled` vs Tailwind `disabled:opacity-50`)
  - `src/pages/Dashboard.tsx` (`useState`, `useContext`, `useMemo`, `useCallback`, `useEffect` mount+cleanup, reactive deps, and opaque deps; responsive `grid-cols-1 md:grid-cols-2 lg:grid-cols-4`; `overflow-y-auto` incident queue)
  - `src/pages/Deployments.tsx` (environment filter tabs, dry-run toggle, rollback banner, frozen maintenance action)
  - `src/pages/Settings.tsx` (webhook/Slack form inputs, escalation toggle, save notice)
  - `src/api/opsClient.ts` & `src/store/incidentStore.ts` (non-UI TypeScript logic tracked in `pending` / `next_batch`)
  - `public/brand-mark.svg` & `public/robots.txt` (static assets)
- `ported/` — **Dioxus 0.6** web scaffold (`--framework dioxus`):
  - Tailwind CSS v4 `@source "../src";` injection + `Dioxus.toml` stylesheet wiring
  - Raw Tailwind utility classes preserved in `rsx!`
  - Bounded React hook lowering (`use_context`, `use_memo`, `use_callback`, `use_effect` cleanup/deps/opaque-deps) with `hook_todo_count: 8` reported identically by `rustport status` and `rustport verify`
- `ported-egui/` — **egui (`eframe 0.31`)** native desktop GUI scaffold (`--framework egui`):
  - `@theme` design tokens resolved into `egui::Color32` / `egui::Margin` / `egui::CornerRadius`
  - Responsive `egui::Grid` column branching (`1` / `2` / `4` columns), `dark:` visuals, `egui::ScrollArea`, and typed `DashboardState` slots (`search_query: String`, `only_unacked: bool`)
  - Explicit `LoweringLoss` diagnostics (`lowering_loss_count: 33`) in `PORTING_MANIFEST.json`, `PORTING_PLAN.md`, and `rustport verify`
- `ported-iced/` — **iced (`iced 0.13`)** native desktop GUI scaffold (`--framework iced`):
  - `theme.extended_palette().is_dark` dark-mode closures, `responsive(...)` layout branching, `scrollable(...)`, and deduplicated `Message` enum variants (`SetSearchQuery`, `SetOnlyUnacked`, `OnResetFilters`, etc.)
  - Explicit `LoweringLoss` diagnostics (`lowering_loss_count: 33`) and `target_crate_version: "0.13"`

## Reproduction Commands

```bash
rustport port --source examples/ported-ops-workbench-app/source \
  --output examples/ported-ops-workbench-app/ported \
  --framework dioxus --copy-assets --no-config --json

rustport port --source examples/ported-ops-workbench-app/source \
  --output examples/ported-ops-workbench-app/ported-egui \
  --framework egui --copy-assets --no-config --json

rustport port --source examples/ported-ops-workbench-app/source \
  --output examples/ported-ops-workbench-app/ported-iced \
  --framework iced --copy-assets --no-config --json
```

Verify any target:

```bash
rustport status --output examples/ported-ops-workbench-app/ported --json
rustport verify --output examples/ported-ops-workbench-app/ported --json
```

Absolute source paths in the generated manifests and plans were normalized to
repo-relative paths for this commit. This directory is excluded from the
crates.io package (`exclude = ["examples/**", ...]`).
