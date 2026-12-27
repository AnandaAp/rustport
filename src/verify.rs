//! Read-only output verification loop for `rustport verify` (CLI & MCP).
//!
//! Audits a ported output directory against `PORTING_STATE.json` and
//! `PORTING_MANIFEST.json`, detecting:
//! - Missing or drifted modules & copied assets recorded in `PORTING_STATE.json`
//! - Framework or source-inventory drift between `PORTING_STATE.json` and
//!   `PORTING_MANIFEST.json`
//! - Orphaned `.rs` files in `src/converted/` not tracked in `PORTING_STATE.json`
//! - Remaining `{{rustport: ...}}` placeholders across generated `src/` files
//!
//! Strictly read-only, zero external dependencies, zero `unsafe`, nofollow
//! reads, component-by-component symlink/reparse checks, and bounded I/O limits.
//! Note: in pure `std`, directory traversal (`fs::read_dir`) has an inherent
//! local TOCTOU window if the target directory is mutated concurrently; leaf
//! file reads are protected with `open_file_nofollow` and post-open `fstat`
//! (`file.metadata()`) validation.

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;

use crate::json;
use crate::paths::normalize_display;
use crate::safety::{self, SafetyError};
use crate::update::sanitize_terminal_echo;

/// Default maximum findings returned per category to keep agent output bounded.
pub const DEFAULT_VERIFY_LIMIT: usize = 50;
/// Hard ceiling for `--limit` / MCP `limit`.
pub const MAX_VERIFY_LIMIT: usize = 500;

const MAX_JSON_FILE_BYTES: u64 = 16 * 1024 * 1024;
pub(crate) const MAX_SOURCE_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TOTAL_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SCAN_RS_FILES: usize = 2_000;
const MAX_SCAN_DIR_ENTRIES: usize = 10_000;
const MAX_CONVERTED_DIR_ENTRIES: usize = 10_000;
const MAX_SCAN_DEPTH: usize = 8;
const PLACEHOLDER_NEEDLE: &str = "{{rustport:";
const TODO_NEEDLE: &str = "TODO(rustport)";
const HOOK_TODO_NEEDLE: &str = "TODO(rustport): hook";
const CLEANUP_TODO_NEEDLE: &str = "TODO(rustport): cleanup";
pub(crate) const SLINT_CALLBACK_TODO_NEEDLE: &str = "TODO(rustport): slint-callback";

/// Bounded, symlink-safe scan of `src/main.rs` for `TODO(rustport): slint-callback` stubs.
/// Returns `0` when `src/main.rs` is absent, symlinked, non-regular, or exceeds `MAX_SOURCE_FILE_BYTES`.
pub(crate) fn count_slint_callback_todos(out_root: &Path) -> usize {
    if safety::ensure_no_symlink_components(out_root, Path::new("src/main.rs")).is_err() {
        return 0;
    }
    let path = out_root.join("src").join("main.rs");
    let Ok(mut file) = safety::open_file_nofollow(&path) else {
        return 0;
    };
    let Ok(meta) = file.metadata() else {
        return 0;
    };
    if !meta.is_file() || meta.len() > MAX_SOURCE_FILE_BYTES {
        return 0;
    }
    let mut bytes = Vec::new();
    if file
        .by_ref()
        .take(MAX_SOURCE_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return 0;
    }
    if bytes.len() as u64 > MAX_SOURCE_FILE_BYTES {
        return 0;
    }
    String::from_utf8_lossy(&bytes)
        .lines()
        .filter(|line| line.contains(SLINT_CALLBACK_TODO_NEEDLE))
        .count()
}
const GATED_ARTIFACTS: &[&str] = &["src/routes.rs", "src/commands.rs", "src/ui_hints.rs"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceholderHit {
    pub file: String,
    pub line: usize,
    pub snippet: String,
}

#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub output_dir: String,
    pub framework: String,
    pub passed: bool,
    pub truncated: bool,
    pub expected_modules_count: usize,
    pub missing_modules_count: usize,
    pub missing_assets_count: usize,
    pub orphaned_modules_count: usize,
    pub manifest_drift_count: usize,
    pub symlink_violations_count: usize,
    pub placeholder_total: usize,
    pub hook_todo_count: usize,
    pub slint_callback_todo_count: usize,
    pub lowering_loss_count: usize,
    pub missing_modules: Vec<String>,
    pub missing_assets: Vec<String>,
    pub orphaned_modules: Vec<String>,
    pub manifest_drift: Vec<String>,
    pub symlink_violations: Vec<String>,
    pub placeholders: Vec<PlaceholderHit>,
}

impl VerifyReport {
    pub fn to_json(&self) -> String {
        let mut ph_json = String::from("[");
        for (idx, hit) in self.placeholders.iter().enumerate() {
            if idx > 0 {
                ph_json.push(',');
            }
            ph_json.push_str(&format!(
                "\n    {{\"file\": {}, \"line\": {}, \"snippet\": {}}}",
                json::escape(&hit.file),
                hit.line,
                json::escape(&hit.snippet),
            ));
        }
        if !self.placeholders.is_empty() {
            ph_json.push_str("\n  ");
        }
        ph_json.push(']');

        format!(
            concat!(
                "{{\n",
                "  \"schema_version\": 1,\n",
                "  \"tool\": \"rustport\",\n",
                "  \"command\": \"verify\",\n",
                "  \"output_dir\": {},\n",
                "  \"framework\": {},\n",
                "  \"passed\": {},\n",
                "  \"truncated\": {},\n",
                "  \"expected_modules_count\": {},\n",
                "  \"missing_modules_count\": {},\n",
                "  \"missing_assets_count\": {},\n",
                "  \"orphaned_modules_count\": {},\n",
                "  \"manifest_drift_count\": {},\n",
                "  \"symlink_violations_count\": {},\n",
                "  \"placeholder_total\": {},\n",
                "  \"hook_todo_count\": {},\n",
                "{}",
                "  \"lowering_loss_count\": {},\n",
                "  \"missing_modules\": {},\n",
                "  \"missing_assets\": {},\n",
                "  \"orphaned_modules\": {},\n",
                "  \"manifest_drift\": {},\n",
                "  \"symlink_violations\": {},\n",
                "  \"placeholders\": {}\n",
                "}}\n"
            ),
            json::escape(&self.output_dir),
            json::escape(&self.framework),
            self.passed,
            self.truncated,
            self.expected_modules_count,
            self.missing_modules_count,
            self.missing_assets_count,
            self.orphaned_modules_count,
            self.manifest_drift_count,
            self.symlink_violations_count,
            self.placeholder_total,
            self.hook_todo_count,
            if self.slint_callback_todo_count > 0 {
                format!("  \"slint_callback_todo_count\": {},\n", self.slint_callback_todo_count)
            } else {
                String::new()
            },
            self.lowering_loss_count,
            json::string_array(&self.missing_modules),
            json::string_array(&self.missing_assets),
            json::string_array(&self.orphaned_modules),
            json::string_array(&self.manifest_drift),
            json::string_array(&self.symlink_violations),
            ph_json,
        )
    }

