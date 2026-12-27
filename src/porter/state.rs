//! `PORTING_STATE.json` reader/validator for `--resume` and writer.

use std::fs;
use std::path::Path;

use crate::frameworks::FrameworkInfo;
use crate::json;
use crate::safety::{self, SafetyError};
use crate::scanner::ProjectScan;

use super::{PortReport, StyleMapping};

/// Parsed, validated PORTING_STATE.json from a previous run.
pub(super) struct ResumeState {
    pub(super) converted_modules: Vec<String>,
    pub(super) preexisting_modules: Vec<String>,
    pub(super) module_sources: Vec<(String, String)>,
    pub(super) skipped_paths: Vec<String>,
}

impl ResumeState {
    /// Some(true) if `source_rel` was converted last run, Some(false) if its
    /// module was pre-existing, None if it was not done. Matches by exact
    /// source via `module_sources` when present; falls back to module name
    /// for state files written before that field existed.
    pub(super) fn done_kind(
        &self,
        source_rel: &str,
        candidate_mod: &str,
        is_slint: bool,
    ) -> Option<bool> {
        let module_rel = if is_slint {
            format!("ui/converted/{candidate_mod}.slint")
        } else {
            format!("src/converted/{candidate_mod}.rs")
        };
        if let Some((module, _)) = self
            .module_sources
            .iter()
            .find(|(_, source)| source == source_rel)
        {
            if module != &module_rel {
                return None;
            }
            if self.converted_modules.contains(module) {
                return Some(true);
            }
            if self.preexisting_modules.contains(module) {
                return Some(false);
            }
            return None;
        }
        if !self.module_sources.is_empty() {
            return None;
        }
        if self.converted_modules.contains(&module_rel) {
            Some(true)
        } else if self.preexisting_modules.contains(&module_rel) {
            Some(false)
        } else {
            None
        }
    }
}

const MAX_STATE_BYTES: u64 = 16 * 1024 * 1024;

/// Load and validate `<output>/PORTING_STATE.json` for --resume.
/// Missing file is Ok(None) (fresh port). Symlinked, oversized, malformed,
/// wrong-framework, or traversal-carrying state is a safety error (exit 2);
/// the file is never modified by a failed load.
pub(super) fn load_resume_state(
    out_root: &Path,
    framework_id: &str,
) -> Result<Option<ResumeState>, SafetyError> {
    let state_path = out_root.join("PORTING_STATE.json");
    let meta = match fs::symlink_metadata(&state_path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(SafetyError::runtime(format!(
                "cannot inspect PORTING_STATE.json ({}): {e}",
                state_path.display()
            )));
        }
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(SafetyError::new(
            "safety block: PORTING_STATE.json must be a regular file, not a symlink",
        ));
    }
    if meta.len() > MAX_STATE_BYTES {
        return Err(SafetyError::new(
            "safety block: PORTING_STATE.json exceeds the 16 MiB resume limit",
        ));
    }
    let mut file = safety::open_file_nofollow(&state_path)?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(&mut file, MAX_STATE_BYTES + 1),
        &mut bytes,
    )
    .map_err(|e| SafetyError::runtime(format!("cannot read PORTING_STATE.json: {e}")))?;
    if bytes.len() as u64 > MAX_STATE_BYTES {
        return Err(SafetyError::new(
            "safety block: PORTING_STATE.json exceeds the 16 MiB resume limit",
        ));
    }
    let text = String::from_utf8(bytes).map_err(|_| {
        SafetyError::new("safety block: PORTING_STATE.json is not valid UTF-8; refusing to resume")
    })?;
    parse_resume_state(&text, framework_id).map(Some)
}

fn state_err(msg: &str) -> SafetyError {
    SafetyError::new(format!(
        "safety block: invalid PORTING_STATE.json ({msg}); refusing to resume, state left untouched"
    ))
}

