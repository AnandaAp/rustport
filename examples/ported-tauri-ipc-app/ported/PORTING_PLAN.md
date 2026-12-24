# Porting Plan: source -> Tauri v2

- **Source (read-only):** `examples\ported-tauri-ipc-app\source`
- **Detected stack:** Electron (Desktop)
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

## Tauri IPC Commands
Detected Electron IPC channels (starter `#[tauri::command]` stubs generated at `src/commands.rs`):

| Electron Channel | Tauri Command | Direction | Source Files |
| --- | --- | --- | --- |
| `app:getVersion` | `app_get_version` | ipcRenderer.invoke | `src/preload.ts` |
| `notes:read` | `notes_read` | handle + invoke | `src/main.ts, src/preload.ts` |
| `window:minimize` | `window_minimize` | on + send (event) | `src/main.ts, src/preload.ts` |

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `src/main.ts`
- [ ] `src/preload.ts`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
