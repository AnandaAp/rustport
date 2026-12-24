//! Electron -> Tauri v2 IPC stub extraction (`ipcMain.handle` / `ipcRenderer.invoke`)
//! and starter `#[tauri::command]` + `invoke_handler` scaffold generation (`src/commands.rs`).

use std::fs;
use std::io::Read;
use std::path::Path;

use crate::safety;
use crate::scanner::ProjectScan;

use super::backend_routes::{
    parse_quoted_string, read_ident_backwards, read_ident_forwards, sanitize_single_line,
    strip_line_comment,
};

/// Upper bound on extracted IPC commands to keep generated stubs and plans bounded.
const MAX_IPC_COMMANDS: usize = 256;
/// Per-file byte cap when inspecting Electron JS/TS files for IPC channels.
const MAX_IPC_FILE_BYTES: u64 = 256 * 1024;
/// Cumulative byte cap across all inspected Electron JS/TS files.
const MAX_TOTAL_IPC_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TauriIpcCommand {
    /// Original Electron IPC channel name (control & bidi chars stripped).
    pub(crate) channel: String,
    /// Unique Rust `snake_case` `#[tauri::command]` function name.
    pub(crate) command_name: String,
    /// Observed IPC usage (`"ipcMain.handle"`, `"ipcRenderer.invoke"`, or `"handle + invoke"`).
    pub(crate) direction: &'static str,
    /// Source-relative files referencing this IPC channel (POSIX slashes).
    pub(crate) source_files: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IpcSide {
    Main,
    Renderer,
}

/// Extract Electron IPC channels (`ipcMain.handle/handleOnce/on`,
/// `ipcRenderer.invoke/send/sendSync`) from scanned JS/TS source files without
/// following symlinks, respecting `--only` filters and the caller's remaining
/// byte budget. Returns `(commands, bytes_consumed)`.
pub(crate) fn extract_tauri_ipc_commands<F>(
    scan: &ProjectScan,
    remaining_budget: u64,
    file_filter: F,
) -> (Vec<TauriIpcCommand>, u64)
where
    F: Fn(&str) -> bool,
{
    let total_cap = remaining_budget.min(MAX_TOTAL_IPC_BYTES);
    let mut bytes_used: u64 = 0;

    // Accumulate `(channel, saw_main, saw_renderer, source_files)`
    let mut acc: Vec<(String, bool, bool, Vec<String>)> = Vec::new();

    let candidates = scan.code_files.iter().chain(scan.jsx_files.iter());

    for rel in candidates {
        if bytes_used >= total_cap {
            break;
        }
        if !file_filter(rel) {
            continue;
        }
        let ext = Path::new(rel)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "js" | "ts" | "mjs" | "cjs" | "jsx" | "tsx") {
            continue;
        }

        let src_path = scan.root.join(rel);
        let Ok(meta) = fs::symlink_metadata(&src_path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let remaining = total_cap.saturating_sub(bytes_used);
        let read_cap = remaining.min(MAX_IPC_FILE_BYTES);
        if read_cap == 0 {
            break;
        }
        let Ok(mut file) = safety::open_file_nofollow(&src_path) else {
            continue;
        };
        let Ok(open_meta) = file.metadata() else {
            continue;
        };
        if !open_meta.is_file() {
            continue;
        }
        let mut buf = Vec::new();
        if file
            .by_ref()
            .take(read_cap.saturating_add(1))
            .read_to_end(&mut buf)
            .is_err()
        {
            continue;
        }
        if buf.len() as u64 > read_cap {
            continue;
        }
        bytes_used = bytes_used.saturating_add(buf.len() as u64);
        let Ok(source) = String::from_utf8(buf) else {
            continue;
        };

        let clean_rel = sanitize_single_line(&rel.replace('\\', "/"));
        for (channel, side) in extract_ipc_from_source(&source) {
            let clean_ch = sanitize_single_line(channel.trim());
            if clean_ch.is_empty() {
                continue;
            }
            if let Some((_, saw_main, saw_renderer, files)) =
                acc.iter_mut().find(|(ch, _, _, _)| ch == &clean_ch)
            {
                match side {
                    IpcSide::Main => *saw_main = true,
                    IpcSide::Renderer => *saw_renderer = true,
                }
                if !files.contains(&clean_rel) {
                    files.push(clean_rel.clone());
                }
            } else if acc.len() < MAX_IPC_COMMANDS {
                acc.push((
                    clean_ch,
                    side == IpcSide::Main,
                    side == IpcSide::Renderer,
                    vec![clean_rel.clone()],
                ));
            }
        }
    }

    acc.sort_by(|a, b| a.0.cmp(&b.0));

    let mut used_names: Vec<String> = vec!["invoke_handler".to_string(), "main".to_string()];
    let mut commands = Vec::with_capacity(acc.len());
    for (channel, saw_main, saw_renderer, mut source_files) in acc {
        source_files.sort();
        let spaced: String = channel.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let base = safety::sanitize_ident(&spaced);
        let mut cmd_name = base.clone();
        let mut n = 2usize;
        while used_names.contains(&cmd_name) {
            cmd_name = format!("{base}_{n}");
            n += 1;
        }
        used_names.push(cmd_name.clone());

        let direction = match (saw_main, saw_renderer) {
            (true, true) => "handle + invoke",
            (true, false) => "ipcMain.handle",
            (false, true) => "ipcRenderer.invoke",
            (false, false) => "ipc",
        };
        commands.push(TauriIpcCommand {
            channel,
            command_name: cmd_name,
            direction,
            source_files,
        });
    }

    (commands, bytes_used)
}

fn extract_ipc_from_source(source: &str) -> Vec<(String, IpcSide)> {
    let mut out = Vec::new();
    for raw_line in source.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with("/*")
            || trimmed.starts_with('*')
        {
            continue;
        }
        let line = strip_line_comment(trimmed);
        let bytes = line.as_bytes();
        let mut in_quote: Option<u8> = None;
        let mut escaped = false;
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = in_quote {
                if escaped {
                    escaped = false;
                } else if b == b'\\' && q != b'`' {
                    escaped = true;
                } else if b == q {
                    in_quote = None;
                }
                i += 1;
                continue;
            }
            if matches!(b, b'\'' | b'"' | b'`') {
                in_quote = Some(b);
                i += 1;
                continue;
            }
            if b == b'.' {
                let recv = read_ident_backwards(line, i);
                let (method_raw, after_method) = read_ident_forwards(line, i + 1);
                let side = match (recv, method_raw) {
                    ("ipcMain", "handle" | "handleOnce" | "on") => Some(IpcSide::Main),
                    ("ipcRenderer", "invoke" | "send" | "sendSync") => Some(IpcSide::Renderer),
                    _ => None,
                };
                if let Some(side) = side {
                    let rest = line[after_method..].trim_start();
                    if let Some(after_paren) = rest.strip_prefix('(') {
                        if let Some((channel, _)) = parse_quoted_string(after_paren.trim_start()) {
                            out.push((channel, side));
                        }
                    }
                }
            }
            i += 1;
        }
    }
    out
}

