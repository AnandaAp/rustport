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
    pub(super) fn done_kind(&self, source_rel: &str, candidate_mod: &str) -> Option<bool> {
        let module_rel = format!("src/converted/{candidate_mod}.rs");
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
    let converted_modules = string_list("converted_modules")?;
    let preexisting_modules = string_list("preexisting_modules")?;
    for module in converted_modules.iter().chain(preexisting_modules.iter()) {
        if !is_safe_module_path(module) {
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
            if !is_safe_module_path(&module) || !is_safe_rel_path(&source) {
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

/// Module paths in state must be exactly `src/converted/<ident>.rs`.
fn is_safe_module_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("src/converted/") else {
        return false;
    };
    let Some(stem) = rest.strip_suffix(".rs") else {
        return false;
    };
    !stem.is_empty()
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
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
    let modules: Vec<String> = converted_mods
        .iter()
        .map(|m| format!("src/converted/{m}.rs"))
        .collect();
    let preexisting: Vec<String> = preexisting_mods
        .iter()
        .map(|m| format!("src/converted/{m}.rs"))
        .collect();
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