pub(super) fn parse_resume_state(text: &str, framework_id: &str) -> Result<ResumeState, SafetyError> {
    // Shared hardened JSON parser: bounded depth/nodes, duplicate keys
    // rejected, strict numbers. (A second hand-rolled parser here was
    // removed in the beta03 security audit.)
    let value = json::parse(text).map_err(|e| state_err(&e))?;
    let obj = match &value {
        json::Value::Object(entries) => entries,
        _ => return Err(state_err("top level must be an object")),
    };
    let get = |key: &str| obj.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    match get("schema_version") {
        Some(json::Value::Number(n)) if *n == 1.0 => {}
        _ => return Err(state_err("schema_version must be 1")),
    }
    match get("framework") {
        Some(json::Value::String(fw)) if fw == framework_id => {}
        Some(json::Value::String(fw)) => {
            return Err(state_err(&format!(
                "framework '{fw}' does not match requested '{framework_id}'"
            )));
        }
        _ => return Err(state_err("framework is missing")),
    }
    let string_list = |key: &str| -> Result<Vec<String>, SafetyError> {
        match get(key) {
            None => Ok(Vec::new()),
            Some(json::Value::Array(items)) => {
                if items.len() > 100_000 {
                    return Err(state_err(&format!("{key} has too many entries")));
                }
                items
                    .iter()
                    .map(|item| match item {
                        json::Value::String(s) => Ok(s.clone()),
                        _ => Err(state_err(&format!("{key} must contain only strings"))),
                    })
                    .collect()
            }
            Some(_) => Err(state_err(&format!("{key} must be an array"))),
        }
    };
    let is_slint = framework_id == "slint";
    let converted_modules = string_list("converted_modules")?;
    let preexisting_modules = string_list("preexisting_modules")?;
    for module in converted_modules.iter().chain(preexisting_modules.iter()) {
        if !is_safe_module_path(module, is_slint) {
            return Err(state_err(&format!("unsafe module path '{module}'")));
        }
    }
    let field_str = |item: &json::Value, key: &str| -> Option<String> {
        item.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
    };
    let mut module_sources = Vec::new();
    if let Some(json::Value::Array(items)) = get("module_sources") {
        if items.len() > 100_000 {
            return Err(state_err("module_sources has too many entries"));
        }
        for item in items {
            if !matches!(item, json::Value::Object(_)) {
                return Err(state_err("module_sources entries must be objects"));
            }
            let (Some(module), Some(source)) =
                (field_str(item, "module"), field_str(item, "source"))
            else {
                return Err(state_err("module_sources entries need module and source strings"));
            };
            if !is_safe_module_path(&module, is_slint) || !is_safe_rel_path(&source) {
                return Err(state_err("unsafe path in module_sources"));
            }
            module_sources.push((module, source));
        }
    }
    // Validate assets entries when present (forward compatibility):
    // copied_to must stay under assets/ with portable components.
    if let Some(json::Value::Array(items)) = get("assets") {
        if items.len() > 100_000 {
            return Err(state_err("assets has too many entries"));
        }
        for item in items {
            let (Some(source), Some(copied_to)) =
                (field_str(item, "source"), field_str(item, "copied_to"))
            else {
                return Err(state_err("assets entries need source and copied_to strings"));
            };
            if !is_safe_rel_path(&source)
                || !copied_to.starts_with("assets/")
                || !is_safe_rel_path(&copied_to)
            {
                return Err(state_err("unsafe path in assets"));
            }
        }
    }
    let mut skipped_paths = Vec::new();
    if let Some(json::Value::Array(items)) = get("pending") {
        if items.len() > 100_000 {
            return Err(state_err("pending has too many entries"));
        }
        for item in items {
            if !matches!(item, json::Value::Object(_)) {
                return Err(state_err("pending entries must be objects"));
            }
            let Some(path) = field_str(item, "path") else {
                return Err(state_err("pending entries need a path string"));
            };
            if !is_safe_rel_path(&path) {
                return Err(state_err(&format!("unsafe pending path '{path}'")));
            }
            if field_str(item, "status").as_deref() == Some("skipped") {
                skipped_paths.push(path);
            }
        }
    }
    Ok(ResumeState {
        converted_modules,
        preexisting_modules,
        module_sources,
        skipped_paths,
    })
}

/// Module paths in state must match the active framework:
/// `ui/converted/<ident>.slint` for `slint`, or `src/converted/<ident>.rs` otherwise.
fn is_safe_module_path(path: &str, is_slint: bool) -> bool {
    let stem = if is_slint {
        let Some(rest) = path.strip_prefix("ui/converted/") else { return false; };
        let Some(stem) = rest.strip_suffix(".slint") else { return false; };
        stem
    } else {
        let Some(rest) = path.strip_prefix("src/converted/") else { return false; };
        let Some(stem) = rest.strip_suffix(".rs") else { return false; };
        stem
    };
    !stem.is_empty()
        && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !crate::paths::is_windows_reserved(stem)
}

