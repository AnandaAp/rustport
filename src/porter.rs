//! Agent-safe project scaffolder and porting orchestrator.

use std::fs;
use std::path::{Path, PathBuf};

use crate::frameworks::{FrameworkInfo, HtmlTarget};
use crate::html_convert;
use crate::jsx_convert;
use crate::json;
use crate::safety::{self, SafetyError, SafetyLimits};
use crate::scanner::{self, ProjectScan};

#[derive(Debug, Clone)]
pub struct PortOptions {
    pub source: PathBuf,
    pub output: PathBuf,
    pub copy_assets: bool,
    pub files_only: bool,
    pub limits: SafetyLimits,
}

#[derive(Debug, Clone)]
pub struct PortReport {
    pub dry_run: bool,
    pub files_only: bool,
    pub framework_id: String,
    pub output_dir: PathBuf,
    pub scan: ProjectScan,
    pub written_files: Vec<String>,
    pub skipped_files: Vec<String>,
    /// Source files not converted/copied, with a machine-readable reason.
    /// Additive field in schema_version 1; nothing from the scan is dropped silently.
    pub skipped_with_reason: Vec<(String, String)>,
    /// True when the scan hit --max-files/--max-bytes and the scaffold may be incomplete.
    pub truncated: bool,
    pub converted_html_count: usize,
    pub converted_jsx_count: usize,
    pub copied_assets_count: usize,
}

impl PortReport {
    pub fn to_json(&self) -> String {
        format!(
            concat!(
                "{{\n",
                "  \"schema_version\": 1,\n",
                "  \"dry_run\": {},\n",
                "  \"files_only\": {},\n",
                "  \"framework\": {},\n",
                "  \"output_dir\": {},\n",
                "  \"detected_stacks\": {},\n",
                "  \"converted_html_count\": {},\n",
                "  \"converted_jsx_count\": {},\n",
                "  \"copied_assets_count\": {},\n",
                "  \"truncated\": {},\n",
                "  \"written_files\": {},\n",
                "  \"skipped_files\": {},\n",
                "  \"skipped_with_reason\": [{}]\n",
                "}}"
            ),
            self.dry_run,
            self.files_only,
            json::escape(&self.framework_id),
            json::escape(&self.output_dir.display().to_string()),
            json::string_array(&self.scan.detected_stacks),
            self.converted_html_count,
            self.converted_jsx_count,
            self.copied_assets_count,
            self.truncated,
            json::string_array(&self.written_files),
            json::string_array(&self.skipped_files),
            self.skipped_with_reason
                .iter()
                .map(|(path, reason)| format!(
                    "{{\"path\": {}, \"reason\": {}}}",
                    json::escape(path),
                    json::escape(reason)
                ))
                .collect::<Vec<_>>()
                .join(", "),
        )
    }

    pub fn format_human(&self) -> String {
        let mode = match (self.dry_run, self.files_only) {
            (true, true) => "DRY-RUN files-only (no files written)",
            (true, false) => "DRY-RUN (no files written)",
            (false, true) => "PORTED (files-only .rs)",
            (false, false) => "PORTED",
        };
        let mut out = String::new();
        out.push_str(&format!("Status         : {mode}\n"));
        out.push_str(&format!("Framework      : {}\n", self.framework_id));
        out.push_str(&format!("Source         : {}\n", self.scan.root.display()));
        out.push_str(&format!("Output         : {}\n", self.output_dir.display()));
        out.push_str(&format!("Detected stack : {}\n", self.scan.detected_stacks.join(", ")));
        out.push_str(&format!("HTML converted : {}\n", self.converted_html_count));
        out.push_str(&format!("JSX converted  : {}\n", self.converted_jsx_count));
        out.push_str(&format!("Assets copied  : {}\n", self.copied_assets_count));
        out.push_str(&format!("Planned/written: {} file(s)\n", self.written_files.len()));
        for f in &self.written_files {
            out.push_str(&format!("  + {f}\n"));
        }
        if self.truncated {
            out.push_str("Truncated      : yes (scan hit --max-files/--max-bytes; scaffold may be incomplete)\n");
        }
        if !self.skipped_files.is_empty() {
            out.push_str(&format!("Skipped (exists): {} file(s)\n", self.skipped_files.len()));
            for f in &self.skipped_files {
                out.push_str(&format!("  ~ {f}\n"));
            }
        }
        if !self.skipped_with_reason.is_empty() {
            out.push_str(&format!(
                "Skipped (reason): {} file(s)\n",
                self.skipped_with_reason.len()
            ));
            for (f, reason) in &self.skipped_with_reason {
                out.push_str(&format!("  ! {f} ({reason})\n"));
            }
        }
        out
    }

}

