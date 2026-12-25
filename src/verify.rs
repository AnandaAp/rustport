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
//! reads, and bounded limits throughout.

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
const MAX_SOURCE_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SCAN_RS_FILES: usize = 2_000;
const MAX_CONVERTED_DIR_ENTRIES: usize = 10_000;
const PLACEHOLDER_NEEDLE: &str = "{{rustport:";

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
            self.framework, self.output_dir
        ));
        out.push_str(&format!(
            "  expected modules: {} | missing modules: {} | missing assets: {} | orphaned: {} | manifest drift: {} | placeholders: {}\n",
            self.expected_modules_count,
            self.missing_modules_count,
            self.missing_assets_count,
            self.orphaned_modules_count,
            self.manifest_drift_count,
            self.placeholder_total,
        ));
        if !self.missing_modules.is_empty() {
            out.push_str("  missing modules:\n");
            for m in &self.missing_modules {
                out.push_str(&format!("    - {m}\n"));
            }
        }
        if !self.missing_assets.is_empty() {
            out.push_str("  missing assets:\n");
            for a in &self.missing_assets {
                out.push_str(&format!("    - {a}\n"));
            }
        }
        if !self.orphaned_modules.is_empty() {
            out.push_str("  orphaned modules (not in PORTING_STATE.json):\n");
            for o in &self.orphaned_modules {
                out.push_str(&format!("    - {o}\n"));
            }
        }
        if !self.manifest_drift.is_empty() {
            out.push_str("  manifest drift:\n");
            for d in &self.manifest_drift {
                out.push_str(&format!("    - {d}\n"));
            }
        }
        if !self.symlink_violations.is_empty() {
            out.push_str("  symlink/invalid entries:\n");
            for s in &self.symlink_violations {
                out.push_str(&format!("    - {s}\n"));
            }
        }
        if !self.placeholders.is_empty() {
            out.push_str("  remaining {{rustport: ...}} placeholders:\n");
            for hit in &self.placeholders {
                out.push_str(&format!("    - {}:{} -> {}\n", hit.file, hit.line, hit.snippet));
            }
        }
        if self.truncated {
            out.push_str("  note: some finding lists were truncated by --limit.\n");
        }
        out
    }
}

fn read_json_file_nofollow(path: &Path, label: &str) -> Result<String, SafetyError> {
    let meta = fs::symlink_metadata(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            SafetyError::new(format!("no {label} found at '{}'", path.display()))
        } else {
            SafetyError::runtime(format!("cannot inspect {label} ({}): {e}", path.display()))
        }
    })?;
    if meta.file_type().is_symlink() || !meta.is_file() {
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

fn is_safe_rel_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 1024
        && !p.starts_with('/')
        && !p.starts_with('\\')
        && !p.contains('\\')
        && !p.contains(':')
        && !p.chars().any(|c| c.is_control())
        && !p.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..")
}

fn is_safe_module_path(p: &str) -> bool {
    p.starts_with("src/converted/")
        && p.ends_with(".rs")
        && p.len() <= 256
        && is_safe_rel_path(p)
        && p.matches('/').count() == 2
}

