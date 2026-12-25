# Porting Plan: source -> Axum

- **Source (read-only):** `\\?\examples\ported-release-studio-app\source`
- **Detected stack:** Electron (Desktop), Nuxt (Web), Vue (Web), Node.js Backend
- **Target framework:** **Axum** (`axum`) -> Web Backend / API (serve static UI)
- **Targets:** server, api, ssr

## Plus
- Fast, memory-efficient, and production-hardened
- Great fit for incremental migration (strangler pattern)
- Mature Tower middleware ecosystem

## Minus
- Server/API layer only; does not provide a client GUI
- Async Tokio and lifetime concepts have an initial learning curve

## Converted HTML/JSX/SFC Modules
- _(none -> convert/design UI manually for this framework)_

## Skipped With Reason
- `components/ArtifactCard.vue` (framework_no_html_target)
- `components/ChannelNav.vue` (framework_no_html_target)
- `pages/channels.vue` (framework_no_html_target)
- `pages/index.vue` (framework_no_html_target)
- `pages/releases/[id].vue` (framework_no_html_target)

## Backend Routes
Detected backend HTTP endpoints (starter Axum router stub generated at `src/routes.rs`):

| Method | Axum Path | Handler | Source File | Source Framework |
| --- | --- | --- | --- | --- |
| `GET` | `/api/channels` | `get_api_channels` | `server/routes/channels.ts` | Express |
| `PUT` | `/api/channels/{name}/freeze` | `put_api_channels_name_freeze` | `server/routes/channels.ts` | Express |
| `GET` | `/api/health` | `get_api_health` | `server/index.ts` | Express |
| `GET` | `/api/releases` | `get_api_releases` | `server/routes/releases.ts` | Express |
| `POST` | `/api/releases` | `post_api_releases` | `server/routes/releases.ts` | Express |
| `GET` | `/api/releases/{id}` | `get_api_releases_id` | `server/routes/releases.ts` | Express |
| `DELETE` | `/api/releases/{id}` | `delete_api_releases_id` | `server/routes/releases.ts` | Express |
| `GET` | `/api/releases/{id}/artifacts/{*file_path}` | `get_api_releases_id_artifacts_file_path` | `server/routes/releases.ts` | Express |
| `POST` | `/api/releases/{id}/promote` | `post_api_releases_id_promote` | `server/routes/releases.ts` | Express |
| `GET` | `/api/version` | `get_api_version` | `server/index.ts` | Express |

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