pub fn run_port(opts: &PortOptions, fw: &FrameworkInfo) -> Result<PortReport, SafetyError> {
    let scan = scanner::scan_project(&opts.source, &opts.limits)?;
    let out_root = safety::validate_output_dir(&opts.output, &scan.root)?;

    let mut report = PortReport {
        dry_run: opts.limits.dry_run,
        files_only: opts.files_only,
        framework_id: fw.id.to_string(),
        output_dir: out_root.clone(),
        scan: scan.clone(),
        written_files: Vec::new(),
        skipped_files: Vec::new(),
        skipped_with_reason: Vec::new(),
        truncated: scan.truncated,
        converted_html_count: 0,
        converted_jsx_count: 0,
        copied_assets_count: 0,
    };

    let pkg_name = safety::sanitize_ident(&scan.project_name);
    // Modules actually written (or planned in dry-run) by this run.
    let mut converted_mods: Vec<String> = Vec::new();
    // Converted-module files that already existed and were skipped untouched;
    // never claimed as converted in PORTING_STATE/plan.
    let mut preexisting_mods: Vec<String> = Vec::new();

    // 1. Convert HTML and JSX/TSX files when the target framework uses HTML-like Rust macros.
    if fw.html_target != HtmlTarget::None {
        let mut used_mods: Vec<String> = Vec::new();
        let mut converted_bytes: u64 = 0;
        let convert_list: Vec<(&String, bool)> = scan
            .html_files
            .iter()
            .map(|f| (f, false))
            .chain(scan.jsx_files.iter().map(|f| (f, true)))
            .collect();
        for (rel_html, is_jsx) in convert_list {
            let src_path = scan.root.join(rel_html);
            let meta = match fs::symlink_metadata(&src_path) {
                Ok(m) if !m.file_type().is_symlink() && m.is_file() => m,
                _ => {
                    report
                        .skipped_with_reason
                        .push((rel_html.clone(), "unreadable_or_symlink".to_string()));
                    continue;
                }
            };
            // Cumulative cap across all converted HTML/JSX sources, mirroring asset copying.
            if converted_bytes.saturating_add(meta.len()) > opts.limits.max_bytes {
                report
                    .skipped_with_reason
                    .push((rel_html.clone(), "byte_cap_exceeded".to_string()));
                continue;
            }
            let mut src_file = match safety::open_file_nofollow(&src_path) {
                Ok(f) => f,
                Err(_) => {
                    report
                        .skipped_with_reason
                        .push((rel_html.clone(), "unreadable".to_string()));
                    continue;
                }
            };
            let mut source_bytes = Vec::new();
            if std::io::Read::read_to_end(&mut src_file, &mut source_bytes).is_err() {
                report
                    .skipped_with_reason
                    .push((rel_html.clone(), "unreadable".to_string()));
                continue;
            }
            let source_text = match String::from_utf8(source_bytes) {
                Ok(t) => t,
                Err(_) => {
                    report
                        .skipped_with_reason
                        .push((rel_html.clone(), "invalid_utf8".to_string()));
                    continue;
                }
            };
            let stem = Path::new(rel_html)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "page".to_string());
            let mut mod_name = safety::sanitize_ident(&stem);
            if used_mods.contains(&mod_name) {
                let mut i = 2;
                while used_mods.contains(&format!("{mod_name}_{i}")) {
                    i += 1;
                }
                mod_name = format!("{mod_name}_{i}");
            }
            used_mods.push(mod_name.clone());

            let component_name = to_pascal_case(&mod_name);
            let converted = if is_jsx {
                jsx_convert::convert_jsx(&source_text, fw.html_target, &component_name)
            } else {
                html_convert::convert_html(&source_text, fw.html_target, &component_name)
            };
            let rel_target = if opts.files_only {
                PathBuf::from(format!("{mod_name}.rs"))
            } else {
                PathBuf::from("src/converted").join(format!("{mod_name}.rs"))
            };
            if write_guarded(&out_root, &rel_target, converted.as_bytes(), &opts.limits, &mut report)? {
                if is_jsx {
                    report.converted_jsx_count += 1;
                } else {
                    report.converted_html_count += 1;
                }
                converted_mods.push(mod_name);
            } else {
                preexisting_mods.push(mod_name);
            }
            converted_bytes = converted_bytes.saturating_add(meta.len());
        }

        let all_mods: Vec<&String> = converted_mods.iter().chain(preexisting_mods.iter()).collect();
        if !opts.files_only && !all_mods.is_empty() {
            let mut mod_rs = String::from("// Auto-generated converted HTML/JSX modules.\n");
            for m in &all_mods {
                mod_rs.push_str(&format!("pub mod {m};\n"));
            }
            write_guarded(
                &out_root,
                Path::new("src/converted/mod.rs"),
                mod_rs.as_bytes(),
                &opts.limits,
                &mut report,
            )?;
        }
    }

    if fw.html_target == HtmlTarget::None {
        for rel in scan.html_files.iter().chain(scan.jsx_files.iter()) {
            report
                .skipped_with_reason
                .push((rel.clone(), "framework_no_html_target".to_string()));
        }
    }

    // --files-only stops after writing standalone .rs files (no Cargo.toml, assets, manifest, or plan).
    if opts.files_only {
        for rel in scan.css_files.iter().chain(scan.asset_files.iter()) {
            report
                .skipped_with_reason
                .push((rel.clone(), "files_only_no_assets".to_string()));
        }
        if converted_mods.is_empty() && preexisting_mods.is_empty() {
            let rel_target = PathBuf::from(format!("{pkg_name}.rs"));
            write_guarded(
                &out_root,
                &rel_target,
                fw.main_rs(&scan.project_name, &[]).as_bytes(),
                &opts.limits,
                &mut report,
            )?;
        }
        return Ok(report);
    }

    // 2. Write Cargo.toml and src/main.rs.
    let main_mod_list = if converted_mods.is_empty() && preexisting_mods.is_empty() {
        vec![]
    } else {
        vec!["converted".to_string()]
    };
    write_guarded(
        &out_root,
        Path::new("Cargo.toml"),
        fw.cargo_toml(&pkg_name).as_bytes(),
        &opts.limits,
        &mut report,
    )?;
    write_guarded(
        &out_root,
        Path::new("src/main.rs"),
        fw.main_rs(&scan.project_name, &main_mod_list).as_bytes(),
        &opts.limits,
        &mut report,
    )?;

    // 3. Optionally copy CSS and static assets safely (streaming via fs::copy, zero read on dry-run/skip).
    if opts.copy_assets {
        let mut copy_list = Vec::with_capacity(scan.css_files.len() + scan.asset_files.len());
        copy_list.extend(scan.css_files.iter());
        copy_list.extend(scan.asset_files.iter());
        let mut copied_bytes: u64 = 0;
        for rel in copy_list {
            let src_path = scan.root.join(rel);
            let meta = match fs::symlink_metadata(&src_path) {
                Ok(m) if !m.file_type().is_symlink() && m.is_file() => m,
                _ => {
                    report
                        .skipped_with_reason
                        .push((rel.clone(), "unreadable_or_symlink".to_string()));
                    continue;
                }
            };
            if copied_bytes.saturating_add(meta.len()) > opts.limits.max_bytes {
                report
                    .skipped_with_reason
                    .push((rel.clone(), "byte_cap_exceeded".to_string()));
                continue;
            }
            let rel_target = PathBuf::from("assets").join(rel);
            if copy_asset_guarded(&out_root, &src_path, &rel_target, &opts.limits, &mut report)? {
                copied_bytes = copied_bytes.saturating_add(meta.len());
                report.copied_assets_count += 1;
            }
        }
    }

    if !opts.copy_assets {
        for rel in scan.css_files.iter().chain(scan.asset_files.iter()) {
            report
                .skipped_with_reason
                .push((rel.clone(), "copy_assets_not_requested".to_string()));
        }
    }

    // 4. Write agent-friendly manifest and human migration guide.
    let manifest_json = format!(
        concat!(
            "{{\n",
            "  \"schema_version\": 1,\n",
            "  \"tool\": \"rustport\",\n",
            "  \"source_root\": {},\n",
            "  \"framework\": {},\n",
            "  \"detected_stacks\": {},\n",
            "  \"html_files\": {},\n",
            "  \"jsx_files\": {},\n",
            "  \"css_files\": {},\n",
            "  \"asset_files\": {},\n",
            "  \"code_files_pending_port\": {}\n",
            "}}\n"
        ),
        json::escape(&scan.root.display().to_string()),
        fw.to_json(),
        json::string_array(&scan.detected_stacks),
        json::string_array(&scan.html_files),
        json::string_array(&scan.jsx_files),
        json::string_array(&scan.css_files),
        json::string_array(&scan.asset_files),
        json::string_array(&scan.code_files),
    );
    write_guarded(
        &out_root,
        Path::new("PORTING_MANIFEST.json"),
        manifest_json.as_bytes(),
        &opts.limits,
        &mut report,
    )?;

    // Resume state for agents: converted modules done, code files pending.
    let state_json = build_porting_state(fw, &scan, &converted_mods, &preexisting_mods, &report);
    write_guarded(
        &out_root,
        Path::new("PORTING_STATE.json"),
        state_json.as_bytes(),
        &opts.limits,
        &mut report,
    )?;

    let plan_md = build_porting_plan(&scan, fw, &converted_mods, &preexisting_mods, &report);
    write_guarded(
        &out_root,
        Path::new("PORTING_PLAN.md"),
        plan_md.as_bytes(),
        &opts.limits,
        &mut report,
    )?;

    Ok(report)
}