/// Render a runnable Tauri v2 `src/commands.rs` with `#[tauri::command]` stubs
/// and a `pub fn invoke_handler()` wrapper around `tauri::generate_handler![...]`.
pub(crate) fn render_tauri_ipc_stub(commands: &[TauriIpcCommand]) -> Option<String> {
    if commands.is_empty() {
        return None;
    }

    let mut out = String::from(
        "//! Starter Tauri v2 IPC command stubs generated by rustport from Electron IPC.\n\
         //! Replace `serde_json::Value` with strongly-typed request/response structs as you port.\n\n",
    );

    for cmd in commands {
        let safe_ch_comment = sanitize_single_line(&cmd.channel);
        let safe_ch_str = safety::escape_rust_str(&cmd.channel);
        let safe_sources = cmd
            .source_files
            .iter()
            .map(|s| sanitize_single_line(s))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "// TODO: port Electron IPC channel \"{safe_ch_comment}\" ({}) from {safe_sources}\n",
            cmd.direction
        ));
        out.push_str("#[tauri::command]\n");
        out.push_str(&format!(
            "pub async fn {}(payload: Option<serde_json::Value>) -> Result<serde_json::Value, String> {{\n",
            cmd.command_name
        ));
        out.push_str("    let _ = payload;\n");
        out.push_str(&format!(
            "    Err(\"TODO: implement Tauri command for Electron IPC channel '{safe_ch_str}'\".to_string())\n"
        ));
        out.push_str("}\n\n");
    }

    out.push_str(
        "pub fn invoke_handler<R: tauri::Runtime>() -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {\n",
    );
    out.push_str("    tauri::generate_handler![\n");
    for cmd in commands {
        out.push_str(&format!("        {},\n", cmd.command_name));
    }
    out.push_str("    ]\n");
    out.push_str("}\n");

    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::SafetyLimits;
    use crate::scanner::scan_project;

    fn make_temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("tauri_ipc_{label}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn extracts_and_merges_electron_ipc_main_and_renderer_channels() {
        let dir = make_temp_dir("merge");
        fs::write(
            dir.join("main.ts"),
            "const { ipcMain } = require('electron');\n\
             ipcMain.handle('files:read', async (_e, path) => read(path));\n\
             ipcMain.on('app:quit', () => app.quit());\n\
             const fake = \"ipcMain.handle('fake:string')\";\n\
             // ipcMain.handle('fake:comment', () => {})\n",
        )
        .unwrap();
        fs::write(
            dir.join("preload.ts"),
            "const { ipcRenderer } = require('electron');\n\
             export const readFile = (p: string) => ipcRenderer.invoke('files:read', p);\n\
             export const getVer = () => ipcRenderer.invoke('app:getVersion');\n",
        )
        .unwrap();

        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let (cmds, bytes) = extract_tauri_ipc_commands(&scan, 1024 * 1024, |_| true);
        assert!(bytes > 0);
        assert_eq!(cmds.len(), 3, "{cmds:?}");

        let files_read = cmds.iter().find(|c| c.channel == "files:read").unwrap();
        assert_eq!(files_read.direction, "handle + invoke");
        assert_eq!(files_read.command_name, "files_read");
        assert_eq!(files_read.source_files, vec!["main.ts", "preload.ts"]);

        let get_ver = cmds.iter().find(|c| c.channel == "app:getVersion").unwrap();
        assert_eq!(get_ver.direction, "ipcRenderer.invoke");
        assert_eq!(get_ver.command_name, "app_get_version");

        let stub = render_tauri_ipc_stub(&cmds).unwrap();
        assert!(stub.contains("#[tauri::command]"), "{stub}");
        assert!(stub.contains("pub async fn files_read("), "{stub}");
        assert!(stub.contains("tauri::generate_handler!["), "{stub}");
        assert!(stub.contains("        files_read,"), "{stub}");
        assert!(!stub.contains("fake:string"), "{stub}");
        assert!(!stub.contains("fake:comment"), "{stub}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitizes_hostile_channel_names_and_strips_bidi() {
        let dir = make_temp_dir("hostile");
        fs::write(
            dir.join("main.js"),
            "ipcMain.handle('type\\n//injected\\u202E', () => {});\n\
             ipcMain.handle('invoke_handler', () => {});\n",
        )
        .unwrap();
        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let (cmds, _) = extract_tauri_ipc_commands(&scan, 1024 * 1024, |_| true);
        let stub = render_tauri_ipc_stub(&cmds).unwrap();
        // `invoke_handler` channel must be deduplicated so it doesn't collide with `pub fn invoke_handler`.
        assert!(stub.contains("pub async fn invoke_handler_2("), "{stub}");
        assert!(!stub.contains("\n//injected\n"), "{stub}");
        let _ = fs::remove_dir_all(&dir);
    }
}
