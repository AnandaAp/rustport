//! Electron -> Tauri v2 IPC stub extraction (`ipcMain.handle` / `ipcRenderer.invoke`)
//! and starter `#[tauri::command]` + `invoke_handler` scaffold generation (`src/commands.rs`).

use std::fs;
use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

use crate::safety;
use crate::scanner::ProjectScan;

use super::backend_routes::{
    parse_quoted_string, read_ident_backwards, read_ident_forwards, sanitize_single_line,
    strip_c_comments_line,
};

/// Upper bound on extracted IPC commands to keep generated stubs and plans bounded.
const MAX_IPC_COMMANDS: usize = 256;
/// Maximum byte length accepted for a single Electron IPC channel name.
const MAX_CHANNEL_LEN: usize = 128;
/// Maximum source files listed per IPC command in comments and `PORTING_PLAN.md`.
const MAX_SOURCES_PER_CMD: usize = 8;
/// Per-file byte cap when inspecting Electron JS/TS files for IPC channels.
const MAX_IPC_FILE_BYTES: u64 = 256 * 1024;
/// Cumulative byte cap across all inspected Electron JS/TS files.
const MAX_TOTAL_IPC_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum bytes scanned when skipping a TypeScript generic `<...>` between method and `(`.
const MAX_GENERIC_SKIP_BYTES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TauriIpcCommand {
    /// Original Electron IPC channel name (control & bidi chars stripped, length-capped).
    pub(crate) channel: String,
    /// Unique Rust `snake_case` `#[tauri::command]` function name.
    pub(crate) command_name: String,
    /// Observed IPC usage (`"ipcMain.handle"`, `"ipcMain.on"`, `"ipcRenderer.invoke"`,
    /// `"ipcRenderer.send"`, `"handle + invoke"`, `"on + send"`, etc.).
    pub(crate) direction: &'static str,
    /// Source-relative files referencing this IPC channel (POSIX slashes, capped at `MAX_SOURCES_PER_CMD`).
    pub(crate) source_files: Vec<String>,
    /// Number of additional source files omitted beyond `MAX_SOURCES_PER_CMD`.
    pub(crate) extra_sources: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IpcKind {
    MainHandle,
    MainEvent,
    RendererInvoke,
    RendererSend,
}

struct IpcAcc {
    channel: String,
    saw_main_handle: bool,
    saw_main_event: bool,
    saw_renderer_invoke: bool,
    saw_renderer_send: bool,
    source_files: Vec<String>,
    extra_sources: usize,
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
    let mut acc: Vec<IpcAcc> = Vec::new();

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
        // Always debit actual bytes read so oversized files cannot bypass total_cap.
        bytes_used = bytes_used.saturating_add(buf.len() as u64);
        if buf.len() as u64 > read_cap {
            continue;
        }
        let Ok(source) = String::from_utf8(buf) else {
            continue;
        };

        let clean_rel = sanitize_single_line(&rel.replace('\\', "/"));
        let mut seen_in_file: HashSet<String> = HashSet::new();
        for (channel, kind) in extract_ipc_from_source(&source) {
            let clean_ch = sanitize_single_line(channel.trim());
            if clean_ch.is_empty() || clean_ch.len() > MAX_CHANNEL_LEN {
                continue;
            }
            if let Some(entry) = acc.iter_mut().find(|e| e.channel == clean_ch) {
                match kind {
                    IpcKind::MainHandle => entry.saw_main_handle = true,
                    IpcKind::MainEvent => entry.saw_main_event = true,
                    IpcKind::RendererInvoke => entry.saw_renderer_invoke = true,
                    IpcKind::RendererSend => entry.saw_renderer_send = true,
                }
                let first_in_file = seen_in_file.insert(clean_ch);
                if first_in_file && !entry.source_files.contains(&clean_rel) {
                    if entry.source_files.len() < MAX_SOURCES_PER_CMD {
                        entry.source_files.push(clean_rel.clone());
                    } else {
                        entry.extra_sources = entry.extra_sources.saturating_add(1);
                    }
                }
            } else if acc.len() < MAX_IPC_COMMANDS {
                seen_in_file.insert(clean_ch.clone());
                acc.push(IpcAcc {
                    channel: clean_ch,
                    saw_main_handle: kind == IpcKind::MainHandle,
                    saw_main_event: kind == IpcKind::MainEvent,
                    saw_renderer_invoke: kind == IpcKind::RendererInvoke,
                    saw_renderer_send: kind == IpcKind::RendererSend,
                    source_files: vec![clean_rel.clone()],
                    extra_sources: 0,
                });
            }
        }
    }

    acc.sort_by(|a, b| a.channel.cmp(&b.channel));

    let mut used_names: Vec<String> = vec!["invoke_handler".to_string(), "main".to_string()];
    let mut commands = Vec::with_capacity(acc.len());
    for mut entry in acc {
        entry.source_files.sort();
        let spaced: String = entry
            .channel
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let mut base = safety::sanitize_ident(&spaced);
        if base.starts_with("__cmd__") || base.chars().all(|c| c == '_') {
            base = format!("ipc_{base}");
        }
        let mut cmd_name = base.clone();
        let mut n = 2usize;
        while used_names.contains(&cmd_name)
            || used_names.contains(&format!("__cmd__{cmd_name}"))
        {
            cmd_name = format!("{base}_{n}");
            n += 1;
        }
        used_names.push(cmd_name.clone());
        used_names.push(format!("__cmd__{cmd_name}"));

        let direction = match (
            entry.saw_main_handle,
            entry.saw_renderer_invoke,
            entry.saw_main_event,
            entry.saw_renderer_send,
        ) {
            (true, true, false, false) => "handle + invoke",
            (true, true, _, _) => "handle + invoke (rpc + event)",
            (true, false, false, false) => "ipcMain.handle",
            (true, false, _, _) => "ipcMain.handle + event",
            (false, true, false, false) => "ipcRenderer.invoke",
            (false, true, _, _) => "ipcRenderer.invoke + event",
            (false, false, true, true) => "on + send (event)",
            (false, false, true, false) => "ipcMain.on (event)",
            (false, false, false, true) => "ipcRenderer.send (event)",
            (false, false, false, false) => "ipc",
        };
        commands.push(TauriIpcCommand {
            channel: entry.channel,
            command_name: cmd_name,
            direction,
            source_files: entry.source_files,
            extra_sources: entry.extra_sources,
        });
    }

    (commands, bytes_used)
}