/// Relative paths in state: no absolute/drive/UNC paths, no `..`
/// segment under either separator, no empty segments, no control
/// characters. A single backslash inside a Unix filename segment
/// (e.g. `back\slash.html`) stays legal; `..\evil` does not.
fn is_safe_rel_path(path: &str) -> bool {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.chars().any(|c| c.is_control())
        || safety::has_windows_drive_or_unc(path)
    {
        return false;
    }
    !path
        .split(['/', '\\'])
        .any(|seg| seg == ".." || seg.is_empty())
        && !path.split('/').any(|seg| seg.is_empty())
}

pub(super) fn build_porting_state(
    fw: &FrameworkInfo,
    scan: &ProjectScan,
    converted_mods: &[String],
    preexisting_mods: &[String],
    module_sources: &[(String, String)],
    styles: &[StyleMapping],
    report: &PortReport,
) -> String {
    // Only modules written (or planned in dry-run) by this run are claimed converted.
    let is_slint = fw.id == "slint";
    let fmt_mod = |m: &String| {
        if is_slint {
            format!("ui/converted/{m}.slint")
        } else {
            format!("src/converted/{m}.rs")
        }
    };
    let modules: Vec<String> = converted_mods.iter().map(fmt_mod).collect();
    let preexisting: Vec<String> = preexisting_mods.iter().map(fmt_mod).collect();
    let mut pending: Vec<String> = scan
        .code_files
        .iter()
        .map(|f| match report.skipped_with_reason.iter().find(|(p, _)| p == f) {
            Some((_, reason)) => format!(
                "{{\"path\": {}, \"status\": \"skipped\", \"reason\": {}}}",
                json::escape(f),
                json::escape(reason)
            ),
            None => format!("{{\"path\": {}, \"status\": \"pending\"}}", json::escape(f)),
        })
        .collect();
    // Unclassified files (config, docs, lockfiles) are accounted, not dropped.
    for f in &scan.other_files {
        pending.push(format!(
            "{{\"path\": {}, \"status\": \"unclassified\"}}",
            json::escape(f)
        ));
    }
    for (path, reason) in &report.skipped_with_reason {
        if !scan.code_files.contains(path) {
            pending.push(format!(
                "{{\"path\": {}, \"status\": \"skipped\", \"reason\": {}}}",
                json::escape(path),
                json::escape(reason)
            ));
        }
    }
    format!(
        concat!(
            "{{\n",
            "  \"schema_version\": 1,\n",
            "  \"tool\": \"rustport\",\n",
            "  \"framework\": {},\n",
            "  \"truncated\": {},\n",
            "  \"converted_modules\": {},\n",
            "  \"preexisting_modules\": {},\n",
            "  \"module_sources\": [{}],\n",
            "  \"styles\": [{}],\n",
            "  \"assets\": [{}],\n",
            "  \"warnings\": {},\n",
            "  \"pending\": [{}]\n",
            "}}\n"
        ),
        json::escape(fw.id),
        report.truncated,
        json::string_array(&modules),
        json::string_array(&preexisting),
        module_sources
            .iter()
            .map(|(module, source)| format!(
                "{{\"module\": {}, \"source\": {}}}",
                json::escape(module),
                json::escape(source)
            ))
            .collect::<Vec<_>>()
            .join(", "),
        styles
            .iter()
            .map(|style| format!(
                "{{\"source\": {}, \"copied_to\": {}, \"used_by\": {}}}",
                json::escape(&style.source),
                json::escape(&style.copied_to),
                json::string_array(&style.used_by)
            ))
            .collect::<Vec<_>>()
            .join(", "),
        report
            .assets
            .iter()
            .map(|a| format!(
                "{{\"source\": {}, \"copied_to\": {}, \"referenced_by\": {}}}",
                json::escape(&a.source),
                json::escape(&a.copied_to),
                json::string_array(&a.referenced_by)
            ))
            .collect::<Vec<_>>()
            .join(", "),
        json::string_array(&report.warnings),
        pending.join(", ")
    )
}

/// A single skipped file recorded in `PORTING_STATE.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedEntry {
    pub path: String,
    pub reason: String,
}

