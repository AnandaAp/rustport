# Porting Plan: source -> Tauri v2

- **Source (read-only):** `\\?\examples\ported-release-studio-app\source`
- **Detected stack:** Electron (Desktop), Nuxt (Web), Vue (Web), Node.js Backend
- **Target framework:** **Tauri v2** (`tauri`) -> Hybrid Desktop (Rust backend + Web UI)
- **Targets:** desktop, mobile

## Plus
- Fastest migration path for Electron/Web apps while keeping the UI identical
- Much smaller installer size and RAM footprint than Electron
- Uses the operating system's native WebView

## Minus
- UI layer remains HTML/CSS/JS rather than 100% pure Rust
- Minor rendering differences across OS WebViews (WebKitGTK vs WebView2)
- Still requires a frontend build step if the UI uses a JS framework

## Converted HTML/JSX/SFC Modules
- _(none -> convert/design UI manually for this framework)_

## Skipped With Reason
- `components/ArtifactCard.vue` (framework_no_html_target)
- `components/ChannelNav.vue` (framework_no_html_target)
- `pages/channels.vue` (framework_no_html_target)
- `pages/index.vue` (framework_no_html_target)
- `pages/releases/[id].vue` (framework_no_html_target)

## Tauri IPC Commands
Detected Electron IPC channels (starter `#[tauri::command]` stubs generated at `src/commands.rs`):

| Electron Channel | Tauri Command | Direction | Source Files |
| --- | --- | --- | --- |
| `studio:check-updates` | `studio_check_updates` | handle + invoke | `electron/main.ts, electron/preload.ts` |
| `studio:export-notes` | `studio_export_notes` | handle + invoke | `electron/main.ts, electron/preload.ts` |
| `studio:open-bundle` | `studio_open_bundle` | handle + invoke | `electron/main.ts, electron/preload.ts` |
| `studio:sign-artifact` | `studio_sign_artifact` | handle + invoke | `electron/main.ts, electron/preload.ts` |

## Styles
Copied stylesheets and the converted modules whose source markup references classes (same directory tree heuristic):
- `assets/css/main.css` -> `assets/assets/css/main.css` [Tailwind entry] (no converted module references classes)
- `assets/css/status.module.css` -> `assets/assets/css/status.module.css` (no converted module references classes)

## Assets
- `assets/css/main.css` -> `assets/assets/css/main.css` (unreferenced)
- `assets/css/status.module.css` -> `assets/assets/css/status.module.css` (unreferenced)
- `public/studio-icon.svg` -> `assets/public/studio-icon.svg` (unreferenced)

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
