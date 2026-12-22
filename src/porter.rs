//! Agent-safe project scaffolder and porting orchestrator.

use std::fs;
use std::path::{Path, PathBuf};

use crate::frameworks::{FrameworkInfo, HtmlTarget};
use crate::html_convert;
use crate::jsx_convert;
use crate::json;
use crate::safety::{self, SafetyError, SafetyLimits};
use crate::scanner::{self, ProjectScan};
use crate::sfc_convert::{self, SfcFormat};

#[derive(Debug, Clone)]
pub struct PortOptions {
    pub source: PathBuf,
    pub output: PathBuf,
    pub copy_assets: bool,
    pub files_only: bool,
    /// Resume from an existing PORTING_STATE.json in the output directory.
    pub resume: bool,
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
    pub converted_sfc_count: usize,
    pub copied_assets_count: usize,
    /// True when --resume found and used an existing PORTING_STATE.json.
    pub resumed: bool,
    /// Modules already converted in a previous run, left untouched.
    pub already_done: usize,
    /// Previously skipped files present in this scan and processed again.
    pub retried: usize,
    /// Modules converted (or planned in dry-run) by this run.
    pub newly_converted: usize,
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
                "  \"converted_sfc_count\": {},\n",
                "  \"copied_assets_count\": {},\n",
                "  \"truncated\": {},\n",
                "  \"resumed\": {},\n",
                "  \"already_done\": {},\n",
                "  \"retried\": {},\n",
                "  \"newly_converted\": {},\n",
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
            self.converted_sfc_count,
            self.copied_assets_count,
            self.truncated,
            self.resumed,
            self.already_done,
            self.retried,
            self.newly_converted,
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
        out.push_str(&format!("SFC converted  : {}\n", self.converted_sfc_count));
        out.push_str(&format!("Assets copied  : {}\n", self.copied_assets_count));
        out.push_str(&format!("Planned/written: {} file(s)\n", self.written_files.len()));
        for f in &self.written_files {
            out.push_str(&format!("  + {f}\n"));
        }
        if self.resumed {
            out.push_str(&format!(
                "Resumed        : yes ({} already done, {} retried, {} newly converted)\n",
                self.already_done, self.retried, self.newly_converted
            ));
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

/// A converted module held in memory until asset copying is done, so its
/// header can honestly name the stylesheets that were actually copied.
struct PlannedModule {
    mod_name: String,
    rel_source: String,
    kind: ConvertKind,
    text: String,
    has_class: bool,
}

/// A module that counts as converted (written/planned this run, or resumed).
struct ModuleInfo {
    mod_name: String,
    rel_source: String,
    has_class: bool,
}

/// One copied stylesheet and the converted modules that reference classes.
#[derive(Debug, Clone)]
struct StyleMapping {
    source: String,
    copied_to: String,
    used_by: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConvertKind {
    Html,
    Jsx,
    Sfc(SfcFormat),
}

pub fn run_port(opts: &PortOptions, fw: &FrameworkInfo) -> Result<PortReport, SafetyError> {
    if opts.resume && opts.files_only {
        return Err(SafetyError::new(
            "safety block: --resume cannot be combined with --files-only (no PORTING_STATE.json is written in files-only mode)",
        ));
    }
    let scan = scanner::scan_project(&opts.source, &opts.limits)?;
    let out_root = safety::validate_output_dir(&opts.output, &scan.root)?;
    // Resume state is parsed and validated before anything is written, so a
    // malformed or hostile state file fails cleanly (exit 2) and is never
    // overwritten by the failed run.
    let resume_state = if opts.resume {
        load_resume_state(&out_root, fw.id)?
    } else {
        None
    };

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
        converted_sfc_count: 0,
        copied_assets_count: 0,
        resumed: false,
        already_done: 0,
        retried: 0,
        newly_converted: 0,
    };

    let pkg_name = safety::sanitize_ident(&scan.project_name);
    // Modules actually written (or planned in dry-run) by this run.
    let mut converted_mods: Vec<String> = Vec::new();
    // Converted-module files that already existed and were skipped untouched;
    // never claimed as converted in PORTING_STATE/plan.
    let mut preexisting_mods: Vec<String> = Vec::new();
    // Source file behind each converted/pre-existing module, persisted in
    // PORTING_STATE.json so resume can match modules to sources exactly.
    let mut module_sources: Vec<(String, String)> = Vec::new();
    let mut planned_modules: Vec<PlannedModule> = Vec::new();
    let mut module_infos: Vec<ModuleInfo> = Vec::new();
    let mut styles: Vec<StyleMapping> = Vec::new();
    if let Some(state) = &resume_state {
        report.resumed = true;
        let actionable: Vec<&String> = scan
            .html_files
            .iter()
            .chain(scan.jsx_files.iter())
            .chain(scan.sfc_files.iter())
            .chain(scan.css_files.iter())
            .chain(scan.asset_files.iter())
            .collect();
        report.retried = state
            .skipped_paths
            .iter()
            .filter(|path| actionable.iter().any(|a| a == path))
            .count();
    }
    // Tool-owned files (manifest/state/plan/mod.rs) may be refreshed on
    // resume; user files (Cargo.toml, main.rs, converted modules) may not.
    let owned_limits = if report.resumed {
        SafetyLimits {
            allow_overwrite: true,
            ..opts.limits.clone()
        }
    } else {
        opts.limits.clone()
    };

    // 1. Convert HTML, JSX/TSX, and SFC files when the target framework uses HTML-like Rust macros.
    if fw.html_target != HtmlTarget::None {
        let mut used_mods: Vec<String> = Vec::new();
        let mut converted_bytes: u64 = 0;
        let convert_list: Vec<(&String, ConvertKind)> = scan
            .html_files
            .iter()
            .map(|f| (f, ConvertKind::Html))
            .chain(scan.jsx_files.iter().map(|f| (f, ConvertKind::Jsx)))
            .chain(scan.sfc_files.iter().map(|f| {
                let format = Path::new(f)
                    .extension()
                    .and_then(|e| SfcFormat::from_extension(&e.to_string_lossy()))
                    .unwrap_or(SfcFormat::Vue);
                (f, ConvertKind::Sfc(format))
            }))
            .collect();
        for (rel_html, kind) in convert_list {
            // Resume: a module converted (or pre-existing) in a previous run
            // whose file is still present is left untouched and does not
            // consume the conversion byte cap.
            if let Some(state) = &resume_state {
                let stem = Path::new(rel_html)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "page".to_string());
                let candidate = peek_mod_name(&safety::sanitize_ident(&stem), &used_mods);
                if let Some(was_converted) = state.done_kind(rel_html, &candidate) {
                    let target = out_root
                        .join("src/converted")
                        .join(format!("{candidate}.rs"));
                    let present = fs::symlink_metadata(&target)
                        .map(|m| m.is_file() && !m.file_type().is_symlink())
                        .unwrap_or(false);
                    if present {
                        used_mods.push(candidate.clone());
                        module_sources.push((
                            format!("src/converted/{candidate}.rs"),
                            rel_html.clone(),
                        ));
                        if was_converted {
                            module_infos.push(ModuleInfo {
                                mod_name: candidate.clone(),
                                rel_source: rel_html.clone(),
                                has_class: read_source_has_class(&scan.root.join(rel_html)),
                            });
                            converted_mods.push(candidate);
                        } else {
                            preexisting_mods.push(candidate);
                        }
                        report.already_done += 1;
                        continue;
                    }
                }
            }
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
            let mod_name = peek_mod_name(&safety::sanitize_ident(&stem), &used_mods);
            used_mods.push(mod_name.clone());

            let component_name = to_pascal_case(&mod_name);
            let converted = match kind {
                ConvertKind::Html => {
                    html_convert::convert_html(&source_text, fw.html_target, &component_name)
                }
                ConvertKind::Jsx => {
                    jsx_convert::convert_jsx(&source_text, fw.html_target, &component_name)
                }
                ConvertKind::Sfc(format) => {
                    sfc_convert::convert_sfc(&source_text, format, fw.html_target, &component_name)
                }
            };
            planned_modules.push(PlannedModule {
                mod_name,
                rel_source: rel_html.clone(),
                kind,
                text: converted,
                has_class: source_has_class(&source_text),
            });
            converted_bytes = converted_bytes.saturating_add(meta.len());
        }

    }

    if fw.html_target == HtmlTarget::None {
        for rel in scan
            .html_files
            .iter()
            .chain(scan.jsx_files.iter())
            .chain(scan.sfc_files.iter())
        {
            report
                .skipped_with_reason
                .push((rel.clone(), "framework_no_html_target".to_string()));
        }
    }

    // --files-only stops after writing standalone .rs files (no Cargo.toml, assets, manifest, or plan).
    if opts.files_only {
        write_planned_modules(
            &out_root,
            planned_modules,
            true,
            &styles,
            &opts.limits,
            &mut report,
            &mut converted_mods,
            &mut preexisting_mods,
            &mut module_sources,
            &mut module_infos,
        )?;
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
    let main_mod_list = if converted_mods.is_empty()
        && preexisting_mods.is_empty()
        && planned_modules.is_empty()
    {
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
        let mut copy_list: Vec<(&String, bool)> =
            Vec::with_capacity(scan.css_files.len() + scan.asset_files.len());
        copy_list.extend(scan.css_files.iter().map(|f| (f, true)));
        copy_list.extend(scan.asset_files.iter().map(|f| (f, false)));
        let mut copied_bytes: u64 = 0;
        for (rel, is_css) in copy_list {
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
            let copied =
                copy_asset_guarded(&out_root, &src_path, &rel_target, &opts.limits, &mut report)?;
            if copied {
                copied_bytes = copied_bytes.saturating_add(meta.len());
                report.copied_assets_count += 1;
            }
            // Record copied (or already-present) stylesheets for the
            // PORTING_STATE styles mapping and module headers.
            if is_css
                && (copied
                    || report
                        .skipped_files
                        .iter()
                        .any(|f| f == &safety::rel_display(&rel_target)))
            {
                styles.push(StyleMapping {
                    source: rel.clone(),
                    copied_to: safety::rel_display(&rel_target),
                    used_by: Vec::new(),
                });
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

    // 4. Write converted modules (headers name copied stylesheets), then
    // resolve which modules use each stylesheet.
    write_planned_modules(
        &out_root,
        planned_modules,
        false,
        &styles,
        &opts.limits,
        &mut report,
        &mut converted_mods,
        &mut preexisting_mods,
        &mut module_sources,
        &mut module_infos,
    )?;
    let all_mods: Vec<&String> = converted_mods.iter().chain(preexisting_mods.iter()).collect();
    if !all_mods.is_empty() {
        let mut mod_rs = String::from("// Auto-generated converted HTML/JSX/SFC modules.\n");
        for m in &all_mods {
            mod_rs.push_str(&format!("pub mod {m};\n"));
        }
        write_guarded(
            &out_root,
            Path::new("src/converted/mod.rs"),
            mod_rs.as_bytes(),
            &owned_limits,
            &mut report,
        )?;
    }
    for style in &mut styles {
        style.used_by = module_infos
            .iter()
            .filter(|info| info.has_class && style_applies(&style.source, &info.rel_source))
            .map(|info| format!("src/converted/{}.rs", info.mod_name))
            .collect();
    }

    // 5. Write agent-friendly manifest and human migration guide.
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
            "  \"sfc_files\": {},\n",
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
        json::string_array(&scan.sfc_files),
        json::string_array(&scan.css_files),
        json::string_array(&scan.asset_files),
        json::string_array(&scan.code_files),
    );
    write_guarded(
        &out_root,
        Path::new("PORTING_MANIFEST.json"),
        manifest_json.as_bytes(),
        &owned_limits,
        &mut report,
    )?;

    // Resume state for agents: converted modules done, code files pending.
    let state_json = build_porting_state(fw, &scan, &converted_mods, &preexisting_mods, &module_sources, &styles, &report);
    write_guarded(
        &out_root,
        Path::new("PORTING_STATE.json"),
        state_json.as_bytes(),
        &owned_limits,
        &mut report,
    )?;

    let plan_md = build_porting_plan(&scan, fw, &converted_mods, &preexisting_mods, &styles, &report);
    write_guarded(
        &out_root,
        Path::new("PORTING_PLAN.md"),
        plan_md.as_bytes(),
        &owned_limits,
        &mut report,
    )?;

    Ok(report)
}

/// Heuristic: source markup references classes via class/className or a
/// framework class directive.
fn source_has_class(source_text: &str) -> bool {
    ["class=", "className", ":class", "class:", "class:list"]
        .iter()
        .any(|needle| source_text.contains(needle))
}

fn read_source_has_class(path: &Path) -> bool {
    let Ok(mut file) = safety::open_file_nofollow(path) else {
        return false;
    };
    let mut bytes = Vec::new();
    if std::io::Read::read_to_end(
        &mut std::io::Read::take(&mut file, 8 * 1024 * 1024),
        &mut bytes,
    )
    .is_err()
    {
        return false;
    }
    source_has_class(&String::from_utf8_lossy(&bytes))
}

fn dir_of(rel: &str) -> &str {
    match rel.rfind('/') {
        Some(idx) => &rel[..idx],
        None => "",
    }
}

/// A stylesheet applies to modules in its own directory tree: a root
/// stylesheet applies everywhere, `src/style.css` applies under `src/`.
fn style_applies(css_source: &str, module_source: &str) -> bool {
    let css_dir = dir_of(css_source);
    if css_dir.is_empty() {
        return true;
    }
    let module_dir = dir_of(module_source);
    module_dir == css_dir || module_dir.starts_with(&format!("{css_dir}/"))
}

#[allow(clippy::too_many_arguments)]
fn write_planned_modules(
    out_root: &Path,
    planned: Vec<PlannedModule>,
    files_only: bool,
    styles: &[StyleMapping],
    limits: &SafetyLimits,
    report: &mut PortReport,
    converted_mods: &mut Vec<String>,
    preexisting_mods: &mut Vec<String>,
    module_sources: &mut Vec<(String, String)>,
    module_infos: &mut Vec<ModuleInfo>,
) -> Result<(), SafetyError> {
    for module in planned {
        let rel_target = if files_only {
            PathBuf::from(format!("{}.rs", module.mod_name))
        } else {
            PathBuf::from("src/converted").join(format!("{}.rs", module.mod_name))
        };
        let mut text = String::new();
        if !files_only {
            for style in styles {
                if style_applies(&style.source, &module.rel_source) {
                    text.push_str(&format!(
                        "// Stylesheet: {} (copied from {})\n",
                        style.copied_to, style.source
                    ));
                }
            }
        }
        text.push_str(&module.text);
        if write_guarded(out_root, &rel_target, text.as_bytes(), limits, report)? {
            match module.kind {
                ConvertKind::Html => report.converted_html_count += 1,
                ConvertKind::Jsx => report.converted_jsx_count += 1,
                ConvertKind::Sfc(_) => report.converted_sfc_count += 1,
            }
            report.newly_converted += 1;
            module_sources.push((
                format!("src/converted/{}.rs", module.mod_name),
                module.rel_source.clone(),
            ));
            module_infos.push(ModuleInfo {
                mod_name: module.mod_name.clone(),
                rel_source: module.rel_source,
                has_class: module.has_class,
            });
            converted_mods.push(module.mod_name);
        } else {
            module_sources.push((
                format!("src/converted/{}.rs", module.mod_name),
                module.rel_source,
            ));
            preexisting_mods.push(module.mod_name);
        }
    }
    Ok(())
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

fn peek_mod_name(base: &str, used_mods: &[String]) -> String {
    if !used_mods.iter().any(|m| m == base) {
        return base.to_string();
    }
    let mut i = 2;
    while used_mods.iter().any(|m| m == &format!("{base}_{i}")) {
        i += 1;
    }
    format!("{base}_{i}")
}

/// Parsed, validated PORTING_STATE.json from a previous run.
struct ResumeState {
    converted_modules: Vec<String>,
    preexisting_modules: Vec<String>,
    module_sources: Vec<(String, String)>,
    skipped_paths: Vec<String>,
}

impl ResumeState {
    /// Some(true) if `source_rel` was converted last run, Some(false) if its
    /// module was pre-existing, None if it was not done. Matches by exact
    /// source via `module_sources` when present; falls back to module name
    /// for state files written before that field existed.
    fn done_kind(&self, source_rel: &str, candidate_mod: &str) -> Option<bool> {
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
fn load_resume_state(out_root: &Path, framework_id: &str) -> Result<Option<ResumeState>, SafetyError> {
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

fn parse_resume_state(text: &str, framework_id: &str) -> Result<ResumeState, SafetyError> {
    let value = JsonParser::parse(text).map_err(|e| state_err(&e))?;
    let obj = match &value {
        Json::Obj(entries) => entries,
        _ => return Err(state_err("top level must be an object")),
    };
    let get = |key: &str| obj.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    match get("schema_version") {
        Some(Json::Num(n)) if *n == 1.0 => {}
        _ => return Err(state_err("schema_version must be 1")),
    }
    match get("framework") {
        Some(Json::Str(fw)) if fw == framework_id => {}
        Some(Json::Str(fw)) => {
            return Err(state_err(&format!(
                "framework '{fw}' does not match requested '{framework_id}'"
            )));
        }
        _ => return Err(state_err("framework is missing")),
    }
    let string_list = |key: &str| -> Result<Vec<String>, SafetyError> {
        match get(key) {
            None => Ok(Vec::new()),
            Some(Json::Arr(items)) => items
                .iter()
                .map(|item| match item {
                    Json::Str(s) => Ok(s.clone()),
                    _ => Err(state_err(&format!("{key} must contain only strings"))),
                })
                .collect(),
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
    let mut module_sources = Vec::new();
    if let Some(Json::Arr(items)) = get("module_sources") {
        for item in items {
            let Json::Obj(entries) = item else {
                return Err(state_err("module_sources entries must be objects"));
            };
            let field = |key: &str| {
                entries.iter().find(|(k, _)| k == key).and_then(|(_, v)| match v {
                    Json::Str(s) => Some(s.clone()),
                    _ => None,
                })
            };
            let (Some(module), Some(source)) = (field("module"), field("source")) else {
                return Err(state_err("module_sources entries need module and source strings"));
            };
            if !is_safe_module_path(&module) || !is_safe_rel_path(&source) {
                return Err(state_err("unsafe path in module_sources"));
            }
            module_sources.push((module, source));
        }
    }
    let mut skipped_paths = Vec::new();
    if let Some(Json::Arr(items)) = get("pending") {
        for item in items {
            let Json::Obj(entries) = item else {
                return Err(state_err("pending entries must be objects"));
            };
            let field = |key: &str| {
                entries.iter().find(|(k, _)| k == key).and_then(|(_, v)| match v {
                    Json::Str(s) => Some(s.clone()),
                    _ => None,
                })
            };
            let Some(path) = field("path") else {
                return Err(state_err("pending entries need a path string"));
            };
            if !is_safe_rel_path(&path) {
                return Err(state_err(&format!("unsafe pending path '{path}'")));
            }
            if field("status").as_deref() == Some("skipped") {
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
}

/// Relative source paths in state: no absolute paths, no `..` segments,
/// no drive prefixes, no NUL. Backslashes are ordinary filename characters
/// on Unix and are left alone.
fn is_safe_rel_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.starts_with('\\') || path.contains('\0') {
        return false;
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return false;
    }
    !path.split('/').any(|seg| seg == ".." || seg.is_empty())
}

/// Minimal JSON value parser for our own state schema (std-only).
#[derive(Debug)]
enum Json {
    Null,
    Bool,
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

struct JsonParser {
    chars: Vec<char>,
    pos: usize,
}

impl JsonParser {
    fn parse(text: &str) -> Result<Json, String> {
        let mut parser = JsonParser {
            chars: text.chars().collect(),
            pos: 0,
        };
        let value = parser.value(0)?;
        parser.skip_ws();
        if parser.pos != parser.chars.len() {
            return Err("trailing data after JSON value".to_string());
        }
        Ok(value)
    }

    fn skip_ws(&mut self) {
        while self.chars.get(self.pos).is_some_and(|c| c.is_whitespace()) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > 64 {
            return Err("JSON nesting too deep".to_string());
        }
        self.skip_ws();
        match self.peek() {
            Some('{') => {
                self.pos += 1;
                let mut entries = Vec::new();
                self.skip_ws();
                if self.peek() == Some('}') {
                    self.pos += 1;
                    return Ok(Json::Obj(entries));
                }
                loop {
                    self.skip_ws();
                    let key = self.string()?;
                    self.skip_ws();
                    if self.peek() != Some(':') {
                        return Err("expected ':' in object".to_string());
                    }
                    self.pos += 1;
                    let val = self.value(depth + 1)?;
                    entries.push((key, val));
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some('}') => {
                            self.pos += 1;
                            return Ok(Json::Obj(entries));
                        }
                        _ => return Err("expected ',' or '}' in object".to_string()),
                    }
                }
            }
            Some('[') => {
                self.pos += 1;
                let mut items = Vec::new();
                self.skip_ws();
                if self.peek() == Some(']') {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some(']') => {
                            self.pos += 1;
                            return Ok(Json::Arr(items));
                        }
                        _ => return Err("expected ',' or ']' in array".to_string()),
                    }
                }
            }
            Some('"') => Ok(Json::Str(self.string()?)),
            Some('t') => self.literal("true", Json::Bool),
            Some('f') => self.literal("false", Json::Bool),
            Some('n') => self.literal("null", Json::Null),
            Some(c) if c == '-' || c.is_ascii_digit() => self.number(),
            _ => Err("unexpected character in JSON".to_string()),
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        for expected in word.chars() {
            if self.peek() != Some(expected) {
                return Err(format!("invalid literal, expected {word}"));
            }
            self.pos += 1;
        }
        Ok(value)
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'))
        {
            self.pos += 1;
        }
        let raw: String = self.chars[start..self.pos].iter().collect();
        raw.parse::<f64>()
            .map(Json::Num)
            .map_err(|_| format!("invalid number '{raw}'"))
    }

    fn string(&mut self) -> Result<String, String> {
        if self.peek() != Some('"') {
            return Err("expected string".to_string());
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err("unterminated string".to_string()),
                Some('"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some('\\') => {
                    self.pos += 1;
                    match self.peek() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some('r') => out.push('\r'),
                        Some('b') => out.push('\u{0008}'),
                        Some('f') => out.push('\u{000c}'),
                        Some('u') => {
                            let hex: String =
                                self.chars.iter().skip(self.pos + 1).take(4).collect();
                            let code = u32::from_str_radix(&hex, 16)
                                .map_err(|_| "invalid \\u escape".to_string())?;
                            self.pos += 4;
                            // Lone surrogates degrade to U+FFFD; our state
                            // paths never contain them.
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                        Some(c) => out.push(c),
                        None => return Err("unterminated escape".to_string()),
                    }
                    self.pos += 1;
                }
                Some(c) => {
                    out.push(c);
                    self.pos += 1;
                }
            }
        }
    }
}

fn build_porting_state(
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
            None => format!(
                "{{\"path\": {}, \"status\": \"pending\"}}",
                json::escape(f)
            ),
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
        pending.join(", ")
    )
}

fn build_porting_plan(
    scan: &ProjectScan,
    fw: &FrameworkInfo,
    converted_mods: &[String],
    preexisting_mods: &[String],
    styles: &[StyleMapping],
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

    md.push_str("\n## Converted HTML/JSX/SFC Modules\n");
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

    if !styles.is_empty() {
        md.push_str("\n## Styles\n");
        md.push_str("Copied stylesheets and the converted modules whose source markup references classes (same directory tree heuristic):\n");
        for style in styles {
            if style.used_by.is_empty() {
                md.push_str(&format!(
                    "- `{}` -> `{}` (no converted module references classes)\n",
                    style.source, style.copied_to
                ));
            } else {
                let users: Vec<String> =
                    style.used_by.iter().map(|m| format!("`{m}`")).collect();
                md.push_str(&format!(
                    "- `{}` -> `{}` (used by: {})\n",
                    style.source,
                    style.copied_to,
                    users.join(", ")
                ));
            }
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
            resume: false,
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
            resume: false,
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
            resume: false,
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
            resume: false,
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
            resume: false,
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
            resume: false,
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
            resume: false,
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
            resume: false,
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
            resume: false,
            limits: SafetyLimits::default(),
        };
        let report = run_port(&opts, fw).unwrap();
        assert_eq!(report.scan.html_files, vec!["back\\slash.html".to_string()]);
        assert_eq!(report.converted_html_count, 1);
        assert!(report.skipped_with_reason.is_empty(), "{:?}", report.skipped_with_reason);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn port_converts_vue_sfc_and_accounts_for_it() {
        let base = test_dir("vue_sfc");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(
            src.join("App.vue"),
            "<script setup>const t = 'x';</script><template><div class=\"app\" v-if=\"ok\"><h1>{{ title }}</h1></div></template>",
        )
        .unwrap();
        fs::write(src.join("Widget.svelte"), "<p on:click={go}>hi</p>").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out.clone(),
            copy_assets: false,
            files_only: false,
            resume: false,
            limits: SafetyLimits::default(),
        };
        let report = run_port(&opts, fw).unwrap();
        assert_eq!(report.scan.sfc_files.len(), 2, "{:?}", report.scan.sfc_files);
        assert_eq!(report.converted_sfc_count, 2);
        assert!(report.to_json().contains("\"converted_sfc_count\": 2"), "{}", report.to_json());
        let app = fs::read_to_string(out.join("src/converted/app.rs")).unwrap();
        assert!(app.contains("v-if"), "{app}");
        assert!(app.contains("rustport-expr: title"), "{app}");
        // Accounting: SFC files are converted, never in skipped_with_reason.
        assert!(
            !report.skipped_with_reason.iter().any(|(p, _)| p.ends_with(".vue") || p.ends_with(".svelte")),
            "{:?}",
            report.skipped_with_reason
        );
        let manifest = fs::read_to_string(out.join("PORTING_MANIFEST.json")).unwrap();
        assert!(manifest.contains("\"sfc_files\""), "{manifest}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn port_sfc_skipped_with_reason_for_non_html_target() {
        let base = test_dir("vue_sfc_axum");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("App.vue"), "<template><p>hi</p></template>").unwrap();
        let fw = frameworks::find("axum").unwrap();
        let opts = PortOptions {
            source: src,
            output: out,
            copy_assets: false,
            files_only: false,
            resume: false,
            limits: SafetyLimits::default(),
        };
        let report = run_port(&opts, fw).unwrap();
        assert_eq!(report.converted_sfc_count, 0);
        assert!(
            report
                .skipped_with_reason
                .iter()
                .any(|(p, r)| p == "App.vue" && r == "framework_no_html_target"),
            "{:?}",
            report.skipped_with_reason
        );
        let _ = fs::remove_dir_all(&base);
    }

    fn resume_opts(src: PathBuf, out: PathBuf, limits: SafetyLimits) -> PortOptions {
        PortOptions {
            source: src,
            output: out,
            copy_assets: false,
            files_only: false,
            resume: true,
            limits,
        }
    }

    #[test]
    fn resume_skips_done_modules_and_reports_counts() {
        let base = test_dir("resume_done");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let first = PortOptions {
            resume: false,
            ..resume_opts(src.clone(), out.clone(), SafetyLimits::default())
        };
        run_port(&first, fw).unwrap();
        // Hand-edit the converted module; resume must not touch it.
        let module = out.join("src/converted/index.rs");
        let edited = format!("{}// hand edit\n", fs::read_to_string(&module).unwrap());
        fs::write(&module, &edited).unwrap();
        // A new source file appears between runs.
        fs::write(src.join("about.html"), "<html><body>About</body></html>").unwrap();

        let report = run_port(
            &resume_opts(src, out.clone(), SafetyLimits::default()),
            fw,
        )
        .unwrap();
        assert!(report.resumed);
        assert_eq!(report.already_done, 1);
        assert_eq!(report.newly_converted, 1);
        assert!(report.to_json().contains("\"resumed\": true"), "{}", report.to_json());
        assert!(report.to_json().contains("\"already_done\": 1"), "{}", report.to_json());
        assert_eq!(fs::read_to_string(&module).unwrap(), edited);
        assert!(out.join("src/converted/about.rs").is_file());
        let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
        assert!(state.contains("src/converted/index.rs"), "{state}");
        assert!(state.contains("src/converted/about.rs"), "{state}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resume_retries_skipped_after_cap_raised() {
        let base = test_dir("resume_retry");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        let page = "<html><body><h1>0123456789</h1></body></html>";
        fs::write(src.join("a.html"), page).unwrap();
        fs::write(src.join("b.html"), page).unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let first = PortOptions {
            resume: false,
            ..resume_opts(
                src.clone(),
                out.clone(),
                SafetyLimits {
                    max_bytes: page.len() as u64 + 1,
                    ..SafetyLimits::default()
                },
            )
        };
        let first_report = run_port(&first, fw).unwrap();
        assert_eq!(first_report.converted_html_count, 1);
        assert!(
            first_report
                .skipped_with_reason
                .iter()
                .any(|(p, r)| p == "b.html" && r == "byte_cap_exceeded"),
            "{:?}",
            first_report.skipped_with_reason
        );

        let report = run_port(
            &resume_opts(src, out.clone(), SafetyLimits::default()),
            fw,
        )
        .unwrap();
        assert!(report.resumed);
        assert_eq!(report.already_done, 1);
        assert_eq!(report.retried, 1);
        assert_eq!(report.newly_converted, 1);
        assert!(out.join("src/converted/b.rs").is_file());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resume_malformed_state_errors_and_leaves_state_untouched() {
        let base = test_dir("resume_malformed");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&out).unwrap();
        fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
        fs::write(out.join("PORTING_STATE.json"), "{not json").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let err = run_port(&resume_opts(src, out.clone(), SafetyLimits::default()), fw)
            .expect_err("malformed state must fail");
        assert_eq!(err.kind, crate::safety::ErrorKind::Safety);
        assert_eq!(
            fs::read_to_string(out.join("PORTING_STATE.json")).unwrap(),
            "{not json"
        );
        assert!(!out.join("Cargo.toml").exists(), "nothing written on state failure");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resume_traversal_state_entries_rejected() {
        let base = test_dir("resume_traversal");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&out).unwrap();
        fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        for state in [
            r#"{"schema_version":1,"framework":"dioxus","converted_modules":["../evil.rs"],"preexisting_modules":[],"pending":[]}"#,
            r#"{"schema_version":1,"framework":"dioxus","converted_modules":[],"preexisting_modules":[],"pending":[{"path":"../../etc/passwd","status":"skipped","reason":"x"}]}"#,
            r#"{"schema_version":1,"framework":"leptos","converted_modules":[],"preexisting_modules":[],"pending":[]}"#,
        ] {
            fs::write(out.join("PORTING_STATE.json"), state).unwrap();
            let err = run_port(
                &resume_opts(src.clone(), out.clone(), SafetyLimits::default()),
                fw,
            )
            .expect_err("hostile state must fail");
            assert_eq!(err.kind, crate::safety::ErrorKind::Safety, "{state}");
            assert_eq!(
                fs::read_to_string(out.join("PORTING_STATE.json")).unwrap(),
                state
            );
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resume_dry_run_plans_without_writing() {
        let base = test_dir("resume_dry");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let first = PortOptions {
            resume: false,
            ..resume_opts(src.clone(), out.clone(), SafetyLimits::default())
        };
        run_port(&first, fw).unwrap();
        let state_before = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
        fs::write(src.join("new.html"), "<html><body>New</body></html>").unwrap();
        let report = run_port(
            &resume_opts(
                src,
                out.clone(),
                SafetyLimits {
                    dry_run: true,
                    ..SafetyLimits::default()
                },
            ),
            fw,
        )
        .unwrap();
        assert!(report.resumed);
        assert_eq!(report.already_done, 1);
        assert_eq!(report.newly_converted, 1);
        assert!(!out.join("src/converted/new.rs").exists());
        assert_eq!(
            fs::read_to_string(out.join("PORTING_STATE.json")).unwrap(),
            state_before
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn css_copied_with_mapping_plan_section_and_module_header() {
        let base = test_dir("css_pipeline");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(src.join("components")).unwrap();
        fs::write(
            src.join("App.vue"),
            "<template><div class=\"app\">hi</div></template>",
        )
        .unwrap();
        fs::write(src.join("plain.html"), "<html><body>plain</body></html>").unwrap();
        fs::write(
            src.join("components/Card.vue"),
            "<template><section class=\"card\">c</section></template>",
        )
        .unwrap();
        fs::write(src.join("style.css"), ".app { color: red; }").unwrap();
        fs::write(src.join("components/card.css"), ".card { color: blue; }").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out.clone(),
            copy_assets: true,
            files_only: false,
            resume: false,
            limits: SafetyLimits::default(),
        };
        let report = run_port(&opts, fw).unwrap();
        assert_eq!(report.copied_assets_count, 2);
        assert!(out.join("assets/style.css").is_file());
        assert!(out.join("assets/components/card.css").is_file());

        let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
        assert!(state.contains("\"styles\""), "{state}");
        assert!(state.contains("\"source\": \"style.css\""), "{state}");
        assert!(state.contains("\"copied_to\": \"assets/style.css\""), "{state}");
        // Root stylesheet used by class-referencing modules only.
        assert!(state.contains("src/converted/app.rs"), "{state}");
        assert!(state.contains("src/converted/card.rs"), "{state}");
        let styles_part = state.split("\"styles\"").nth(1).unwrap();
        assert!(!styles_part.contains("plain.rs"), "{state}");

        let plan = fs::read_to_string(out.join("PORTING_PLAN.md")).unwrap();
        assert!(plan.contains("## Styles"), "{plan}");
        assert!(plan.contains("`style.css` -> `assets/style.css`"), "{plan}");
        assert!(plan.contains("used by:"), "{plan}");

        let app = fs::read_to_string(out.join("src/converted/app.rs")).unwrap();
        assert!(
            app.starts_with("// Stylesheet: assets/style.css (copied from style.css)"),
            "{app}"
        );
        let card = fs::read_to_string(out.join("src/converted/card.rs")).unwrap();
        assert!(card.contains("// Stylesheet: assets/style.css"), "{card}");
        assert!(
            card.contains("// Stylesheet: assets/components/card.css (copied from components/card.css)"),
            "{card}"
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn no_css_project_has_empty_styles_and_no_plan_section() {
        let base = test_dir("no_css");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("index.html"), "<html><body class=\"x\">Hi</body></html>").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out.clone(),
            copy_assets: true,
            files_only: false,
            resume: false,
            limits: SafetyLimits::default(),
        };
        run_port(&opts, fw).unwrap();
        let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
        assert!(state.contains("\"styles\": []"), "{state}");
        let plan = fs::read_to_string(out.join("PORTING_PLAN.md")).unwrap();
        assert!(!plan.contains("## Styles"), "{plan}");
        let module = fs::read_to_string(out.join("src/converted/index.rs")).unwrap();
        assert!(!module.contains("Stylesheet:"), "{module}");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn css_not_copied_still_accounted_and_unmapped() {
        let base = test_dir("css_not_copied");
        let src = base.join("src");
        let out = base.join("out");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("index.html"), "<html><body class=\"x\">Hi</body></html>").unwrap();
        fs::write(src.join("style.css"), ".x {}").unwrap();
        let fw = frameworks::find("dioxus").unwrap();
        let opts = PortOptions {
            source: src,
            output: out.clone(),
            copy_assets: false,
            files_only: false,
            resume: false,
            limits: SafetyLimits::default(),
        };
        let report = run_port(&opts, fw).unwrap();
        assert!(
            report
                .skipped_with_reason
                .iter()
                .any(|(p, r)| p == "style.css" && r == "copy_assets_not_requested"),
            "{:?}",
            report.skipped_with_reason
        );
        let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
        assert!(state.contains("\"styles\": []"), "{state}");
        let module = fs::read_to_string(out.join("src/converted/index.rs")).unwrap();
        assert!(!module.contains("Stylesheet:"), "{module}");
        let _ = fs::remove_dir_all(&base);
    }
}
