# Ported Release Studio App Example (Medium-Scale Full-Stack Vue + Express + Electron)

A medium-scale, full-stack **Release & Artifact Distribution Studio**
(Vue 3 SFC + Nuxt + Tailwind CSS v3 + Express HTTP API + Electron IPC)
ported end-to-end across three Rust target frameworks from the same
15-file source tree:

- `source/` — 15-file application tree:
  - `package.json`, `tailwind.config.js` (static JS custom theme tokens: `studio`, `ink`, `mint`, `amberalert`, `spacing.panel`), `assets/css/main.css` (`@tailwind base/components/utilities`), `assets/css/status.module.css` (CSS Module copied without global wiring), `public/studio-icon.svg`
  - `pages/index.vue`, `pages/releases/[id].vue`, `pages/channels.vue`, `components/ArtifactCard.vue`, `components/ChannelNav.vue` (Vue 3 `<script setup lang="ts">`, `ref`, `defineProps`, `v-if`/`v-else`, `v-for`, `@click`, `dark:*`, HTML `disabled` vs `disabled:opacity-50`)
  - `server/index.ts`, `server/routes/releases.ts`, `server/routes/channels.ts` (Express REST API with path params `:id`, `:name`, and catch-all `*filePath`)
  - `electron/main.ts`, `electron/preload.ts` (4 Electron IPC channels: `studio:open-bundle`, `studio:sign-artifact`, `studio:export-notes`, `studio:check-updates`)
- `ported/` — **Leptos 0.7** web scaffold (`--framework leptos`):
  - Vue 3 SFC semantic lowering (`signal(...)` including homogeneous `vec![...]` arrays, `<Show when=move || sig.get()>`, `<For each=move || sig.get()>`, `on:click`), asset path rewriting (`assets/public/studio-icon.svg`), and Tailwind v3 `tailwind.config.js` + `index.html` stylesheet wiring
- `ported-axum/` — **Axum 0.8** HTTP API scaffold (`--framework axum`):
  - Multi-file Express route extraction into `src/routes.rs` with Axum 0.8 `matchit` syntax (`/api/releases/{id}`, `/api/releases/{id}/artifacts/{*file_path}`, `/api/channels/{name}/freeze`) and grouped HTTP methods
- `ported-tauri/` — **Tauri v2** desktop IPC scaffold (`--framework tauri`):
  - Merged Electron `ipcMain.handle` + `ipcRenderer.invoke` channels into `src/commands.rs` (`#[tauri::command]` + `tauri::generate_handler![...]`)

## Reproduction Commands

```bash
rustport port --source examples/ported-release-studio-app/source \
  --output examples/ported-release-studio-app/ported \
  --framework leptos --copy-assets --no-config --json

rustport port --source examples/ported-release-studio-app/source \
  --output examples/ported-release-studio-app/ported-axum \
  --framework axum --copy-assets --no-config --json

rustport port --source examples/ported-release-studio-app/source \
  --output examples/ported-release-studio-app/ported-tauri \
  --framework tauri --copy-assets --no-config --json
```

Absolute source paths in the generated manifests and plans were normalized to
repo-relative paths for this commit. In `PORTING_MANIFEST.json`, `warnings`
tracks CLI, discovery, and safety warnings (such as caps or skipped files),
while per-component handler/script TODOs are emitted inline in the generated
starter scaffolds and summarized in `PORTING_PLAN.md`. This directory is
excluded from the crates.io package (`exclude = ["examples/**", ...]`).