/// Read-only progress summary loaded from `<output>/PORTING_STATE.json`.
#[derive(Debug, Clone)]
pub struct PortStatus {
    pub output_dir: String,
    pub framework: String,
    pub truncated: bool,
    pub converted_modules: Vec<String>,
    pub preexisting_modules: Vec<String>,
    pub pending_files: Vec<String>,
    pub unclassified_files: Vec<String>,
    pub skipped_with_reason: Vec<SkippedEntry>,
    pub styles_count: usize,
    pub assets_count: usize,
    pub hook_todo_count: usize,
    pub slint_callback_todo_count: usize,
    pub warnings: Vec<String>,
    pub next_batch: Vec<String>,
}

/// Default maximum number of files suggested in `PortStatus::next_batch`.
pub const DEFAULT_STATUS_BATCH_LIMIT: usize = 10;
/// Hard ceiling for `PortStatus::next_batch` to keep output bounded for agents.
pub const MAX_STATUS_BATCH_LIMIT: usize = 100;

/// Safely read and validate `<output>/PORTING_STATE.json` without following
/// symlinks or modifying any file on disk.
pub fn read_port_status(output_dir: &Path, batch_limit: usize) -> Result<PortStatus, SafetyError> {
    if batch_limit == 0 || batch_limit > MAX_STATUS_BATCH_LIMIT {
        return Err(SafetyError::new(format!(
            "usage error: --limit must be between 1 and {MAX_STATUS_BATCH_LIMIT} (got {batch_limit})"
        )));
    }
    let canon = safety::validate_source_dir(output_dir)?;
    let state_path = canon.join("PORTING_STATE.json");
    let meta = match fs::symlink_metadata(&state_path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(SafetyError::new(format!(
                "no PORTING_STATE.json found in '{}' (run `rustport port` first)",
                crate::paths::normalize_display(&canon.to_string_lossy())
            )));
        }
        Err(e) => {
            return Err(SafetyError::runtime(format!(
                "cannot inspect PORTING_STATE.json ({}): {e}",
                state_path.display()
            )));
        }
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(SafetyError::new(
            "safety block: PORTING_STATE.json must be a regular file, not a symlink",
        ));
    }
    if meta.len() > MAX_STATE_BYTES {
        return Err(SafetyError::new(
            "safety block: PORTING_STATE.json exceeds the 16 MiB state limit",
        ));
    }
    let mut file = safety::open_file_nofollow(&state_path)?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(&mut file, MAX_STATE_BYTES + 1),
        &mut bytes,
    )
    .map_err(|e| SafetyError::runtime(format!("cannot read PORTING_STATE.json: {e}")))?;
    if bytes.len() as u64 > MAX_STATE_BYTES {
        return Err(SafetyError::new(
            "safety block: PORTING_STATE.json exceeds the 16 MiB state limit",
        ));
    }
    let text = String::from_utf8(bytes).map_err(|_| {
        SafetyError::new("safety block: PORTING_STATE.json is not valid UTF-8; refusing to read status")
    })?;
    let mut status = parse_port_status(&text, &crate::paths::normalize_display(&canon.to_string_lossy()), batch_limit)?;
    let (hook_todos, capped) = count_status_hook_todos(&canon, &status);
    status.hook_todo_count = hook_todos;
    if status.framework == "slint" {
        status.slint_callback_todo_count = crate::verify::count_slint_callback_todos(&canon);
    }
    if capped {
        status.warnings.push(
            "hook_todo_count scan reached 16 MiB cumulative byte cap; count may be partial"
                .to_string(),
        );
    }
    Ok(status)
}

fn status_err(msg: &str) -> SafetyError {
    SafetyError::new(format!(
        "safety block: invalid PORTING_STATE.json ({msg}); refusing to read status"
    ))
}