/// Skip an optional balanced TypeScript generic argument list `<...>` before `(`.
fn skip_optional_ts_generic(s: &str) -> &str {
    let trimmed = s.trim_start();
    if !trimmed.starts_with('<') {
        return trimmed;
    }
    let bytes = trimmed.as_bytes();
    let limit = bytes.len().min(MAX_GENERIC_SKIP_BYTES);
    let mut depth: i32 = 0;
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    let mut i = 0;
    while i < limit {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'=' && i + 1 < limit && bytes[i + 1] == b'>' {
            i += 2;
            continue;
        }
        match b {
            b'\'' | b'"' | b'`' => in_quote = Some(b),
            b'<' => depth += 1,
            b'>' => {
                depth -= 1;
                if depth == 0 {
                    return trimmed[i + 1..].trim_start();
                }
            }
            b';' | b'\n' => return trimmed,
            _ => {}
        }
        i += 1;
    }
    trimmed
}

fn extract_ipc_from_source(source: &str) -> Vec<(String, IpcKind)> {
    let mut out = Vec::new();
    let mut in_block_comment = false;
    let mut in_backtick = false;
    let mut tpl_expr_stack = Vec::new();

    for raw_line in source.lines() {
        let cleaned = strip_c_comments_line(
            raw_line,
            &mut in_block_comment,
            &mut in_backtick,
            &mut tpl_expr_stack,
            true,
        );
        let line = cleaned.trim();
        if line.is_empty() {
            continue;
        }
        let bytes = line.as_bytes();
        let mut in_quote: Option<u8> = None;
        let mut escaped = false;
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = in_quote {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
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
                let kind = match (recv, method_raw) {
                    ("ipcMain", "handle" | "handleOnce") => Some(IpcKind::MainHandle),
                    ("ipcMain", "on") => Some(IpcKind::MainEvent),
                    ("ipcRenderer", "invoke") => Some(IpcKind::RendererInvoke),
                    ("ipcRenderer", "send" | "sendSync") => Some(IpcKind::RendererSend),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let rest = skip_optional_ts_generic(&line[after_method..]);
                    if let Some(after_paren) = rest.strip_prefix('(') {
                        if let Some((channel, _)) = parse_quoted_string(after_paren.trim_start()) {
                            out.push((channel, kind));
                        }
                    }
                }
            }
            i += 1;
        }
    }
    out
}