fn copy_asset_guarded(
    out_root: &Path,
    src_path: &Path,
    rel: &Path,
    limits: &SafetyLimits,
    report: &mut PortReport,
) -> Result<bool, SafetyError> {
    let target = safety::safe_join(out_root, rel)?;
    safety::ensure_no_symlink_components(out_root, rel)?;
    let rel_str = safety::rel_display(rel);

    if limits.dry_run {
        if fs::symlink_metadata(&target).is_ok() && !limits.allow_overwrite {
            report.skipped_files.push(rel_str);
            return Ok(false);
        }
        report.written_files.push(rel_str);
        return Ok(true);
    }

    let mut src_file = safety::open_file_nofollow(src_path)?;
    let rel_parent = rel.parent().unwrap_or_else(|| Path::new(""));
    let canon_parent = safety::create_dir_all_no_symlink(out_root, rel_parent)?;
    let file_name = rel.file_name().ok_or_else(|| {
        SafetyError::new(format!("safety block: target path has no filename ({})", rel.display()))
    })?;
    let safe_target = canon_parent.join(file_name);

    let Some(mut dst_file) = safety::open_write_nofollow(&safe_target, limits.allow_overwrite)?
    else {
        report.skipped_files.push(rel_str);
        return Ok(false);
    };
    std::io::copy(&mut src_file, &mut dst_file).map_err(|e| {
        SafetyError::runtime(format!(
            "cannot copy asset ({} -> {}): {e}",
            src_path.display(),
            safe_target.display()
        ))
    })?;
    report.written_files.push(rel_str);
    Ok(true)
}