fn parse_port_status(
    text: &str,
    output_dir: &str,
    batch_limit: usize,
) -> Result<PortStatus, SafetyError> {
    let value = json::parse(text).map_err(|e| status_err(&e))?;
    let obj = match &value {
        json::Value::Object(entries) => entries,
        _ => return Err(status_err("top level must be an object")),
    };
    let get = |key: &str| obj.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    match get("schema_version") {
        Some(json::Value::Number(n)) if *n == 1.0 => {}
        _ => return Err(status_err("schema_version must be 1")),
    }
    let framework = match get("framework") {
        Some(json::Value::String(fw))
            if !fw.is_empty()
                && fw.len() <= 64
                && fw
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') =>
        {
            fw.clone()
        }
        _ => return Err(status_err("framework is missing or invalid")),
    };
    let truncated = match get("truncated") {
        None => false,
        Some(json::Value::Bool(b)) => *b,
        Some(_) => return Err(status_err("truncated must be a boolean")),
    };
    let string_list = |key: &str| -> Result<Vec<String>, SafetyError> {
        match get(key) {
            None => Ok(Vec::new()),
            Some(json::Value::Array(items)) => {
                if items.len() > 100_000 {
                    return Err(status_err(&format!("{key} has too many entries")));
                }
                items
                    .iter()
                    .map(|item| match item {
                        json::Value::String(s) => Ok(s.clone()),
                        _ => Err(status_err(&format!("{key} must contain only strings"))),
                    })
                    .collect()
            }
            Some(_) => Err(status_err(&format!("{key} must be an array"))),
        }
    };
    let converted_modules = string_list("converted_modules")?;
    let preexisting_modules = string_list("preexisting_modules")?;
    let is_slint = framework == "slint";
    for module in converted_modules.iter().chain(preexisting_modules.iter()) {
        if !is_safe_module_path(module, is_slint) {
            return Err(status_err(&format!("unsafe module path '{module}'")));
        }
    }
    let warnings = string_list("warnings")?;
    for w in &warnings {
        if w.len() > 1024 || w.chars().any(|c| c.is_control()) {
            return Err(status_err("unsafe control character or oversize entry in warnings"));
        }
    }
    let field_str = |item: &json::Value, key: &str| -> Option<String> {
        item.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
    };
    let styles_count = match get("styles") {
        None => 0,
        Some(json::Value::Array(items)) => {
            if items.len() > 100_000 {
                return Err(status_err("styles has too many entries"));
            }
            for item in items {
                let (Some(source), Some(copied_to)) =
                    (field_str(item, "source"), field_str(item, "copied_to"))
                else {
                    return Err(status_err("styles entries need source and copied_to strings"));
                };
                if !is_safe_rel_path(&source)
                    || (!copied_to.is_empty() && !is_safe_rel_path(&copied_to))
                {
                    return Err(status_err("unsafe path in styles"));
                }
            }
            items.len()
        }
        Some(_) => return Err(status_err("styles must be an array")),
    };
    let assets_count = match get("assets") {
        None => 0,
        Some(json::Value::Array(items)) => {
            if items.len() > 100_000 {
                return Err(status_err("assets has too many entries"));
            }
            for item in items {
                let (Some(source), Some(copied_to)) =
                    (field_str(item, "source"), field_str(item, "copied_to"))
                else {
                    return Err(status_err("assets entries need source and copied_to strings"));
                };
                if !is_safe_rel_path(&source)
                    || !copied_to.starts_with("assets/")
                    || !is_safe_rel_path(&copied_to)
                {
                    return Err(status_err("unsafe path in assets"));
                }
            }
            items.len()
        }
        Some(_) => return Err(status_err("assets must be an array")),
    };
    let mut pending_files = Vec::new();
    let mut unclassified_files = Vec::new();
    let mut skipped_with_reason = Vec::new();
    match get("pending") {
        None => {}
        Some(json::Value::Array(items)) => {
            if items.len() > 100_000 {
                return Err(status_err("pending has too many entries"));
            }
            for item in items {
                if !matches!(item, json::Value::Object(_)) {
                    return Err(status_err("pending entries must be objects"));
                }
                let Some(path) = field_str(item, "path") else {
                    return Err(status_err("pending entries need a path string"));
                };
                if !is_safe_rel_path(&path) {
                    return Err(status_err(&format!("unsafe pending path '{path}'")));
                }
                match field_str(item, "status").as_deref() {
                    Some("skipped") => {
                        let reason = field_str(item, "reason").unwrap_or_default();
                        if reason.len() > 256 || reason.chars().any(|c| c.is_control()) {
                            return Err(status_err("unsafe control character or oversize skipped reason"));
                        }
                        skipped_with_reason.push(SkippedEntry { path, reason });
                    }
                    Some("unclassified") => unclassified_files.push(path),
                    Some("pending") | None => pending_files.push(path),
                    Some(other) => {
                        return Err(status_err(&format!("unknown pending status '{other}'")));
                    }
                }
            }
        }
        Some(_) => return Err(status_err("pending must be an array")),
    }
    let mut next_batch = Vec::new();
    for p in &pending_files {
        if next_batch.len() >= batch_limit {
            break;
        }
        next_batch.push(p.clone());
    }
    if next_batch.len() < batch_limit {
        for s in &skipped_with_reason {
            if next_batch.len() >= batch_limit {
                break;
            }
            if !next_batch.contains(&s.path) {
                next_batch.push(s.path.clone());
            }
        }
    }
    Ok(PortStatus {
        output_dir: output_dir.to_string(),
        framework,
        truncated,
        converted_modules,
        preexisting_modules,
        pending_files,
        unclassified_files,
        skipped_with_reason,
        styles_count,
        assets_count,
        hook_todo_count: 0,
        slint_callback_todo_count: 0,
        warnings,
        next_batch,
    })
}


