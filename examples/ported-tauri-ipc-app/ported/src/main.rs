pub mod commands;

// Ported with rustport (source).
fn main() {
    tauri::Builder::default()
        .invoke_handler(commands::invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