fn write_guarded(
    out_root: &Path,
    rel: &Path,
    bytes: &[u8],
    limits: &SafetyLimits,
    report: &mut PortReport,
) -> Result<bool, SafetyError> {
    let target = safety::safe_join(out_root, rel)?;
    safety::ensure_no_symlink_components(out_root, rel)?;
    let rel_str = safety::rel_display(rel);

    if limits.dry_run {
        if fs::symlink_metadata(&target).is_ok() && !limits.allow_overwrite {
            report.skipped_files.push(rel_str);
            return Ok(false);
        }
        report.written_files.push(rel_str);
        return Ok(true);
    }

    let rel_parent = rel.parent().unwrap_or_else(|| Path::new(""));
    let canon_parent = safety::create_dir_all_no_symlink(out_root, rel_parent)?;
    let file_name = rel.file_name().ok_or_else(|| {
        SafetyError::new(format!("safety block: target path has no filename ({})", rel.display()))
    })?;
    let safe_target = canon_parent.join(file_name);

    let Some(mut file) = safety::open_write_nofollow(&safe_target, limits.allow_overwrite)? else {
        report.skipped_files.push(rel_str);
        return Ok(false);
    };
    std::io::Write::write_all(&mut file, bytes).map_err(|e| {
        SafetyError::runtime(format!("cannot write file ({}): {e}", safe_target.display()))
    })?;
    report.written_files.push(rel_str);
    Ok(true)
}