    pub fn to_human(&self) -> String {
        let mut out = String::new();
        let status = if self.passed { "PASS" } else { "DRIFT DETECTED" };
        out.push_str(&format!(
            "rustport verify -> {status} (framework: {}, output: {})\n",
            sanitize_terminal_echo(&self.framework),
            sanitize_terminal_echo(&self.output_dir),
        ));
        let slint_cb_note = if self.slint_callback_todo_count > 0 {
            format!(" | slint callback todos: {}", self.slint_callback_todo_count)
        } else {
            String::new()
        };
        out.push_str(&format!(
            "  expected modules: {} | missing modules: {} | missing assets: {} | orphaned: {} | manifest drift: {} | symlinks: {} | placeholders: {} | hook todos: {}{} | lowering losses: {}\n",
            self.expected_modules_count,
            self.missing_modules_count,
            self.missing_assets_count,
            self.orphaned_modules_count,
            self.manifest_drift_count,
            self.symlink_violations_count,
            self.placeholder_total,
            self.hook_todo_count,
            slint_cb_note,
            self.lowering_loss_count,
        ));
        if !self.missing_modules.is_empty() {
            out.push_str("  missing modules:\n");
            for m in &self.missing_modules {
                out.push_str(&format!("    - {}\n", sanitize_terminal_echo(m)));
            }
        }
        if !self.missing_assets.is_empty() {
            out.push_str("  missing assets:\n");
            for a in &self.missing_assets {
                out.push_str(&format!("    - {}\n", sanitize_terminal_echo(a)));
            }
        }
        if !self.orphaned_modules.is_empty() {
            out.push_str("  orphaned modules (not in PORTING_STATE.json):\n");
            for o in &self.orphaned_modules {
                out.push_str(&format!("    - {}\n", sanitize_terminal_echo(o)));
            }
        }
        if !self.manifest_drift.is_empty() {
            out.push_str("  manifest drift:\n");
            for d in &self.manifest_drift {
                out.push_str(&format!("    - {}\n", sanitize_terminal_echo(d)));
            }
        }
        if !self.symlink_violations.is_empty() {
            out.push_str("  symlink/invalid entries:\n");
            for s in &self.symlink_violations {
                out.push_str(&format!("    - {}\n", sanitize_terminal_echo(s)));
            }
        }
        if !self.placeholders.is_empty() {
            out.push_str("  remaining {{rustport: ...}} placeholders:\n");
            for hit in &self.placeholders {
                out.push_str(&format!(
                    "    - {}:{} -> {}\n",
                    sanitize_terminal_echo(&hit.file),
                    hit.line,
                    sanitize_terminal_echo(&hit.snippet),
                ));
            }
        }
        if self.truncated {
            out.push_str("  note: findings or file scan were truncated by safety/--limit caps.\n");
        }
        out
    }
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Walk every relative path segment from `base` downward and reject any
/// intermediate or leaf symlink / Windows reparse point.
fn check_no_symlink_components(base: &Path, rel: &str) -> Result<(), String> {
    let mut cur = base.to_path_buf();
    let mut prefix = String::new();
    for seg in rel.split('/') {
        if seg.is_empty() {
            continue;
        }
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(seg);
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_reparse_or_symlink(&meta) {
                    return Err(format!("{prefix} is a symlink or reparse point"));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("{prefix}: cannot verify symlink status ({e})")),
        }
    }
    Ok(())
}

fn read_json_file_nofollow(path: &Path, label: &str) -> Result<String, SafetyError> {
    let meta = fs::symlink_metadata(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            SafetyError::new(format!("no {label} found at '{}'", path.display()))
        } else {
            SafetyError::runtime(format!("cannot inspect {label} ({}): {e}", path.display()))
        }
    })?;
    if is_reparse_or_symlink(&meta) || !meta.is_file() {
        return Err(SafetyError::new(format!(
            "safety block: {label} must be a regular file, not a symlink"
        )));
    }
    if meta.len() > MAX_JSON_FILE_BYTES {
        return Err(SafetyError::new(format!(
            "safety block: {label} exceeds the 16 MiB limit"
        )));
    }
    let mut file = safety::open_file_nofollow(path)?;
    let fmeta = file
        .metadata()
        .map_err(|e| SafetyError::runtime(format!("cannot stat opened {label}: {e}")))?;
    if is_reparse_or_symlink(&fmeta) || !fmeta.is_file() || fmeta.len() > MAX_JSON_FILE_BYTES {
        return Err(SafetyError::new(format!(
            "safety block: {label} is not a regular file within the 16 MiB limit"
        )));
    }
    let mut bytes = Vec::new();
    file.by_ref()
        .take(MAX_JSON_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| SafetyError::runtime(format!("cannot read {label}: {e}")))?;
    if bytes.len() as u64 > MAX_JSON_FILE_BYTES {
        return Err(SafetyError::new(format!(
            "safety block: {label} exceeds the 16 MiB limit"
        )));
    }
    String::from_utf8(bytes).map_err(|_| {
        SafetyError::new(format!("safety block: {label} is not valid UTF-8"))
    })
}

fn is_bidi_char(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

fn is_windows_reserved_segment(seg: &str) -> bool {
    let trimmed = seg.trim_end_matches(['.', ' ']);
    let stem = trimmed.split('.').next().unwrap_or("");
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn is_safe_rel_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 1024
        && !p.starts_with('/')
        && !p.starts_with('\\')
        && !p.contains('\\')
        && !p.contains(':')
        && !p.chars().any(|c| c.is_control() || is_bidi_char(c))
        && !p
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == ".." || is_windows_reserved_segment(seg))
}

fn is_safe_module_path(p: &str, is_slint: bool) -> bool {
    if p.len() > 256 || !is_safe_rel_path(p) || p.matches('/').count() != 2 {
        return false;
    }
    let stem = if is_slint {
        let Some(rest) = p.strip_prefix("ui/converted/") else { return false; };
        let Some(stem) = rest.strip_suffix(".slint") else { return false; };
        stem
    } else {
        let Some(rest) = p.strip_prefix("src/converted/") else { return false; };
        let Some(stem) = rest.strip_suffix(".rs") else { return false; };
        stem
    };
    !stem.is_empty()
        && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !is_windows_reserved_segment(stem)
}

fn extract_string_list(
    obj: &[(String, json::Value)],
    key: &str,
    label: &str,
) -> Result<Vec<String>, SafetyError> {
    let Some((_, val)) = obj.iter().find(|(k, _)| k == key) else {
        return Ok(Vec::new());
    };
    match val {
        json::Value::Array(items) => {
            if items.len() > 100_000 {
                return Err(SafetyError::new(format!(
                    "safety block: invalid {label} ({key} has too many entries)"
                )));
            }
            items
                .iter()
                .map(|item| match item {
                    json::Value::String(s) => Ok(s.clone()),
                    _ => Err(SafetyError::new(format!(
                        "safety block: invalid {label} ({key} must contain only strings)"
                    ))),
                })
                .collect()
        }
        _ => Err(SafetyError::new(format!(
            "safety block: invalid {label} ({key} must be an array)"
        ))),
    }
}

