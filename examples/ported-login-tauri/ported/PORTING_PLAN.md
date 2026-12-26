# Porting Plan: source -> Tauri v2

- **Source (read-only):** `\\?\examples\ported-login-tauri\source`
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

## Skipped With Reason
- `renderer/login.html` (framework_no_html_target)
- `renderer/login.css` (copy_assets_not_requested)

## Tauri IPC Commands
Detected Electron IPC channels (starter `#[tauri::command]` stubs generated at `src/commands.rs`):

| Electron Channel | Tauri Command | Direction | Source Files |
| --- | --- | --- | --- |
| `auth:get-session` | `auth_get_session` | handle + invoke | `main/auth-ipc.ts, preload/bridge.ts` |
| `auth:list-devices` | `auth_list_devices` | handle + invoke | `main/auth-ipc.ts, preload/bridge.ts` |
| `auth:lock-vault` | `auth_lock_vault` | on + send (event) | `main/auth-ipc.ts, preload/bridge.ts` |
| `auth:login` | `auth_login` | handle + invoke | `main/auth-ipc.ts, preload/bridge.ts` |
| `auth:logout` | `auth_logout` | handle + invoke | `main/auth-ipc.ts, preload/bridge.ts` |
| `auth:verify-mfa` | `auth_verify_mfa` | handle + invoke | `main/auth-ipc.ts, preload/bridge.ts` |

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `main/auth-ipc.ts`
- [ ] `preload/bridge.ts`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