fn to_pascal_case(ident: &str) -> String {
    let mut out = String::new();
    for part in ident.split('_') {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.push_str(chars.as_str());
        }
    }
    if out.is_empty() {
        "Page".to_string()
    } else {
        out
    }
}

fn build_porting_state(
    fw: &FrameworkInfo,
    scan: &ProjectScan,
    converted_mods: &[String],
    preexisting_mods: &[String],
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
            None => format!(
                "{{\"path\": {}, \"status\": \"pending\"}}",
                json::escape(f)
            ),
        })
        .collect();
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
            "  \"pending\": [{}]\n",
            "}}\n"
        ),
        json::escape(fw.id),
        report.truncated,
        json::string_array(&modules),
        json::string_array(&preexisting),
        pending.join(", ")
    )
}

fn build_porting_plan(
    scan: &ProjectScan,
    fw: &FrameworkInfo,
    converted_mods: &[String],
    preexisting_mods: &[String],
    report: &PortReport,
) -> String {
    let mut md = String::new();
    md.push_str(&format!("# Porting Plan: {} -> {}\n\n", scan.project_name, fw.name));
    md.push_str(&format!("- **Source (read-only):** `{}`\n", scan.root.display()));
    md.push_str(&format!("- **Detected stack:** {}\n", scan.detected_stacks.join(", ")));
    md.push_str(&format!("- **Target framework:** **{}** (`{}`) — {}\n", fw.name, fw.id, fw.category));
    md.push_str(&format!("- **Targets:** {}\n\n", fw.targets.join(", ")));

    md.push_str("## Plus\n");
    for p in fw.pros {
        md.push_str(&format!("- {p}\n"));
    }
    md.push_str("\n## Minus\n");
    for c in fw.cons {
        md.push_str(&format!("- {c}\n"));
    }

    md.push_str("\n## Converted HTML/JSX Modules\n");
    if converted_mods.is_empty() {
        md.push_str("- _(none — convert/design UI manually for this framework)_\n");
    } else {
        for m in converted_mods {
            md.push_str(&format!("- `src/converted/{m}.rs`\n"));
        }
    }

    if !preexisting_mods.is_empty() {
        md.push_str("\n## Pre-existing Converted Modules (skipped, not written by rustport)\n");
        for m in preexisting_mods {
            md.push_str(&format!("- `src/converted/{m}.rs`\n"));
        }
    }
    if report.truncated {
        md.push_str("\n> Scan truncated by --max-files/--max-bytes; this scaffold may be incomplete.\n");
    }
    if !report.skipped_with_reason.is_empty() {
        md.push_str("\n## Skipped With Reason\n");
        for (path, reason) in &report.skipped_with_reason {
            md.push_str(&format!("- `{path}` ({reason})\n"));
        }
    }

    md.push_str("\n## Source Files Pending Manual / Agent-Assisted Porting\n");
    if scan.code_files.is_empty() {
        md.push_str("- _(no code files detected)_\n");
    } else {
        for f in scan.code_files.iter().take(100) {
            md.push_str(&format!("- [ ] `{f}`\n"));
        }
        if scan.code_files.len() > 100 {
            md.push_str(&format!("- ... and {} more (see `PORTING_MANIFEST.json`)\n", scan.code_files.len() - 100));
        }
    }

    md.push_str("\n## Next Steps\n");
    md.push_str("1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.\n");
    md.push_str("2. Port state, routing, and API calls into Rust.\n");
    md.push_str("3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.\n");
    md.push_str("4. Run `cargo check` and verify feature parity against the original app.\n");
    md
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frameworks;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("rustport-porter-tests")
            .join(format!("{label}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn converts_idents_to_pascal_case() {
        assert_eq!(to_pascal_case("index"), "Index");
        assert_eq!(to_pascal_case("home_page"), "HomePage");
        assert_eq!(to_pascal_case(""), "Page");
    }

    #[test]
    fn skips_existing_files_without_force_and_enforces_cumulative_max_bytes() {
        let base = test_dir("guards");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&out).unwrap();
        fs::write(src.join("a.css"), "1234567890").unwrap();
        fs::write(src.join("b.css"), "1234567890").unwrap();
        fs::write(out.join("Cargo.toml"), "KEEP_ME").unwrap();

        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out.clone(),
            copy_assets: true,
            files_only: false,
            limits: SafetyLimits {
                max_files: 100,
                max_bytes: 15,
                allow_overwrite: false,
                dry_run: false,
            },
        };
        let report = run_port(&opts, fw).unwrap();
        assert_eq!(fs::read_to_string(out.join("Cargo.toml")).unwrap(), "KEEP_ME");
        assert!(report.skipped_files.iter().any(|f| f == "Cargo.toml"));
        assert!(report.copied_assets_count <= 1);
        assert!(report.to_json().contains("\"schema_version\": 1"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn dry_run_copy_assets_writes_nothing() {
        let base = test_dir("dry_assets");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("style.css"), "body{}").unwrap();

        let fw = frameworks::find("axum").unwrap();
        let opts = PortOptions {
            source: src,
            output: out.clone(),
            copy_assets: true,
            files_only: false,
            limits: SafetyLimits {
                dry_run: true,
                ..SafetyLimits::default()
            },
        };
        let report = run_port(&opts, fw).unwrap();
        assert!(!out.exists());
        assert_eq!(report.copied_assets_count, 1);
        assert!(report.written_files.iter().any(|f| f == "assets/style.css"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn writes_porting_state_and_dry_run_plans_it() {
        let base = test_dir("state");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
        fs::write(src.join("app.js"), "console.log(1);").unwrap();
        let fw = frameworks::find("dioxus").unwrap();

        let dry_opts = PortOptions {
            source: src.clone(),
            output: out.clone(),
            copy_assets: false,
            files_only: false,
            limits: SafetyLimits {
                dry_run: true,
                ..SafetyLimits::default()
            },
        };
        let dry = run_port(&dry_opts, fw).unwrap();
        assert!(dry.written_files.iter().any(|f| f == "PORTING_STATE.json"));
        assert!(!out.exists(), "dry-run must not write state file");

        let opts = PortOptions {
            limits: SafetyLimits::default(),
            ..dry_opts
        };
        run_port(&opts, fw).unwrap();
        let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
        assert!(state.contains("\"schema_version\": 1"), "{state}");
        assert!(state.contains("\"framework\": \"dioxus\""), "{state}");
        assert!(state.contains("src/converted/index.rs"), "{state}");
        assert!(state.contains("{\"path\": \"app.js\", \"status\": \"pending\"}"), "{state}");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn cumulative_conversion_byte_cap_skips_later_files() {
        let base = test_dir("cumulative_cap");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        // Two HTML files of equal size; cap fits only the first.
        let page = "<html><body><h1>0123456789</h1></body></html>";
        fs::write(src.join("a.html"), page).unwrap();
        fs::write(src.join("b.html"), page).unwrap();

        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out.clone(),
            copy_assets: false,
            files_only: false,
            limits: SafetyLimits {
                max_bytes: page.len() as u64,
                ..SafetyLimits::default()
            },
        };
        let report = run_port(&opts, fw).unwrap();
        assert_eq!(report.converted_html_count, 1);
        assert!(out.join("src/converted/a.rs").is_file());
        assert!(!out.join("src/converted/b.rs").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn converted_html_count_skips_existing_files_without_force() {
        let base = test_dir("html_skip_count");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(out.join("src/converted")).unwrap();
        fs::write(src.join("index.html"), "<html><body><h1>Hi</h1></body></html>").unwrap();
        fs::write(out.join("src/converted/index.rs"), "// existing").unwrap();

        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out,
            copy_assets: false,
            files_only: false,
            limits: SafetyLimits::default(),
        };
        let report = run_port(&opts, fw).unwrap();
        assert_eq!(report.converted_html_count, 0);
        assert!(report.skipped_files.iter().any(|f| f == "src/converted/index.rs"));

        let _ = fs::remove_dir_all(&base);
    }
    #[test]
    fn port_json_reports_truncation_and_skipped_reasons() {
        let base = test_dir("honesty");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.html"), "<html><body>A</body></html>").unwrap();
        fs::write(src.join("b.html"), "<html><body>B</body></html>").unwrap();
        fs::write(src.join("c.html"), "<html><body>C</body></html>").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out,
            copy_assets: false,
            files_only: false,
            limits: SafetyLimits {
                max_files: 1,
                ..SafetyLimits::default()
            },
        };
        let report = run_port(&opts, fw).unwrap();
        assert!(report.truncated);
        assert!(report.to_json().contains("\"truncated\": true"), "{}", report.to_json());
        assert!(report.format_human().contains("Truncated"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn invalid_utf8_html_is_accounted_not_dropped() {
        let base = test_dir("invalid_utf8");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("index.html"), b"<html><body>caf\xe9</body></html>").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out.clone(),
            copy_assets: false,
            files_only: false,
            limits: SafetyLimits::default(),
        };
        let report = run_port(&opts, fw).unwrap();
        assert_eq!(report.converted_html_count, 0);
        assert!(
            report
                .skipped_with_reason
                .iter()
                .any(|(p, r)| p == "index.html" && r == "invalid_utf8"),
            "{:?}",
            report.skipped_with_reason
        );
        let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
        assert!(state.contains("\"path\": \"index.html\""), "{state}");
        assert!(state.contains("\"reason\": \"invalid_utf8\""), "{state}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn handwritten_converted_file_not_claimed_as_converted() {
        let base = test_dir("handwritten");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(out.join("src/converted")).unwrap();
        fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
        fs::write(out.join("src/converted/index.rs"), "// handwritten").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out.clone(),
            copy_assets: false,
            files_only: false,
            limits: SafetyLimits::default(),
        };
        run_port(&opts, fw).unwrap();
        assert_eq!(
            fs::read_to_string(out.join("src/converted/index.rs")).unwrap(),
            "// handwritten"
        );
        let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
        assert!(state.contains("\"converted_modules\": []"), "{state}");
        assert!(
            state.contains("\"preexisting_modules\": [\"src/converted/index.rs\"]"),
            "{state}"
        );
        let _ = fs::remove_dir_all(&base);
    }
    #[cfg(unix)]
    #[test]
    fn backslash_filename_reported_faithfully_and_converted() {
        let base = test_dir("backslash");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("back\\slash.html"), "<html><body>Hi</body></html>").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out.clone(),
            copy_assets: false,
            files_only: false,
            limits: SafetyLimits::default(),
        };
        let report = run_port(&opts, fw).unwrap();
        assert_eq!(report.scan.html_files, vec!["back\\slash.html".to_string()]);
        assert_eq!(report.converted_html_count, 1);
        assert!(report.skipped_with_reason.is_empty(), "{:?}", report.skipped_with_reason);
        let _ = fs::remove_dir_all(&base);
    }
}