/// Audit a ported output directory against `PORTING_STATE.json` and
/// `PORTING_MANIFEST.json` (read-only, symlink-safe, bounded).
pub fn verify_port_output(output_dir: &Path, limit: usize) -> Result<VerifyReport, SafetyError> {
    if limit == 0 || limit > MAX_VERIFY_LIMIT {
        return Err(SafetyError::new(format!(
            "usage error: --limit must be between 1 and {MAX_VERIFY_LIMIT} (got {limit})"
        )));
    }
    let canon = safety::validate_source_dir(output_dir)?;
    let display_dir = normalize_display(&canon.to_string_lossy());

    // 1. Parse & validate PORTING_STATE.json
    let state_path = canon.join("PORTING_STATE.json");
    let state_text = read_json_file_nofollow(&state_path, "PORTING_STATE.json")?;
    let state_val = json::parse(&state_text).map_err(|e| {
        SafetyError::new(format!("safety block: invalid PORTING_STATE.json ({e})"))
    })?;
    let state_obj = match &state_val {
        json::Value::Object(entries) => entries,
        _ => {
            return Err(SafetyError::new(
                "safety block: invalid PORTING_STATE.json (top level must be an object)",
            ));
        }
    };
    let get_state = |k: &str| state_obj.iter().find(|(key, _)| key == k).map(|(_, v)| v);
    match get_state("schema_version") {
        Some(json::Value::Number(n)) if *n == 1.0 => {}
        _ => {
            return Err(SafetyError::new(
                "safety block: invalid PORTING_STATE.json (schema_version must be 1)",
            ));
        }
    }
    let framework = match get_state("framework") {
        Some(json::Value::String(fw))
            if !fw.is_empty()
                && fw.len() <= 64
                && fw
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') =>
        {
            fw.clone()
        }
        _ => {
            return Err(SafetyError::new(
                "safety block: invalid PORTING_STATE.json (framework is missing or invalid)",
            ));
        }
    };

    let converted_modules =
        extract_string_list(state_obj, "converted_modules", "PORTING_STATE.json")?;
    let preexisting_modules =
        extract_string_list(state_obj, "preexisting_modules", "PORTING_STATE.json")?;
    let mut expected_modules: BTreeSet<String> = BTreeSet::new();
    let is_slint = framework == "slint";
    for m in converted_modules.into_iter().chain(preexisting_modules) {
        if !is_safe_module_path(&m, is_slint) {
            return Err(SafetyError::new(format!(
                "safety block: unsafe module path '{}' in PORTING_STATE.json",
                sanitize_terminal_echo(&m)
            )));
        }
        expected_modules.insert(m);
    }

    let mut module_sources: Vec<(String, String)> = Vec::new();
    match get_state("module_sources") {
        None => {}
        Some(json::Value::Array(items)) => {
            if items.len() > 100_000 {
                return Err(SafetyError::new(
                    "safety block: invalid PORTING_STATE.json (module_sources has too many entries)",
                ));
            }
            for item in items {
                let (Some(module), Some(source)) = (
                    item.get("module").and_then(|v| v.as_str()),
                    item.get("source").and_then(|v| v.as_str()),
                ) else {
                    return Err(SafetyError::new(
                        "safety block: invalid PORTING_STATE.json (module_sources entries need module and source)",
                    ));
                };
                if !is_safe_module_path(module, is_slint) || !is_safe_rel_path(source) {
                    return Err(SafetyError::new(
                        "safety block: unsafe path in PORTING_STATE.json module_sources",
                    ));
                }
                module_sources.push((module.to_string(), source.to_string()));
            }
        }
        Some(_) => {
            return Err(SafetyError::new(
                "safety block: invalid PORTING_STATE.json (module_sources must be an array)",
            ));
        }
    }

    let mut expected_assets: BTreeSet<String> = BTreeSet::new();
    match get_state("assets") {
        None => {}
        Some(json::Value::Array(items)) => {
            if items.len() > 100_000 {
                return Err(SafetyError::new(
                    "safety block: invalid PORTING_STATE.json (assets has too many entries)",
                ));
            }
            for item in items {
                let Some(copied_to) = item.get("copied_to").and_then(|v| v.as_str()) else {
                    return Err(SafetyError::new(
                        "safety block: invalid PORTING_STATE.json (assets entries need copied_to)",
                    ));
                };
                if !copied_to.starts_with("assets/") || !is_safe_rel_path(copied_to) {
                    return Err(SafetyError::new(
                        "safety block: unsafe asset path in PORTING_STATE.json",
                    ));
                }
                expected_assets.insert(copied_to.to_string());
            }
        }
        Some(_) => {
            return Err(SafetyError::new(
                "safety block: invalid PORTING_STATE.json (assets must be an array)",
            ));
        }
    }

    let mut missing_modules: Vec<String> = Vec::new();
    let mut missing_assets: Vec<String> = Vec::new();
    let mut orphaned_modules: Vec<String> = Vec::new();
    let mut manifest_drift: Vec<String> = Vec::new();
    let mut symlink_violations: BTreeSet<String> = BTreeSet::new();
    let mut registered_gated_artifacts: BTreeSet<String> = BTreeSet::new();
    let mut lowering_loss_count: usize = 0;
    let mut scan_truncated = false;

    // Cross-check internal PORTING_STATE.json consistency: every module_sources[].module
    // should belong to expected_modules.
    for (module, src) in &module_sources {
        if !expected_modules.contains(module) {
            manifest_drift.push(format!(
                "PORTING_STATE.json module_sources references '{}' (source '{}') absent from converted/preexisting modules",
                sanitize_terminal_echo(module),
                sanitize_terminal_echo(src),
            ));
        }
    }

    // 2. Cross-check PORTING_MANIFEST.json
    let manifest_path = canon.join("PORTING_MANIFEST.json");
    match fs::symlink_metadata(&manifest_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            manifest_drift.push("PORTING_MANIFEST.json is missing from output directory".to_string());
        }
        Err(e) => {
            return Err(SafetyError::runtime(format!(
                "cannot inspect PORTING_MANIFEST.json: {e}"
            )));
        }
        Ok(meta) => {
            if is_reparse_or_symlink(&meta) || !meta.is_file() {
                symlink_violations.insert(
                    "PORTING_MANIFEST.json is a symlink or non-regular file".to_string(),
                );
            } else {
                let mtext = read_json_file_nofollow(&manifest_path, "PORTING_MANIFEST.json")?;
                match json::parse(&mtext) {
                    Err(e) => {
                        manifest_drift.push(format!("PORTING_MANIFEST.json is malformed JSON: {e}"));
                    }
                    Ok(mval) => {
                        if let json::Value::Object(mobj) = &mval {
                            let manifest_fw = mval
                                .get("framework")
                                .and_then(|f| f.get("id"))
                                .and_then(|v| v.as_str());
                            match manifest_fw {
                                Some(mfw) if mfw == framework => {}
                                Some(mfw) => {
                                    manifest_drift.push(format!(
                                        "framework mismatch: PORTING_STATE.json has '{framework}' but PORTING_MANIFEST.json has '{}'",
                                        sanitize_terminal_echo(mfw)
                                    ));
                                }
                                None => {
                                    manifest_drift.push(
                                        "PORTING_MANIFEST.json is missing framework.id".to_string(),
                                    );
                                }
                            }

                            // Build inventoried source set from manifest lists
                            let mut manifest_sources: BTreeSet<String> = BTreeSet::new();
                            for key in [
                                "html_files",
                                "jsx_files",
                                "sfc_files",
                                "code_files_pending_port",
                            ] {
                                match extract_string_list(mobj, key, "PORTING_MANIFEST.json") {
                                    Ok(list) => {
                                        for s in list {
                                            manifest_sources.insert(s);
                                        }
                                    }
                                    Err(e) => {
                                        manifest_drift.push(format!(
                                            "PORTING_MANIFEST.json field '{key}' invalid: {}",
                                            sanitize_terminal_echo(&e.message)
                                        ));
                                    }
                                }
                            }
                            for (module, src) in &module_sources {
                                if !manifest_sources.contains(src) {
                                    manifest_drift.push(format!(
                                        "module '{}' references source '{}' absent from PORTING_MANIFEST.json",
                                        sanitize_terminal_echo(module),
                                        sanitize_terminal_echo(src)
                                    ));
                                }
                            }
                            // Additive v0.3.1 manifest fields: lowering_loss_totals, lowering_losses & generated_artifacts.
                            if let Some(json::Value::Object(totals)) = mval.get("lowering_loss_totals") {
                                for (_, v) in totals {
                                    if let json::Value::Number(n) = v {
                                        if n.is_finite() && *n >= 0.0 {
                                            lowering_loss_count = lowering_loss_count.saturating_add(*n as usize);
                                        }
                                    }
                                }
                            } else if let Some(json::Value::Array(losses)) = mval.get("lowering_losses") {
                                for entry in losses {
                                    let occ = entry
                                        .get("occurrences")
                                        .and_then(|v| match v {
                                            json::Value::Number(n) if n.is_finite() && *n >= 0.0 => Some(*n as usize),
                                            _ => None,
                                        })
                                        .unwrap_or(1);
                                    lowering_loss_count = lowering_loss_count.saturating_add(occ);
                                }
                            }
                            if let Some(json::Value::Array(arts)) = mval.get("generated_artifacts") {
                                for item in arts {
                                    if let json::Value::String(path) = item {
                                        let norm = path.replace('\\', "/");
                                        let norm = norm.trim_start_matches("./");
                                        if GATED_ARTIFACTS.contains(&norm) {
                                            registered_gated_artifacts.insert(norm.to_string());
                                        }
                                    }
                                }
                            }
                        } else {
                            manifest_drift
                                .push("PORTING_MANIFEST.json top level is not an object".to_string());
                        }
                    }
                }
            }
        }
    }

    // 3. Verify expected modules and assets exist as plain regular files with
    //    no intermediate symlink/reparse-point components.
    for rel in &expected_modules {
        if let Err(msg) = check_no_symlink_components(&canon, rel) {
            symlink_violations.insert(msg);
            continue;
        }
        let full = canon.join(rel);
        match fs::symlink_metadata(&full) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing_modules.push(rel.clone());
            }
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "cannot inspect expected module '{rel}': {e}"
                )));
            }
            Ok(meta) => {
                if is_reparse_or_symlink(&meta) || !meta.is_file() {
                    symlink_violations.insert(format!("{rel} is a symlink or non-regular file"));
                }
            }
        }
    }

    for rel in &expected_assets {
        if let Err(msg) = check_no_symlink_components(&canon, rel) {
            symlink_violations.insert(msg);
            continue;
        }
        let full = canon.join(rel);
        match fs::symlink_metadata(&full) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing_assets.push(rel.clone());
            }
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "cannot inspect expected asset '{rel}': {e}"
                )));
            }
            Ok(meta) => {
                if is_reparse_or_symlink(&meta) || !meta.is_file() {
                    symlink_violations.insert(format!("{rel} is a symlink or non-regular file"));
                }
            }
        }
    }

    // 4. Detect orphaned `.rs` files in `src/converted/`
    if let Err(msg) = check_no_symlink_components(&canon, "src/converted") {
        symlink_violations.insert(msg);
    } else {
        let converted_dir = canon.join("src").join("converted");
        match fs::symlink_metadata(&converted_dir) {
            Ok(meta) => {
                if is_reparse_or_symlink(&meta) || !meta.is_dir() {
                    symlink_violations
                        .insert("src/converted is a symlink or non-directory".to_string());
                } else {
                    let mut entries: Vec<String> = Vec::new();
                    let rd = fs::read_dir(&converted_dir).map_err(|e| {
                        SafetyError::runtime(format!("cannot read src/converted: {e}"))
                    })?;
                    for (idx, entry_res) in rd.enumerate() {
                        if idx >= MAX_CONVERTED_DIR_ENTRIES {
                            scan_truncated = true;
                            break;
                        }
                        let entry = entry_res.map_err(|e| {
                            SafetyError::runtime(format!("failed reading src/converted entry: {e}"))
                        })?;
                        let fname = entry.file_name().to_string_lossy().into_owned();
                        let rel = format!("src/converted/{fname}");
                        let emeta = fs::symlink_metadata(entry.path()).map_err(|e| {
                            SafetyError::runtime(format!("cannot inspect '{rel}': {e}"))
                        })?;
                        if is_reparse_or_symlink(&emeta) {
                            symlink_violations.insert(format!("{rel} is a symlink or reparse point"));
                            continue;
                        }
                        if emeta.is_file() && fname.ends_with(".rs") && fname != "mod.rs" {
                            entries.push(rel);
                        }
                    }
                    entries.sort();
                    for rel in entries {
                        if !expected_modules.contains(&rel) {
                            orphaned_modules.push(rel);
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "cannot inspect src/converted: {e}"
                )));
            }
        }
    }

    // 4b. Detect orphaned `.slint` files in `ui/converted/`
    if let Err(msg) = check_no_symlink_components(&canon, "ui/converted") {
        symlink_violations.insert(msg);
    } else {
        let slint_converted_dir = canon.join("ui").join("converted");
        match fs::symlink_metadata(&slint_converted_dir) {
            Ok(meta) => {
                if is_reparse_or_symlink(&meta) || !meta.is_dir() {
                    symlink_violations
                        .insert("ui/converted is a symlink or non-directory".to_string());
                } else {
                    let mut entries: Vec<String> = Vec::new();
                    let rd = fs::read_dir(&slint_converted_dir).map_err(|e| {
                        SafetyError::runtime(format!("cannot read ui/converted: {e}"))
                    })?;
                    for (idx, entry_res) in rd.enumerate() {
                        if idx >= MAX_CONVERTED_DIR_ENTRIES {
                            scan_truncated = true;
                            break;
                        }
                        let entry = entry_res.map_err(|e| {
                            SafetyError::runtime(format!("failed reading ui/converted entry: {e}"))
                        })?;
                        let fname = entry.file_name().to_string_lossy().into_owned();
                        let rel = format!("ui/converted/{fname}");
                        let emeta = fs::symlink_metadata(entry.path()).map_err(|e| {
                            SafetyError::runtime(format!("cannot inspect '{rel}': {e}"))
                        })?;
                        if is_reparse_or_symlink(&emeta) {
                            symlink_violations.insert(format!("{rel} is a symlink or reparse point"));
                            continue;
                        }
                        if emeta.is_file() && fname.ends_with(".slint") {
                            entries.push(rel);
                        }
                    }
                    entries.sort();
                    for rel in entries {
                        if !expected_modules.contains(&rel) {
                            orphaned_modules.push(rel);
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "cannot inspect ui/converted: {e}"
                )));
            }
        }
    }

    // 5. Scan `src/` (bounded depth, lazy directory iteration, aggregate byte cap)
    //    for remaining `{{rustport: ...}}` placeholders.
    let mut rs_files: Vec<String> = Vec::new();
    let mut entries_seen: usize = 0;
    if let Err(msg) = check_no_symlink_components(&canon, "src") {
        symlink_violations.insert(msg);
    } else {
        let src_dir = canon.join("src");
        if let Ok(meta) = fs::symlink_metadata(&src_dir) {
            if is_reparse_or_symlink(&meta) || !meta.is_dir() {
                symlink_violations.insert("src is a symlink or non-directory".to_string());
            } else {
                collect_rs_files(
                    &canon,
                    &src_dir,
                    "src",
                    0,
                    &mut entries_seen,
                    &mut rs_files,
                    &mut symlink_violations,
                    &mut scan_truncated,
                )?;
            }
        }
    }
    rs_files.sort();

    for art in &registered_gated_artifacts {
        if !rs_files.iter().any(|r| r == art) {
            manifest_drift.push(format!(
                "{art} is registered in PORTING_MANIFEST.json but missing on disk"
            ));
        }
    }

    let mut placeholders: Vec<PlaceholderHit> = Vec::new();
    let mut placeholder_total: usize = 0;
    let mut hook_todo_count: usize = 0;
    let mut total_source_bytes: u64 = 0;
    for rel in &rs_files {
        if let Err(msg) = check_no_symlink_components(&canon, rel) {
            symlink_violations.insert(msg);
            continue;
        }
        let full = canon.join(rel);
        let Ok(meta) = fs::symlink_metadata(&full) else {
            continue;
        };
        if is_reparse_or_symlink(&meta) || !meta.is_file() {
            continue;
        }
        if meta.len() > MAX_SOURCE_FILE_BYTES {
            scan_truncated = true;
            continue;
        }
        if total_source_bytes.saturating_add(meta.len()) > MAX_TOTAL_SOURCE_BYTES {
            scan_truncated = true;
            break;
        }
        let Ok(mut file) = safety::open_file_nofollow(&full) else {
            continue;
        };
        let Ok(fmeta) = file.metadata() else {
            continue;
        };
        if !fmeta.is_file() || fmeta.len() > MAX_SOURCE_FILE_BYTES {
            scan_truncated = true;
            continue;
        }
        let mut bytes = Vec::new();
        if file
            .by_ref()
            .take(MAX_SOURCE_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_err()
        {
            continue;
        }
        if bytes.len() as u64 > MAX_SOURCE_FILE_BYTES {
            scan_truncated = true;
            continue;
        }
        total_source_bytes = total_source_bytes.saturating_add(bytes.len() as u64);
        if total_source_bytes > MAX_TOTAL_SOURCE_BYTES {
            scan_truncated = true;
            break;
        }
        let content = String::from_utf8_lossy(&bytes);
        let is_gated_artifact = GATED_ARTIFACTS.iter().any(|g| g == rel);
        if is_gated_artifact && !has_balanced_rust_delimiters(&content) {
            manifest_drift.push(format!("{rel} has unbalanced Rust delimiters"));
        }
        for (idx, line) in content.lines().enumerate() {
            if line.contains(HOOK_TODO_NEEDLE) || line.contains(CLEANUP_TODO_NEEDLE) {
                hook_todo_count += 1;
            }
            if line.contains(PLACEHOLDER_NEEDLE)
                || (is_gated_artifact && line.contains(TODO_NEEDLE))
            {
                placeholder_total += 1;
                if placeholders.len() < limit {
                    placeholders.push(PlaceholderHit {
                        file: rel.clone(),
                        line: idx + 1,
                        snippet: sanitize_terminal_echo(line.trim()),
                    });
                }
            }
        }
    }

    // 6. Pure-std Slint layout (`build.rs`, `ui/app.slint`) and `ui/**/*.slint` audit
    //    with its own bounded directory/byte budgets so a large `src/` cannot starve `ui/`.
    if framework == "slint" {
        if let Err(msg) = check_no_symlink_components(&canon, "build.rs") {
            symlink_violations.insert(msg);
        } else {
            let build_rs_path = canon.join("build.rs");
            match fs::symlink_metadata(&build_rs_path) {
                Ok(meta) => {
                    if is_reparse_or_symlink(&meta) || !meta.is_file() {
                        symlink_violations
                            .insert("build.rs is a symlink or non-file".to_string());
                    } else if meta.len() > MAX_SOURCE_FILE_BYTES {
                        scan_truncated = true;
                    } else if let Ok(mut file) = safety::open_file_nofollow(&build_rs_path) {
                        let mut bytes = Vec::new();
                        if file
                            .by_ref()
                            .take(MAX_SOURCE_FILE_BYTES + 1)
                            .read_to_end(&mut bytes)
                            .is_ok()
                            && bytes.len() as u64 <= MAX_SOURCE_FILE_BYTES
                        {
                            let content = String::from_utf8_lossy(&bytes);
                            if !has_balanced_rust_delimiters(&content) {
                                manifest_drift
                                    .push("build.rs has unbalanced Rust delimiters".to_string());
                            }
                            for (idx, line) in content.lines().enumerate() {
                                if line.contains(HOOK_TODO_NEEDLE)
                                    || line.contains(CLEANUP_TODO_NEEDLE)
                                {
                                    hook_todo_count += 1;
                                }
                                if line.contains(PLACEHOLDER_NEEDLE) {
                                    placeholder_total += 1;
                                    if placeholders.len() < limit {
                                        placeholders.push(PlaceholderHit {
                                            file: "build.rs".to_string(),
                                            line: idx + 1,
                                            snippet: sanitize_terminal_echo(line.trim()),
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    manifest_drift.push("build.rs is missing for slint target".to_string());
                }
                Err(e) => {
                    return Err(SafetyError::runtime(format!("cannot inspect build.rs: {e}")));
                }
            }
        }
        if let Err(msg) = check_no_symlink_components(&canon, "ui/app.slint") {
            symlink_violations.insert(msg);
        } else {
            let app_slint_path = canon.join("ui").join("app.slint");
            match fs::symlink_metadata(&app_slint_path) {
                Ok(meta) => {
                    if is_reparse_or_symlink(&meta) || !meta.is_file() {
                        symlink_violations
                            .insert("ui/app.slint is a symlink or non-file".to_string());
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    manifest_drift.push("ui/app.slint is missing for slint target".to_string());
                }
                Err(e) => {
                    return Err(SafetyError::runtime(format!(
                        "cannot inspect ui/app.slint: {e}"
                    )));
                }
            }
        }
    }

    let mut slint_files: Vec<String> = Vec::new();
    let mut slint_entries_seen: usize = 0;
    if let Err(msg) = check_no_symlink_components(&canon, "ui") {
        symlink_violations.insert(msg);
    } else {
        let ui_dir = canon.join("ui");
        if let Ok(meta) = fs::symlink_metadata(&ui_dir) {
            if is_reparse_or_symlink(&meta) || !meta.is_dir() {
                symlink_violations.insert("ui is a symlink or non-directory".to_string());
            } else {
                collect_slint_files(
                    &canon,
                    &ui_dir,
                    "ui",
                    0,
                    &mut slint_entries_seen,
                    &mut slint_files,
                    &mut manifest_drift,
                    &mut symlink_violations,
                    &mut scan_truncated,
                )?;
            }
        }
    }
    slint_files.sort();
    let mut slint_source_bytes: u64 = 0;
    for rel in &slint_files {
        if let Err(msg) = check_no_symlink_components(&canon, rel) {
            symlink_violations.insert(msg);
            continue;
        }
        let full = canon.join(rel);
        let Ok(meta) = fs::symlink_metadata(&full) else { continue; };
        if is_reparse_or_symlink(&meta) || !meta.is_file() { continue; }
        if meta.len() > MAX_SOURCE_FILE_BYTES { scan_truncated = true; continue; }
        if slint_source_bytes.saturating_add(meta.len()) > MAX_TOTAL_SOURCE_BYTES {
            scan_truncated = true;
            break;
        }
        let Ok(mut file) = safety::open_file_nofollow(&full) else { continue; };
        let Ok(fmeta) = file.metadata() else { continue; };
        if !fmeta.is_file() || fmeta.len() > MAX_SOURCE_FILE_BYTES { scan_truncated = true; continue; }
        let mut bytes = Vec::new();
        if file.by_ref().take(MAX_SOURCE_FILE_BYTES + 1).read_to_end(&mut bytes).is_err() {
            continue;
        }
        if bytes.len() as u64 > MAX_SOURCE_FILE_BYTES { scan_truncated = true; continue; }
        slint_source_bytes = slint_source_bytes.saturating_add(bytes.len() as u64);
        if slint_source_bytes > MAX_TOTAL_SOURCE_BYTES { scan_truncated = true; break; }
        let content = String::from_utf8_lossy(&bytes);
        if let Err(reason) = audit_slint_source(&content) {
            manifest_drift.push(format!("{rel}: {reason}"));
        }
        for (idx, line) in content.lines().enumerate() {
            if line.contains(HOOK_TODO_NEEDLE) || line.contains(CLEANUP_TODO_NEEDLE) {
                hook_todo_count += 1;
            }
            if line.contains(PLACEHOLDER_NEEDLE) {
                placeholder_total += 1;
                if placeholders.len() < limit {
                    placeholders.push(PlaceholderHit {
                        file: rel.clone(),
                        line: idx + 1,
                        snippet: sanitize_terminal_echo(line.trim()),
                    });
                }
            }
        }
    }

    let slint_callback_todo_count = if framework == "slint" {
        count_slint_callback_todos(&canon)
    } else {
        0
    };

    Ok(finalize_report(
        display_dir,
        framework,
        expected_modules.len(),
        missing_modules,
        missing_assets,
        orphaned_modules,
        manifest_drift,
        symlink_violations.into_iter().collect(),
        placeholders,
        placeholder_total,
        hook_todo_count,
        slint_callback_todo_count,
        lowering_loss_count,
        scan_truncated,
        limit,
    ))
}

#[allow(clippy::too_many_arguments)]
fn collect_rs_files(
    canon: &Path,
    dir: &Path,
    rel_prefix: &str,
    depth: usize,
    entries_seen: &mut usize,
    out: &mut Vec<String>,
    symlink_violations: &mut BTreeSet<String>,
    scan_truncated: &mut bool,
) -> Result<(), SafetyError> {
    if out.len() >= MAX_SCAN_RS_FILES || *entries_seen >= MAX_SCAN_DIR_ENTRIES {
        *scan_truncated = true;
        return Ok(());
    }
    let rd = fs::read_dir(dir).map_err(|e| {
        SafetyError::runtime(format!("cannot read directory '{rel_prefix}': {e}"))
    })?;

    let mut subdirs: Vec<(String, std::path::PathBuf)> = Vec::new();
    for entry_res in rd {
        if out.len() >= MAX_SCAN_RS_FILES || *entries_seen >= MAX_SCAN_DIR_ENTRIES {
            *scan_truncated = true;
            break;
        }
        *entries_seen += 1;
        let entry = entry_res.map_err(|e| {
            SafetyError::runtime(format!("failed iterating '{rel_prefix}': {e}"))
        })?;
        let fname = entry.file_name().to_string_lossy().into_owned();
        let rel = format!("{rel_prefix}/{fname}");
        let path = canon.join(&rel);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_reparse_or_symlink(&meta) {
            symlink_violations.insert(format!("{rel} is a symlink or reparse point"));
            continue;
        }
        if meta.is_dir() {
            if depth < MAX_SCAN_DEPTH {
                subdirs.push((rel, path));
            } else {
                *scan_truncated = true;
            }
        } else if meta.is_file() && fname.ends_with(".rs") {
            out.push(rel);
        }
    }

    subdirs.sort_by(|a, b| a.0.cmp(&b.0));
    for (sub_rel, sub_path) in subdirs {
        if out.len() >= MAX_SCAN_RS_FILES || *entries_seen >= MAX_SCAN_DIR_ENTRIES {
            *scan_truncated = true;
            break;
        }
        collect_rs_files(
            canon,
            &sub_path,
            &sub_rel,
            depth + 1,
            entries_seen,
            out,
            symlink_violations,
            scan_truncated,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn collect_slint_files(
    canon: &Path,
    dir: &Path,
    rel_prefix: &str,
    depth: usize,
    entries_seen: &mut usize,
    out: &mut Vec<String>,
    manifest_drift: &mut Vec<String>,
    symlink_violations: &mut BTreeSet<String>,
    scan_truncated: &mut bool,
) -> Result<(), SafetyError> {
    if out.len() >= MAX_SCAN_RS_FILES || *entries_seen >= MAX_SCAN_DIR_ENTRIES {
        *scan_truncated = true;
        return Ok(());
    }
    let rd = fs::read_dir(dir).map_err(|e| {
        SafetyError::runtime(format!("cannot read directory '{rel_prefix}': {e}"))
    })?;
    let mut subdirs: Vec<(String, std::path::PathBuf)> = Vec::new();
    for entry_res in rd {
        if out.len() >= MAX_SCAN_RS_FILES || *entries_seen >= MAX_SCAN_DIR_ENTRIES {
            *scan_truncated = true;
            break;
        }
        *entries_seen += 1;
        let entry = entry_res.map_err(|e| {
            SafetyError::runtime(format!("failed iterating '{rel_prefix}': {e}"))
        })?;
        let fname = entry.file_name().to_string_lossy().into_owned();
        let rel = format!("{rel_prefix}/{fname}");
        let path = canon.join(&rel);
        let Ok(meta) = fs::symlink_metadata(&path) else { continue; };
        if is_reparse_or_symlink(&meta) {
            symlink_violations.insert(format!("{rel} is a symlink or reparse point"));
            continue;
        }
        if meta.is_dir() {
            if depth < MAX_SCAN_DEPTH {
                subdirs.push((rel, path));
            } else {
                *scan_truncated = true;
            }
        } else if meta.is_file() {
            if fname.ends_with(".slint") {
                out.push(rel);
            } else if fname.to_ascii_lowercase().ends_with(".slint") {
                manifest_drift.push(format!(
                    "{rel}: non-lowercase .slint extension rejected (use lowercase .slint)"
                ));
            }
        }
    }
    subdirs.sort_by(|a, b| a.0.cmp(&b.0));
    for (sub_rel, sub_path) in subdirs {
        if out.len() >= MAX_SCAN_RS_FILES || *entries_seen >= MAX_SCAN_DIR_ENTRIES {
            *scan_truncated = true;
            break;
        }
        collect_slint_files(
            canon, &sub_path, &sub_rel, depth + 1, entries_seen,
            out, manifest_drift, symlink_violations, scan_truncated,
        )?;
    }
    Ok(())
}

/// Pure-std Slint source audit: balanced `{}`, `()`, `[]` outside strings/comments
/// and zero unescaped `\{` interpolation sequences inside string literals.
fn audit_slint_source(src: &str) -> Result<(), &'static str> {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut stack: Vec<u8> = Vec::new();
    let mut block_comment_depth: usize = 0;
    while i < bytes.len() {
        if block_comment_depth > 0 {
            if bytes[i..].starts_with(b"/*") {
                block_comment_depth += 1;
                i += 2;
            } else if bytes[i..].starts_with(b"*/") {
                block_comment_depth -= 1;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if bytes[i..].starts_with(b"//") {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' { i += 1; }
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            block_comment_depth = 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            i += 1;
            let mut closed = false;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    if i + 1 >= bytes.len() {
                        return Err("unterminated escape sequence in Slint string literal");
                    }
                    if bytes[i + 1] == b'{' {
                        return Err("unescaped Slint string interpolation `\\{` detected");
                    }
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                return Err("unterminated Slint string literal");
            }
            continue;
        }
        match bytes[i] {
            b'{' | b'(' | b'[' => stack.push(bytes[i]),
            b'}' => {
                if stack.pop() != Some(b'{') {
                    return Err("unbalanced closing `}` in Slint file");
                }
            }
            b')' => {
                if stack.pop() != Some(b'(') {
                    return Err("unbalanced closing `)` in Slint file");
                }
            }
            b']' => {
                if stack.pop() != Some(b'[') {
                    return Err("unbalanced closing `]` in Slint file");
                }
            }
            _ => {}
        }
        i += 1;
    }
    if block_comment_depth > 0 {
        return Err("unterminated block comment in Slint file");
    }
    if let Some(&open) = stack.last() {
        return Err(match open {
            b'{' => "unbalanced `{}` braces in Slint file",
            b'(' => "unbalanced `()` parentheses in Slint file",
            _ => "unbalanced `[]` brackets in Slint file",
        });
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn finalize_report(
    output_dir: String,
    framework: String,
    expected_modules_count: usize,
    mut missing_modules: Vec<String>,
    mut missing_assets: Vec<String>,
    mut orphaned_modules: Vec<String>,
    mut manifest_drift: Vec<String>,
    mut symlink_violations: Vec<String>,
    placeholders: Vec<PlaceholderHit>,
    placeholder_total: usize,
    hook_todo_count: usize,
    slint_callback_todo_count: usize,
    lowering_loss_count: usize,
    scan_truncated: bool,
    limit: usize,
) -> VerifyReport {
    let missing_modules_count = missing_modules.len();
    let missing_assets_count = missing_assets.len();
    let orphaned_modules_count = orphaned_modules.len();
    let manifest_drift_count = manifest_drift.len();
    let symlink_violations_count = symlink_violations.len();

    let truncated = scan_truncated
        || missing_modules_count > limit
        || missing_assets_count > limit
        || orphaned_modules_count > limit
        || manifest_drift_count > limit
        || symlink_violations_count > limit
        || placeholder_total > limit;

    missing_modules.truncate(limit);
    missing_assets.truncate(limit);
    orphaned_modules.truncate(limit);
    manifest_drift.truncate(limit);
    symlink_violations.truncate(limit);

    let passed = missing_modules_count == 0
        && missing_assets_count == 0
        && orphaned_modules_count == 0
        && manifest_drift_count == 0
        && symlink_violations_count == 0
        && placeholder_total == 0;

    VerifyReport {
        output_dir,
        framework,
        passed,
        truncated,
        expected_modules_count,
        missing_modules_count,
        missing_assets_count,
        orphaned_modules_count,
        manifest_drift_count,
        symlink_violations_count,
        placeholder_total,
        hook_todo_count,
        slint_callback_todo_count,
        lowering_loss_count,
        missing_modules,
        missing_assets,
        orphaned_modules,
        manifest_drift,
        symlink_violations,
        placeholders,
    }
}

/// Single-pass `O(n)` Rust delimiter balance checker (`{}`, `()`, `[]`) that skips
/// line comments, nested block comments, regular & raw string literals (`r#"..."#`,
/// `br#"..."#`), and single- or multi-byte character literals.
fn has_balanced_rust_delimiters(src: &str) -> bool {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut stack: Vec<u8> = Vec::new();
    while i < len {
        // Raw string / byte raw string: r"...", r#"..."#, br"...", br#"..."#
        let prev_is_ident = i > 0
            && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if !prev_is_ident
            && (bytes[i] == b'r'
                || (bytes[i] == b'b' && i + 1 < len && bytes[i + 1] == b'r'))
        {
            let mut j = if bytes[i] == b'b' { i + 2 } else { i + 1 };
            let mut hashes: usize = 0;
            while j < len && bytes[j] == b'#' {
                hashes = hashes.saturating_add(1);
                j += 1;
            }
            if j < len && bytes[j] == b'"' {
                j += 1;
                let mut closed = false;
                while j < len {
                    if bytes[j] == b'"' {
                        let mut matched: usize = 0;
                        let mut k = j + 1;
                        while matched < hashes && k < len && bytes[k] == b'#' {
                            matched += 1;
                            k += 1;
                        }
                        if matched == hashes {
                            j = k;
                            closed = true;
                            break;
                        }
                    }
                    j += 1;
                }
                if !closed {
                    return false;
                }
                i = j;
                continue;
            }
        }

        match bytes[i] {
            b'/' if i + 1 < len && bytes[i + 1] == b'/' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                let mut depth: usize = 1;
                while i + 1 < len && depth > 0 {
                    if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                        depth = depth.saturating_add(1);
                        i += 2;
                    } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                if depth != 0 {
                    return false;
                }
            }
            b'"' => {
                i += 1;
                let mut closed = false;
                while i < len {
                    if bytes[i] == b'\\' {
                        i += 1;
                        if let Some(ch) = src[i..].chars().next() {
                            i += ch.len_utf8();
                        }
                    } else if bytes[i] == b'"' {
                        i += 1;
                        closed = true;
                        break;
                    } else {
                        i += 1;
                    }
                }
                if !closed {
                    return false;
                }
            }
            b'\'' => {
                // Distinguish char literal ('a', '🦀', '\n', '\'') from lifetime ('a, '_).
                if i + 2 < len && bytes[i + 1] == b'\\' {
                    i += 2;
                    if let Some(ch) = src[i..].chars().next() {
                        i += ch.len_utf8();
                    }
                    while i < len && bytes[i] != b'\'' && bytes[i] != b'\n' {
                        i += 1;
                    }
                    if i < len && bytes[i] == b'\'' {
                        i += 1;
                    } else {
                        return false;
                    }
                } else if let Some(ch) = src[i + 1..].chars().next() {
                    let close_idx = i + 1 + ch.len_utf8();
                    if close_idx < len && bytes[close_idx] == b'\'' {
                        i = close_idx + 1;
                    } else {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            b'{' | b'(' | b'[' => {
                stack.push(bytes[i]);
                i += 1;
            }
            b'}' => {
                if stack.pop() != Some(b'{') {
                    return false;
                }
                i += 1;
            }
            b')' => {
                if stack.pop() != Some(b'(') {
                    return false;
                }
                i += 1;
            }
            b']' => {
                if stack.pop() != Some(b'[') {
                    return false;
                }
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    stack.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn verify_detects_clean_output_drift_orphans_and_placeholders() {
        let base = env::temp_dir().join(format!("rustport_verify_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("src").join("converted")).unwrap();
        fs::create_dir_all(base.join("assets")).unwrap();

        fs::write(
            base.join("PORTING_STATE.json"),
            r#"{
  "schema_version": 1,
  "framework": "dioxus",
  "converted_modules": ["src/converted/home.rs", "src/converted/missing_page.rs"],
  "preexisting_modules": [],
  "module_sources": [
    {"module": "src/converted/home.rs", "source": "src/Home.tsx"},
    {"module": "src/converted/missing_page.rs", "source": "src/Ghost.tsx"}
  ],
  "assets": [
    {"source": "public/logo.png", "copied_to": "assets/logo.png"}
  ]
}"#,
        )
        .unwrap();

        fs::write(
            base.join("PORTING_MANIFEST.json"),
            r#"{
  "schema_version": 1,
  "tool": "rustport",
  "framework": {"id": "dioxus"},
  "html_files": [],
  "jsx_files": ["src/Home.tsx"],
  "sfc_files": [],
  "code_files_pending_port": []
}"#,
        )
        .unwrap();

        fs::write(
            base.join("src").join("converted").join("home.rs"),
            "pub fn Home() {\n    // {{rustport: map custom hook}}\n}\n",
        )
        .unwrap();
        fs::write(
            base.join("src").join("converted").join("orphan.rs"),
            "pub fn Orphan() {}\n",
        )
        .unwrap();

        let report = verify_port_output(&base, DEFAULT_VERIFY_LIMIT).unwrap();
        assert!(!report.passed);
        assert_eq!(report.expected_modules_count, 2);
        assert_eq!(report.missing_modules, vec!["src/converted/missing_page.rs"]);
        assert_eq!(report.missing_assets, vec!["assets/logo.png"]);
        assert_eq!(report.orphaned_modules, vec!["src/converted/orphan.rs"]);
        assert_eq!(report.manifest_drift.len(), 1);
        assert!(report.manifest_drift[0].contains("src/Ghost.tsx"));
        assert_eq!(report.placeholder_total, 1);
        assert_eq!(report.placeholders[0].file, "src/converted/home.rs");
        assert_eq!(report.placeholders[0].line, 2);

        let json_out = report.to_json();
        assert!(json::parse(&json_out).is_ok());
        let human = report.to_human();
        assert!(human.contains("DRIFT DETECTED"), "{human}");
        assert!(human.contains("symlinks: 0"), "{human}");

        // Now fix every finding and verify PASS
        fs::write(
            base.join("src").join("converted").join("home.rs"),
            "pub fn Home() {}\n",
        )
        .unwrap();
        fs::write(
            base.join("src").join("converted").join("missing_page.rs"),
            "pub fn MissingPage() {}\n",
        )
        .unwrap();
        fs::remove_file(base.join("src").join("converted").join("orphan.rs")).unwrap();
        fs::write(base.join("assets").join("logo.png"), b"png").unwrap();
        fs::write(
            base.join("PORTING_MANIFEST.json"),
            r#"{
  "schema_version": 1,
  "tool": "rustport",
  "framework": {"id": "dioxus"},
  "html_files": [],
  "jsx_files": ["src/Home.tsx", "src/Ghost.tsx"],
  "sfc_files": [],
  "code_files_pending_port": []
}"#,
        )
        .unwrap();

        let clean = verify_port_output(&base, DEFAULT_VERIFY_LIMIT).unwrap();
        assert!(clean.passed, "expected PASS: {clean:?}");
        assert!(clean.to_human().contains("PASS"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn verify_rejects_invalid_limit_and_traversal_state() {
        let base = env::temp_dir().join(format!("rustport_verify_bad_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        assert!(verify_port_output(&base, 0).is_err());
        assert!(verify_port_output(&base, MAX_VERIFY_LIMIT + 1).is_err());

        fs::write(
            base.join("PORTING_STATE.json"),
            r#"{
  "schema_version": 1,
  "framework": "dioxus",
  "converted_modules": ["src/converted/../../etc/passwd.rs"]
}"#,
        )
        .unwrap();
        let err = verify_port_output(&base, DEFAULT_VERIFY_LIMIT).unwrap_err();
        assert!(err.message.contains("unsafe module path"), "{}", err.message);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn verify_hardening_rejects_bad_types_reserved_names_bidi_and_records_manifest_errors() {
        let base = env::temp_dir().join(format!("rustport_verify_harden_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("src").join("converted")).unwrap();

        // 1. Non-array module_sources must be rejected (not silently ignored)
        fs::write(
            base.join("PORTING_STATE.json"),
            r#"{"schema_version":1,"framework":"dioxus","converted_modules":[],"module_sources":"bad"}"#,
        )
        .unwrap();
        let err = verify_port_output(&base, DEFAULT_VERIFY_LIMIT).unwrap_err();
        assert!(err.message.contains("module_sources must be an array"), "{}", err.message);

        // 2. Non-array assets must be rejected
        fs::write(
            base.join("PORTING_STATE.json"),
            r#"{"schema_version":1,"framework":"dioxus","converted_modules":[],"assets":123}"#,
        )
        .unwrap();
        let err = verify_port_output(&base, DEFAULT_VERIFY_LIMIT).unwrap_err();
        assert!(err.message.contains("assets must be an array"), "{}", err.message);

        // 3. Windows reserved device names and BiDi overrides are rejected
        assert!(!is_safe_rel_path("src/converted/NUL.rs"));
        assert!(!is_safe_rel_path("src/converted/com1.rs"));
        assert!(!is_safe_rel_path("src/converted/foo\u{202E}bar.rs"));

        // 4. Malformed manifest field + internal module_sources mismatch recorded as manifest_drift
        fs::write(
            base.join("PORTING_STATE.json"),
            r#"{
  "schema_version": 1,
  "framework": "dioxus",
  "converted_modules": [],
  "module_sources": [{"module": "src/converted/ghost.rs", "source": "src/Ghost.tsx"}]
}"#,
        )
        .unwrap();
        fs::write(
            base.join("PORTING_MANIFEST.json"),
            r#"{
  "schema_version": 1,
  "framework": {"id": "dioxus"},
  "jsx_files": "not-an-array"
}"#,
        )
        .unwrap();
        let report = verify_port_output(&base, DEFAULT_VERIFY_LIMIT).unwrap();
        assert!(!report.passed);
        assert!(
            report
                .manifest_drift
                .iter()
                .any(|d| d.contains("field 'jsx_files' invalid")),
            "{:?}",
            report.manifest_drift
        );
        assert!(
            report
                .manifest_drift
                .iter()
                .any(|d| d.contains("absent from converted/preexisting modules")),
            "{:?}",
            report.manifest_drift
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn verify_blocks_intermediate_symlink_dir_and_deduplicates_violations() {
        use std::os::unix::fs::symlink;
        let base = env::temp_dir().join(format!("rustport_verify_sym_{}", std::process::id()));
        let outside = env::temp_dir().join(format!("rustport_verify_out_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(base.join("src")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.rs"), "// {{rustport: leaked}}\n").unwrap();

        // Point src/converted -> outside
        symlink(&outside, base.join("src").join("converted")).unwrap();

        fs::write(
            base.join("PORTING_STATE.json"),
            r#"{
  "schema_version": 1,
  "framework": "dioxus",
  "converted_modules": ["src/converted/secret.rs"]
}"#,
        )
        .unwrap();
        fs::write(
            base.join("PORTING_MANIFEST.json"),
            r#"{"schema_version":1,"framework":{"id":"dioxus"}}"#,
        )
        .unwrap();

        let report = verify_port_output(&base, DEFAULT_VERIFY_LIMIT).unwrap();
        assert!(!report.passed);
        assert_eq!(report.placeholder_total, 0, "must not read outside symlinked dir");
        assert_eq!(
            report.symlink_violations_count, 1,
            "symlink violation must be deduplicated: {:?}",
            report.symlink_violations
        );

        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn balanced_rust_delimiters_handles_raw_strings_multibyte_chars_and_unclosed_literals() {
        assert!(has_balanced_rust_delimiters(r##"fn f() { let s = r#"\"#; }"##));
        assert!(has_balanced_rust_delimiters(r##"fn f() { let s = r#""}"#; }"##));
        assert!(has_balanced_rust_delimiters(r##"fn f() { let b = br#"{"#; }"##));
        assert!(has_balanced_rust_delimiters("fn f<'a>(x: &'a str) { let q = ('\\'', '}'); }"));
        assert!(has_balanced_rust_delimiters("fn f() { let s = \"a\\\u{00e9}{\"; }"));
        assert!(has_balanced_rust_delimiters("fn f() { let s = ['🦀', '{', '\\'']; }"));
        assert!(has_balanced_rust_delimiters("fn f<'a>(x: &'a str) -> &'a str { /* /* { */ */ x }"));
        assert!(!has_balanced_rust_delimiters("fn f() {} let s = \"unclosed"));
        assert!(!has_balanced_rust_delimiters(r##"fn f() {} let s = r#"unclosed"##));
        assert!(!has_balanced_rust_delimiters("fn f() { /* /* */ }"));
    }

    #[test]
    fn verify_prefers_lowering_loss_totals_over_capped_array() {
        let dir = env::temp_dir().join(format!("rustport_verify_totals_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src/converted")).unwrap();
        fs::write(dir.join("src/converted/app.rs"), "pub fn app() {}\n").unwrap();
        fs::write(
            dir.join("PORTING_STATE.json"),
            r#"{"schema_version":1,"framework":"egui","converted_modules":["src/converted/app.rs"],"preexisting_modules":[],"module_sources":[{"module":"src/converted/app.rs","source":"src/App.tsx"}],"assets":[]}"#,
        )
        .unwrap();
        fs::write(
            dir.join("PORTING_MANIFEST.json"),
            r#"{"schema_version":1,"framework":{"id":"egui"},"jsx_files":["src/App.tsx"],"lowering_loss_totals":{"css_effect":120,"inline_style":5,"cosmetic_breakpoint":2,"unmapped_token":13},"lowering_losses":[{"category":"css_effect","token":"blur-md","occurrences":1}]}"#,
        )
        .unwrap();
        let report = verify_port_output(&dir, 50).expect("verify ok");
        assert!(report.passed, "report failed: {report:?}");
        assert_eq!(report.lowering_loss_count, 140);
        let _ = fs::remove_dir_all(&dir);
    }


    #[test]
    fn goldfish_audit_verify_module_path_and_slint_delimiters() {
        assert!(!is_safe_module_path("ui/converted/.slint", true));
        assert!(!is_safe_module_path("src/converted/.rs", false));
        assert!(is_safe_module_path("ui/converted/card.slint", true));
        assert!(is_safe_module_path("src/converted/card.rs", false));

        assert!(audit_slint_source("export component A { callback hi(); }").is_ok());
        assert!(audit_slint_source("export component A { callback hi(; }").is_err());
        assert!(audit_slint_source("export component A { property <[int> x; }").is_err());
        assert!(audit_slint_source("export component A { Text { text: \"\\{bad}\"; } }").is_err());
        assert!(audit_slint_source("export component A { Text { text: \"\\\\{ok}\"; } }").is_ok());
    }


#[test]
    fn slint_audit_rejects_misnested_delimiters_and_mismatched_module_ext() {
        assert!(audit_slint_source("export component A { ( ] ) }").is_err());
        assert!(audit_slint_source(r#"export component A { Text { text: "ok"; } }"#).is_ok());
        assert!(is_safe_module_path("ui/converted/app.slint", true));
        assert!(!is_safe_module_path("src/converted/app.rs", true));
        assert!(is_safe_module_path("src/converted/app.rs", false));
        assert!(!is_safe_module_path("ui/converted/app.slint", false));
    }

    #[test]
    fn count_slint_callback_todos_handles_missing_and_present_main_rs() {
        let dir = env::temp_dir().join(format!("rustport_verify_slint_cb_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(count_slint_callback_todos(&dir), 0, "missing src/main.rs must return 0");

        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("src/main.rs"),
            "fn main() {
    app.on_a(|| {
        // TODO(rustport): slint-callback
    });
    app.on_b(|| {
        // TODO(rustport): slint-callback
    });
}
",
        )
        .unwrap();
        assert_eq!(count_slint_callback_todos(&dir), 2);
        let _ = fs::remove_dir_all(&dir);
    }
}
