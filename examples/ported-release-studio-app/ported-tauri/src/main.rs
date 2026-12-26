pub mod commands;

// Ported with rustport (source).
// TODO(security): Restrict IPC access via Tauri 2 capabilities (`src-tauri/capabilities/*.json`),
// configure a strict CSP in `tauri.conf.json`, keep `withGlobalTauri: false`, and validate all
// IPC arguments/paths inside every handler in `src/commands.rs`.
fn main() {
    tauri::Builder::default()
        .invoke_handler(commands::invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