fn count_status_hook_todos(out_root: &Path, status: &PortStatus) -> (usize, bool) {
    let max_file_bytes = crate::verify::MAX_SOURCE_FILE_BYTES;
    const MAX_TOTAL_BYTES: u64 = 16 * 1024 * 1024;
    let mut total_bytes = 0u64;
    let mut count = 0usize;
    let mut capped = false;
    let mut seen: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for rel in status
        .converted_modules
        .iter()
        .chain(status.preexisting_modules.iter())
    {
        if !seen.insert(rel.as_str()) || !is_safe_module_path(rel, status.framework == "slint") {
            continue;
        }
        let remaining = MAX_TOTAL_BYTES.saturating_sub(total_bytes);
        if remaining == 0 {
            capped = true;
            break;
        }
        if safety::ensure_no_symlink_components(out_root, Path::new(rel)).is_err() {
            continue;
        }
        let path = out_root.join(rel);
        let Ok(mut file) = safety::open_file_nofollow(&path) else {
            continue;
        };
        let Ok(opened_meta) = file.metadata() else {
            continue;
        };
        if !opened_meta.is_file() || opened_meta.len() > max_file_bytes {
            continue;
        }
        let read_limit = remaining.min(max_file_bytes);
        let mut bytes = Vec::new();
        if std::io::Read::read_to_end(
            &mut std::io::Read::take(&mut file, read_limit + 1),
            &mut bytes,
        )
        .is_err()
        {
            continue;
        }
        if bytes.len() as u64 > read_limit {
            if read_limit == remaining {
                capped = true;
                break;
            }
            continue;
        }
        total_bytes = total_bytes.saturating_add(bytes.len() as u64);
        let content = String::from_utf8_lossy(&bytes);
        for line in content.lines() {
            if line.contains("TODO(rustport): hook") || line.contains("TODO(rustport): cleanup") {
                count += 1;
            }
        }
    }
    (count, capped)
}

impl PortStatus {
    /// Percentage of actionable code/UI files completed (converted + preexisting
    /// out of converted + preexisting + pending + skipped). Returns 100 when
    /// there are no remaining actionable items.
    pub fn percent_done(&self) -> u8 {
        let done = self.converted_modules.len() + self.preexisting_modules.len();
        let remaining = self.pending_files.len() + self.skipped_with_reason.len();
        let total = done + remaining;
        done.saturating_mul(100).checked_div(total).map_or(100, |p| p as u8)
    }