/// Format capped source file list for comments and `PORTING_PLAN.md`.
pub(crate) fn format_sources_summary(cmd: &TauriIpcCommand) -> String {
    let mut joined = cmd
        .source_files
        .iter()
        .map(|s| sanitize_single_line(s))
        .collect::<Vec<_>>()
        .join(", ");
    if cmd.extra_sources > 0 {
        joined.push_str(&format!(" (+{} more)", cmd.extra_sources));
    }
    joined
}

/// Render a runnable Tauri v2 `src/commands.rs` with `#[tauri::command]` stubs
/// and a `pub fn invoke_handler()` wrapper around `tauri::generate_handler![...]`.
pub(crate) fn render_tauri_ipc_stub(commands: &[TauriIpcCommand]) -> Option<String> {
    if commands.is_empty() {
        return None;
    }

    let mut out = String::from(
        "//! Starter Tauri v2 IPC command stubs generated by rustport from Electron IPC.\n\
         //! Replace `serde_json::Value` with strongly-typed request/response structs as you port.\n\
         //! Note: Tauri v2 binds `payload` to the \"payload\" key — call `invoke(\"cmd\", { payload: ... })` or use typed params.\n\n",
    );

    for cmd in commands {
        let safe_ch_comment = sanitize_single_line(&cmd.channel);
        let safe_ch_str = safety::escape_rust_str(&cmd.channel);
        let safe_dir = sanitize_single_line(cmd.direction);
        let safe_sources = format_sources_summary(cmd);
        out.push_str(&format!(
            "// TODO: port Electron IPC channel \"{safe_ch_comment}\" ({safe_dir}) from {safe_sources}\n"
        ));
        if cmd.channel != cmd.command_name {
            out.push_str(&format!(
                "// Frontend migration: update invoke(\"{safe_ch_comment}\") -> invoke(\"{}\")\n",
                cmd.command_name
            ));
        }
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
    fn extracts_and_merges_electron_ipc_incl_generics_events_and_block_comments() {
        let dir = make_temp_dir("merge_v2");
        fs::write(
            dir.join("main.ts"),
            "const { ipcMain } = require('electron');\n\
             /* block comment\n\
             ipcMain.handle('fake:block', () => {});\n\
             */\n\
             /* lead */ ipcMain.handle<string>('files:read', async (_e, path) => read(path));\n\
             ipcMain.on('app:quit', () => app.quit());\n\
             const fake = \"ipcMain.handle('fake:string')\";\n\
             // ipcMain.handle('fake:comment', () => {})\n",
        )
        .unwrap();
        fs::write(
            dir.join("preload.ts"),
            "const { ipcRenderer } = require('electron');\n\
             export const readFile = (p: string) => ipcRenderer.invoke<Record<string, unknown>>('files:read', p);\n\
             export const getVer = () => ipcRenderer.invoke<string>('app:getVersion');\n\
             export const quitApp = () => ipcRenderer.send('app:quit');\n",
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

        let quit = cmds.iter().find(|c| c.channel == "app:quit").unwrap();
        assert_eq!(quit.direction, "on + send (event)");

        let get_ver = cmds.iter().find(|c| c.channel == "app:getVersion").unwrap();
        assert_eq!(get_ver.direction, "ipcRenderer.invoke");
        assert_eq!(get_ver.command_name, "app_get_version");

        let stub = render_tauri_ipc_stub(&cmds).unwrap();
        assert!(stub.contains("invoke(\"files:read\") -> invoke(\"files_read\")"), "{stub}");
        assert!(!stub.contains("fake:block"), "{stub}");
        assert!(!stub.contains("fake:string"), "{stub}");
        assert!(!stub.contains("fake:comment"), "{stub}");

        let _ = fs::remove_dir_all(&dir);

        // Multi-line template literal: opening-line fake IPC, `/*`, and escaped `\`` must not leak or swallow real calls.
        let ml_ipc = "const tpl = `ipcMain.handle('fake:open', () => {})\n/* unclosed\n\\`ipcMain.handle('fake:multiline', () => {})\n`;\nipcMain.handle('real:after_tpl', () => {});\n";
        let extracted = extract_ipc_from_source(ml_ipc);
        assert_eq!(extracted.len(), 1, "{extracted:?}");
        assert_eq!(extracted[0].0, "real:after_tpl");

        // Multi-line template interpolation `${...}` keeps live calls and nested backticks stay quoted.
        let interp_ipc = "const a = `${\n  ipcRenderer.invoke('real:interp')\n}`;\nconst b = `outer ${\n  `ipcMain.handle('fake:nested', () => {})`\n}`;\nipcMain.handle('real:after_nested', () => {});\n";
        let interp_extracted = extract_ipc_from_source(interp_ipc);
        let names: Vec<&str> = interp_extracted.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["real:interp", "real:after_nested"], "{interp_extracted:?}");
    }

    #[test]
    fn guards_cmd_macro_collision_channel_len_cap_and_source_fanout() {
        let dir = make_temp_dir("hardening");
        let long_ch = "a".repeat(MAX_CHANNEL_LEN + 10);
        fs::write(
            dir.join("main.js"),
            format!(
                "ipcMain.handle('foo', () => {{}});\n\
                 ipcMain.handle('__cmd__foo', () => {{}});\n\
                 ipcMain.handle('invoke_handler', () => {{}});\n\
                 ipcMain.handle('{long_ch}', () => {{}});\n"
            ),
        )
        .unwrap();
        for idx in 0..12 {
            fs::write(
                dir.join(format!("caller_{idx:02}.js")),
                "ipcRenderer.invoke('shared:ping');\n",
            )
            .unwrap();
        }
        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let (cmds, _) = extract_tauri_ipc_commands(&scan, 1024 * 1024, |_| true);
        assert!(!cmds.iter().any(|c| c.channel.len() > MAX_CHANNEL_LEN));
        let ping = cmds.iter().find(|c| c.channel == "shared:ping").unwrap();
        assert_eq!(ping.source_files.len(), MAX_SOURCES_PER_CMD);
        assert_eq!(ping.extra_sources, 4);
        assert!(format_sources_summary(ping).contains("(+4 more)"));

        let stub = render_tauri_ipc_stub(&cmds).unwrap();
        assert!(stub.contains("pub async fn invoke_handler_2("), "{stub}");
        assert!(!stub.contains("pub async fn __cmd__foo("), "{stub}");

        // Arrow generic, escaped quote in generic, template literal backslash escape,
        // mixed RPC+event direction, and deduped overflow file count.
        let edge_src = r#"const s = `foo \` // not a comment`; ipcRenderer.invoke<() => void>('arrow:cb');
ipcRenderer.invoke<"a\"b">('quoted:gen');
ipcMain.handle('mixed:ch', () => {});
ipcRenderer.send('mixed:ch');
"#;
        let edge_pairs = extract_ipc_from_source(edge_src);
        assert!(edge_pairs.iter().any(|(c, _)| c == "arrow:cb"), "{edge_pairs:?}");
        assert!(edge_pairs.iter().any(|(c, _)| c == "quoted:gen"), "{edge_pairs:?}");

        // Calling shared:ping 5 times from caller_11.js must NOT inflate extra_sources beyond 4.
        fs::write(
            dir.join("caller_11.js"),
            "ipcRenderer.invoke('shared:ping');
ipcRenderer.invoke('shared:ping');
ipcRenderer.invoke('shared:ping');
",
        )
        .unwrap();
        let scan2 = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let (cmds2, _) = extract_tauri_ipc_commands(&scan2, 1024 * 1024, |_| true);
        let ping2 = cmds2.iter().find(|c| c.channel == "shared:ping").unwrap();
        assert_eq!(ping2.extra_sources, 4);

        fs::write(dir.join("mixed.js"), edge_src).unwrap();
        let scan3 = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let (cmds3, _) = extract_tauri_ipc_commands(&scan3, 1024 * 1024, |_| true);
        let mixed = cmds3.iter().find(|c| c.channel == "mixed:ch").unwrap();
        assert_eq!(mixed.direction, "ipcMain.handle + event");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mutated_tauri_ipc_never_panics_and_enforces_caps_seeded_lcg() {
        let mut seed: u64 = 0xD1B5_4A32_D192_ED03;
        let tokens = [
            "ipcMain.handle<() => void>('notes:read', () => {});\n",
            "ipcRenderer.invoke<\"a\\\"b\">('app:ver');\n",
            "/* block\nipcMain.handle('fake:block', () => {});\n*/\n",
            "const s = `foo \\` ipcMain.handle('fake:tpl', () => {}); \\``;\n",
            "ipcMain.on('__cmd__evil', () => {});\n",
            "ipcRenderer.send('a\u{202E}b');\n",
            "<T<U<V>>>(\"nested\")",
            "\"'\\`///*",
        ];
        for _ in 0..64 {
            let mut src = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let idx = (seed as usize) % tokens.len();
                src.push_str(tokens[idx]);
            }
            let pairs = extract_ipc_from_source(&src);
            for (ch, _) in pairs {
                let clean = sanitize_single_line(ch.trim());
                assert!(!clean.contains('\n') && !clean.contains('\u{202E}'));
            }
        }
    }
}
