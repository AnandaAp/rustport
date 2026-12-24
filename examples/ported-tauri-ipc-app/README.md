# Ported Electron IPC -> Tauri v2 Example

![Electron IPC to Tauri v2 Diagram](preview.svg)

An Electron TypeScript `ipcMain` / `ipcRenderer` project ported to a **Tauri v2** scaffold via `rustport`:

```bash
rustport port --source examples/ported-tauri-ipc-app/source \
  --output examples/ported-tauri-ipc-app/ported \
  --framework tauri --copy-assets --no-config --json
```

Extracts `notes:read` (`handle + invoke`), `window:minimize` (`on + send (event)`), and `app:getVersion` (`ipcRenderer.invoke`) into `ported/src/commands.rs` (`#[tauri::command]` + `invoke_handler`) and `ported/PORTING_PLAN.md`.