    pub fn to_json(&self) -> String {
        let done = self.converted_modules.len() + self.preexisting_modules.len();
        let total_tracked = done
            + self.pending_files.len()
            + self.skipped_with_reason.len()
            + self.unclassified_files.len();
        let skipped_json = self
            .skipped_with_reason
            .iter()
            .map(|e| {
                format!(
                    "{{\"path\": {}, \"reason\": {}}}",
                    json::escape(&e.path),
                    json::escape(&e.reason)
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            concat!(
                "{{\n",
                "  \"schema_version\": 1,\n",
                "  \"tool\": \"rustport\",\n",
                "  \"output_dir\": {},\n",
                "  \"framework\": {},\n",
                "  \"truncated\": {},\n",
                "  \"counts\": {{\n",
                "    \"converted\": {},\n",
                "    \"preexisting\": {},\n",
                "    \"pending\": {},\n",
                "    \"skipped\": {},\n",
                "    \"unclassified\": {},\n",
                "    \"styles\": {},\n",
                "    \"assets\": {},\n",
                "    \"total_tracked\": {},\n",
                "    \"percent_done\": {}\n",
                "  }},\n",
                "  \"converted_modules\": {},\n",
                "  \"preexisting_modules\": {},\n",
                "  \"pending\": {},\n",
                "  \"unclassified\": {},\n",
                "  \"skipped_with_reason\": [{}],\n",
                "  \"hook_todo_count\": {},\n",
                "{}",
                "  \"warnings\": {},\n",
                "  \"next_batch\": {}\n",
                "}}\n"
            ),
            json::escape(&self.output_dir),
            json::escape(&self.framework),
            self.truncated,
            self.converted_modules.len(),
            self.preexisting_modules.len(),
            self.pending_files.len(),
            self.skipped_with_reason.len(),
            self.unclassified_files.len(),
            self.styles_count,
            self.assets_count,
            total_tracked,
            self.percent_done(),
            json::string_array(&self.converted_modules),
            json::string_array(&self.preexisting_modules),
            json::string_array(&self.pending_files),
            json::string_array(&self.unclassified_files),
            skipped_json,
            self.hook_todo_count,
            if self.slint_callback_todo_count > 0 {
                format!("  \"slint_callback_todo_count\": {},\n", self.slint_callback_todo_count)
            } else {
                String::new()
            },
            json::string_array(&self.warnings),
            json::string_array(&self.next_batch),
        )
    }

    pub fn to_human(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "rustport status -> {} (target: {}, {}% done)\n",
            self.output_dir,
            self.framework,
            self.percent_done()
        ));
        if self.truncated {
            out.push_str("  note: source scan was truncated by safety limits\n");
        }
        out.push_str(&format!(
            "  converted: {} | preexisting: {} | pending: {} | skipped: {} | unclassified: {}\n",
            self.converted_modules.len(),
            self.preexisting_modules.len(),
            self.pending_files.len(),
            self.skipped_with_reason.len(),
            self.unclassified_files.len(),
        ));
        let slint_cb_note = if self.slint_callback_todo_count > 0 {
            format!(" | slint_callback_todos: {}", self.slint_callback_todo_count)
        } else {
            String::new()
        };
        out.push_str(&format!(
            "  styles: {} | assets: {} | hook_todos: {}{}\n",
            self.styles_count, self.assets_count, self.hook_todo_count, slint_cb_note
        ));
        if !self.warnings.is_empty() {
            out.push_str(&format!("  warnings ({}):\n", self.warnings.len()));
            for w in &self.warnings {
                out.push_str(&format!("    - {w}\n"));
            }
        }
        if !self.skipped_with_reason.is_empty() {
            out.push_str(&format!(
                "  skipped with reason ({}):\n",
                self.skipped_with_reason.len()
            ));
            for s in self.skipped_with_reason.iter().take(10) {
                out.push_str(&format!("    - {} ({})\n", s.path, s.reason));
            }
            if self.skipped_with_reason.len() > 10 {
                out.push_str(&format!(
                    "    ... and {} more\n",
                    self.skipped_with_reason.len() - 10
                ));
            }
        }
        if self.next_batch.is_empty() {
            out.push_str("  next batch: none (no pending or skipped files recorded)\n");
        } else {
            out.push_str(&format!(
                "  next batch to port ({} shown):\n",
                self.next_batch.len()
            ));
            for item in &self.next_batch {
                out.push_str(&format!("    - {item}\n"));
            }
            out.push_str(&format!(
                "  hint: run `rustport port --source <DIR> --output {} --framework {} --resume --dry-run`\n",
                self.output_dir, self.framework
            ));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutated_porting_state_json_never_panics_seeded_lcg() {
        let base = r#"{"schema_version":1,"framework":"dioxus","truncated":false,"converted_modules":["src/converted/app.rs"],"preexisting_modules":[],"styles":[{"source":"src/app.css","copied_to":"assets/app.css"}],"assets":[],"warnings":[],"pending":[{"path":"src/index.ts","status":"pending"},{"path":"src/big.tsx","status":"skipped","reason":"exceeds max_bytes"}]}"#;

        // Baseline valid state parses cleanly and round-trips valid JSON.
        let ok = parse_port_status(base, "out", 10).expect("baseline state");
        assert_eq!(ok.framework, "dioxus");
        assert_eq!(ok.converted_modules.len(), 1);
        assert_eq!(ok.pending_files.len(), 1);
        assert_eq!(ok.skipped_with_reason.len(), 1);
        assert!(json::parse(&ok.to_json()).is_ok());

        // Syntactically valid JSON containing hostile semantic payloads must all be rejected.
        for hostile in [
            r#"{"schema_version":2,"framework":"dioxus"}"#,
            r#"{"schema_version":1,"framework":"../bad"}"#,
            r#"{"schema_version":1,"framework":"dioxus","converted_modules":["../escape.rs"]}"#,
            r#"{"schema_version":1,"framework":"dioxus","pending":[{"path":"C:\\Windows","status":"pending"}]}"#,
            r#"{"schema_version":1,"framework":"dioxus","pending":[{"path":"a.ts","status":"unknown"}]}"#,
            r#"{"schema_version":1,"framework":"dioxus","warnings":["ok\u0007bell"]}"#,
        ] {
            assert!(
                parse_port_status(hostile, "out", 5).is_err(),
                "hostile state must be rejected: {hostile}"
            );
        }

        let tokens: &[&str] = &[
            "null",
            "[]",
            "{",
            "}",
            "\"",
            r"\u0000",
            "99999999999999999999",
            "🦀",
        ];
        let mut seed: u64 = 0x57A7_E024_0002;
        let next = |s: &mut u64| -> usize {
            *s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (*s >> 33) as usize
        };

        let base_bytes = base.as_bytes();
        for _ in 0..256 {
            let mut mutated = base_bytes.to_vec();
            let ops = 1 + (next(&mut seed) % 5);
            for _ in 0..ops {
                let kind = next(&mut seed) % 3;
                if kind == 0 && !mutated.is_empty() {
                    let pos = next(&mut seed) % mutated.len();
                    // Full byte range (0..=255) exercises UTF-8 error paths too.
                    mutated[pos] = (next(&mut seed) % 256) as u8;
                } else if kind == 1 && !mutated.is_empty() {
                    let pos = next(&mut seed) % mutated.len();
                    let end = (pos + 1 + (next(&mut seed) % 12)).min(mutated.len());
                    mutated.drain(pos..end);
                } else {
                    let pos = next(&mut seed) % (mutated.len() + 1);
                    let tok = tokens[next(&mut seed) % tokens.len()].as_bytes();
                    mutated.splice(pos..pos, tok.iter().copied());
                }
            }
            if let Ok(s) = std::str::from_utf8(&mutated) {
                if let Ok(status) = parse_port_status(s, "out", 5) {
                    assert!(status.next_batch.len() <= 5);
                    assert!(!status.framework.is_empty());
                    assert!(!status.framework.contains(".."));
                    assert!(!status.framework.contains('/'));
                    assert!(!status.framework.contains('\\'));
                    assert!(!status.framework.chars().any(|c| c.is_control()));
                    for m in status
                        .converted_modules
                        .iter()
                        .chain(status.preexisting_modules.iter())
                    {
                        assert!(!m.contains(".."), "unsafe module: {m}");
                        assert!(!m.contains('\\'), "unsafe module: {m}");
                    }
                    assert!(json::parse(&status.to_json()).is_ok());
                }
            }
        }
    }

    #[test]
    fn parse_resume_state_rejects_cross_framework_module_paths() {
        let egui_with_slint = r#"{"schema_version":1,"framework":"egui","converted_modules":["ui/converted/page.slint"],"preexisting_modules":[],"module_sources":[]}"#;
        assert!(parse_resume_state(egui_with_slint, "egui").is_err());
        let slint_with_rs = r#"{"schema_version":1,"framework":"slint","converted_modules":["src/converted/page.rs"],"preexisting_modules":[],"module_sources":[]}"#;
        assert!(parse_resume_state(slint_with_rs, "slint").is_err());
        let slint_ok = r#"{"schema_version":1,"framework":"slint","converted_modules":["ui/converted/page.slint"],"preexisting_modules":[],"module_sources":[]}"#;
        assert!(parse_resume_state(slint_ok, "slint").is_ok());
    }

}