fn extract_string_list(obj: &[(String, json::Value)], key: &str, label: &str) -> Result<Vec<String>, SafetyError> {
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

    let converted_modules = extract_string_list(state_obj, "converted_modules", "PORTING_STATE.json")?;
    let preexisting_modules =
        extract_string_list(state_obj, "preexisting_modules", "PORTING_STATE.json")?;
    let mut expected_modules: BTreeSet<String> = BTreeSet::new();
    for m in converted_modules.into_iter().chain(preexisting_modules) {
        if !is_safe_module_path(&m) {
            return Err(SafetyError::new(format!(
                "safety block: unsafe module path '{}' in PORTING_STATE.json",
                sanitize_terminal_echo(&m)
            )));
        }
        expected_modules.insert(m);
    }

    let mut module_sources: Vec<(String, String)> = Vec::new();
    if let Some(json::Value::Array(items)) = get_state("module_sources") {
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
            if !is_safe_module_path(module) || !is_safe_rel_path(source) {
                return Err(SafetyError::new(
                    "safety block: unsafe path in PORTING_STATE.json module_sources",
                ));
            }
            module_sources.push((module.to_string(), source.to_string()));
        }
    }

    let mut expected_assets: BTreeSet<String> = BTreeSet::new();
    if let Some(json::Value::Array(items)) = get_state("assets") {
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

    let mut missing_modules: Vec<String> = Vec::new();
    let mut missing_assets: Vec<String> = Vec::new();
    let mut orphaned_modules: Vec<String> = Vec::new();
    let mut manifest_drift: Vec<String> = Vec::new();
    let mut symlink_violations: Vec<String> = Vec::new();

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
            if meta.file_type().is_symlink() || !meta.is_file() {
                symlink_violations.push("PORTING_MANIFEST.json is a symlink or non-regular file".to_string());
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
                                    manifest_drift.push("PORTING_MANIFEST.json is missing framework.id".to_string());
                                }
                            }

                            // Build inventoried source set from manifest lists
                            let mut manifest_sources: BTreeSet<String> = BTreeSet::new();
                            for key in ["html_files", "jsx_files", "sfc_files", "code_files_pending_port"] {
                                if let Ok(list) = extract_string_list(mobj, key, "PORTING_MANIFEST.json") {
                                    for s in list {
                                        manifest_sources.insert(s);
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
                        } else {
                            manifest_drift.push("PORTING_MANIFEST.json top level is not an object".to_string());
                        }
                    }
                }
            }
        }
    }

    // 3. Verify expected modules and assets exist as plain regular files
    for rel in &expected_modules {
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
                if meta.file_type().is_symlink() || !meta.is_file() {
                    symlink_violations.push(format!("{rel} is a symlink or non-regular file"));
                }
            }
        }
    }

    for rel in &expected_assets {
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
                if meta.file_type().is_symlink() || !meta.is_file() {
                    symlink_violations.push(format!("{rel} is a symlink or non-regular file"));
                }
            }
        }
    }

    // 4. Detect orphaned `.rs` files in `src/converted/`
    let converted_dir = canon.join("src").join("converted");
    match fs::symlink_metadata(&converted_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                symlink_violations.push("src/converted is a symlink or non-directory".to_string());
            } else {
                let mut entries: Vec<String> = Vec::new();
                let rd = fs::read_dir(&converted_dir).map_err(|e| {
                    SafetyError::runtime(format!("cannot read src/converted: {e}"))
                })?;
                for (idx, entry_res) in rd.enumerate() {
                    if idx >= MAX_CONVERTED_DIR_ENTRIES {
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
                    if emeta.file_type().is_symlink() {
                        symlink_violations.push(format!("{rel} is a symlink"));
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

    // 5. Scan `src/` and `src/converted/` for remaining `{{rustport: ...}}` placeholders
    let mut rs_files: Vec<String> = Vec::new();
    let src_dir = canon.join("src");
    if let Ok(meta) = fs::symlink_metadata(&src_dir) {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            symlink_violations.push("src is a symlink or non-directory".to_string());
        } else {
            collect_rs_files(&canon, &src_dir, "src", &mut rs_files, &mut symlink_violations)?;
        }
    }
    rs_files.sort();

    let mut placeholders: Vec<PlaceholderHit> = Vec::new();
    let mut placeholder_total: usize = 0;
    for rel in &rs_files {
        let full = canon.join(rel);
        let Ok(meta) = fs::symlink_metadata(&full) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_SOURCE_FILE_BYTES {
            continue;
        }
        let Ok(mut file) = safety::open_file_nofollow(&full) else {
            continue;
        };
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
            continue;
        }
        let Ok(content) = String::from_utf8(bytes) else {
            continue;
        };
        for (idx, line) in content.lines().enumerate() {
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

    Ok(finalize_report(
        display_dir,
        framework,
        expected_modules.len(),
        missing_modules,
        missing_assets,
        orphaned_modules,
        manifest_drift,
        symlink_violations,
        placeholders,
        placeholder_total,
        limit,
    ))
}

fn collect_rs_files(
    canon: &Path,
    dir: &Path,
    rel_prefix: &str,
    out: &mut Vec<String>,
    symlink_violations: &mut Vec<String>,
) -> Result<(), SafetyError> {
    if out.len() >= MAX_SCAN_RS_FILES {
        return Ok(());
    }
    let rd = fs::read_dir(dir).map_err(|e| {
        SafetyError::runtime(format!("cannot read directory '{rel_prefix}': {e}"))
    })?;
    let mut entries: Vec<_> = rd.collect::<Result<Vec<_>, _>>().map_err(|e| {
        SafetyError::runtime(format!("failed iterating '{rel_prefix}': {e}"))
    })?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        if out.len() >= MAX_SCAN_RS_FILES {
            break;
        }
        let fname = entry.file_name().to_string_lossy().into_owned();
        let rel = format!("{rel_prefix}/{fname}");
        let path = canon.join(&rel);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            symlink_violations.push(format!("{rel} is a symlink"));
            continue;
        }
        if meta.is_dir() {
            // Recurse at most one level deeper (e.g. src/converted)
            if rel.matches('/').count() <= 2 {
                collect_rs_files(canon, &path, &rel, out, symlink_violations)?;
            }
        } else if meta.is_file() && fname.ends_with(".rs") {
            out.push(rel);
        }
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
    limit: usize,
) -> VerifyReport {
    let missing_modules_count = missing_modules.len();
    let missing_assets_count = missing_assets.len();
    let orphaned_modules_count = orphaned_modules.len();
    let manifest_drift_count = manifest_drift.len();
    let symlink_violations_count = symlink_violations.len();

    let truncated = missing_modules_count > limit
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
        missing_modules,
        missing_assets,
        orphaned_modules,
        manifest_drift,
        symlink_violations,
        placeholders,
    }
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
        assert!(report.to_human().contains("DRIFT DETECTED"));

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
        assert!(clean.passed, "expected PASS, got: {}", clean.to_human());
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
            r#"{"schema_version":1,"framework":"dioxus","converted_modules":["../evil.rs"]}"#,
        )
        .unwrap();
        let err = verify_port_output(&base, 10).unwrap_err();
        assert_eq!(err.kind, crate::safety::ErrorKind::Safety);

        let _ = fs::remove_dir_all(&base);
    }
}
