//! Agent-safe project scaffolder and porting orchestrator.

mod assets;
mod backend_routes;
mod gui_hints;
mod manifest;
mod plan;
mod routes;
mod state;
mod tauri_ipc;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{ConversionContext, CustomMappingsApplied, MappingStats, UnmappedComponentCount};
use crate::frameworks::{FrameworkInfo, HtmlTarget};
use crate::html_convert;
use crate::json;
use crate::jsx_convert;
use crate::safety::{self, SafetyError, SafetyLimits};
use crate::scanner::{self, ProjectScan};
use crate::sfc_convert::{self, SfcFormat};

use assets::{
    copy_asset_guarded, extract_asset_refs, is_tailwind_css, read_source_has_class,
    read_text_capped, select_wired_stylesheets, source_has_class, style_applies, CopyOutcome,
};
use manifest::build_porting_manifest;
use plan::build_porting_plan;
use state::{build_porting_state, load_resume_state};
pub use state::{
    read_port_status, PortStatus, SkippedEntry, DEFAULT_STATUS_BATCH_LIMIT,
    MAX_STATUS_BATCH_LIMIT,
};

#[derive(Debug, Clone)]
pub struct PortOptions {
    pub source: PathBuf,
    pub output: PathBuf,
    pub copy_assets: bool,
    pub files_only: bool,
    /// Resume from an existing PORTING_STATE.json in the output directory.
    pub resume: bool,
    /// Config exclude patterns (already applied by the scan).
    pub exclude: Vec<String>,
    /// Config warnings to surface in the report/state.
    pub warnings: Vec<String>,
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
    /// Config warnings (unknown keys/sections).
    pub warnings: Vec<String>,
    /// Copied assets with the modules/files that reference them.
    pub assets: Vec<AssetMapping>,
    /// Multi-crate workspace member mappings when `--workspace` / `mode = "multi"` is active.
    pub workspace_crates: Vec<WorkspaceCrateMapping>,
    /// Flat aggregate counts of custom `[mappings.*]` rule applications (omitted from JSON when 0).
    pub custom_mappings_applied: CustomMappingsApplied,
    /// Top-15 unrecognized PascalCase component tags observed during this run (omitted when empty).
    pub unmapped_components: Vec<UnmappedComponentCount>,
}

/// One scaffolded Cargo workspace member crate under `crates/<crate_name>/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceCrateMapping {
    pub rel_path: String,
    pub package_name: Option<String>,
    pub crate_name: String,
    pub crate_dir: String,
    pub role: String,
    pub framework: Option<String>,
    pub sibling_deps: Vec<String>,
}

/// One copied asset: source-relative path, generated target under
/// `assets/`, and who references it (converted module paths and/or
/// source stylesheet paths).
#[derive(Debug, Clone)]
pub struct AssetMapping {
    pub source: String,
    pub copied_to: String,
    pub referenced_by: Vec<String>,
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
                "  \"skipped_with_reason\": [{}],\n",
                "  \"excluded_files\": {},\n",
                "  \"warnings\": {},\n",
                "  \"assets\": [{}]{}{}{}\n",
                "}}"
            ),
            self.dry_run,
            self.files_only,
            json::escape(&self.framework_id),
            json::escape(&crate::paths::normalize_display(
                &self.output_dir.display().to_string(),
            )),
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
            json::string_array(&self.scan.excluded_files),
            json::string_array(&self.warnings),
            self.assets
                .iter()
                .map(|a| format!(
                    "{{\"source\": {}, \"copied_to\": {}, \"referenced_by\": {}}}",
                    json::escape(&a.source),
                    json::escape(&a.copied_to),
                    json::string_array(&a.referenced_by)
                ))
                .collect::<Vec<_>>()
                .join(", "),
            if self.workspace_crates.is_empty() {
                String::new()
            } else {
                let items: Vec<String> = self
                    .workspace_crates
                    .iter()
                    .map(|wc| {
                        let pkg = match &wc.package_name {
                            Some(n) => json::escape(n),
                            None => "null".to_string(),
                        };
                        let fw = match &wc.framework {
                            Some(f) => json::escape(f),
                            None => "null".to_string(),
                        };
                        format!(
                            "{{\"rel_path\": {}, \"package_name\": {}, \"crate_name\": {}, \"crate_dir\": {}, \"role\": {}, \"framework\": {}, \"sibling_deps\": {}}}",
                            json::escape(&wc.rel_path),
                            pkg,
                            json::escape(&wc.crate_name),
                            json::escape(&wc.crate_dir),
                            json::escape(&wc.role),
                            fw,
                            json::string_array(&wc.sibling_deps),
                        )
                    })
                    .collect();
                format!(",\n  \"workspace_crates\": [{}]", items.join(", "))
            },
            if self.custom_mappings_applied.is_empty() {
                String::new()
            } else {
                format!(
                    ",\n  \"custom_mappings_applied\": {{\"components\": {}, \"attributes\": {}, \"gui_tags\": {}, \"total\": {}}}",
                    self.custom_mappings_applied.components,
                    self.custom_mappings_applied.attributes,
                    self.custom_mappings_applied.gui_tags,
                    self.custom_mappings_applied.total(),
                )
            },
            if self.unmapped_components.is_empty() {
                String::new()
            } else {
                let items: Vec<String> = self
                    .unmapped_components
                    .iter()
                    .map(|u| format!("{{\"tag\": {}, \"count\": {}}}", json::escape(&u.tag), u.count))
                    .collect();
                format!(",\n  \"unmapped_components\": [{}]", items.join(", "))
            },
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
        out.push_str(&format!(
            "Detected stack : {}\n",
            self.scan.detected_stacks.join(", ")
        ));
        out.push_str(&format!("HTML converted : {}\n", self.converted_html_count));
        out.push_str(&format!("JSX converted  : {}\n", self.converted_jsx_count));
        out.push_str(&format!("SFC converted  : {}\n", self.converted_sfc_count));
        out.push_str(&format!("Assets copied  : {}\n", self.copied_assets_count));
        out.push_str(&format!(
            "Planned/written: {} file(s)\n",
            self.written_files.len()
        ));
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
            out.push_str(&format!(
                "Skipped (exists): {} file(s)\n",
                self.skipped_files.len()
            ));
            for f in &self.skipped_files {
                out.push_str(&format!("  ~ {f}\n"));
            }
        }
        for w in &self.warnings {
            out.push_str(&format!("Warning        : {w}\n"));
        }
        if !self.scan.excluded_files.is_empty() {
            out.push_str(&format!(
                "Excluded       : {} file(s) by config\n",
                self.scan.excluded_files.len()
            ));
            for f in &self.scan.excluded_files {
                out.push_str(&format!("  - {f} (excluded_by_config)\n"));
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
        if self.dry_run {
            let mut tree_items: Vec<(&str, &str, Option<&str>)> = Vec::new();
            for f in &self.written_files {
                tree_items.push((f.as_str(), "+", None));
            }
            for f in &self.skipped_files {
                tree_items.push((f.as_str(), "~", Some("exists")));
            }
            for (f, reason) in &self.skipped_with_reason {
                tree_items.push((f.as_str(), "!", Some(reason.as_str())));
            }
            if !tree_items.is_empty() {
                out.push_str("Dry-run tree:\n");
                out.push_str(&crate::ui::render_grouped_tree(
                    &tree_items,
                    40,
                    crate::ui::Style::plain(),
                ));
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
    /// (original reference string, source-relative asset path) pairs
    /// found in the source markup, for asset copying + rewriting.
    asset_refs: Vec<(String, String)>,
}

/// A module that counts as converted (written/planned this run, or resumed).
struct ModuleInfo {
    mod_name: String,
    rel_source: String,
    has_class: bool,
}

/// One copied stylesheet and the converted modules that reference classes.
#[derive(Debug, Clone)]
pub(crate) struct StyleMapping {
    pub(crate) source: String,
    pub(crate) copied_to: String,
    pub(crate) used_by: Vec<String>,
    pub(crate) is_tailwind: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConvertKind {
    Html,
    Jsx,
    Sfc(SfcFormat),
}

/// Maximum number of `--only` / `--file` filter patterns accepted in one run.
pub const MAX_ONLY_PATTERNS: usize = 64;

fn normalize_only_patterns(raw: &[String]) -> Result<Vec<String>, SafetyError> {
    if raw.len() > MAX_ONLY_PATTERNS {
        return Err(SafetyError::new(format!(
            "safety block: too many --only/--file patterns ({} > {MAX_ONLY_PATTERNS})",
            raw.len()
        )));
    }
    let mut out = Vec::with_capacity(raw.len());
    for pat in raw {
        let trimmed = pat.trim();
        let norm = trimmed
            .replace('\\', "/")
            .trim_start_matches("./")
            .to_string();
        if norm.is_empty() {
            return Err(SafetyError::new(
                "usage error: --only/--file pattern must not be empty",
            ));
        }
        crate::config::validate_exclude_pattern(&norm).map_err(|msg| {
            SafetyError::new(format!("safety block: invalid --only/--file pattern ({msg})"))
        })?;
        out.push(norm);
    }
    Ok(out)
}

fn matches_only_filter(rel: &str, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return true;
    }
    let rel_norm = rel.replace('\\', "/");
    let base = rel_norm.rsplit('/').next().unwrap_or(&rel_norm);
    patterns.iter().any(|pat| {
        if pat == &rel_norm {
            return true;
        }
        if !pat.contains('/') {
            crate::config::glob_match(pat, base) || crate::config::glob_match(pat, &rel_norm)
        } else {
            crate::config::glob_match(pat, &rel_norm)
        }
    })
}

pub fn run_port(opts: &PortOptions, fw: &FrameworkInfo) -> Result<PortReport, SafetyError> {
    run_port_with_only(opts, fw, &[])
}

/// Port a project while restricting UI conversion to files matching `only`
/// (globs or exact relative paths). Non-matching UI files are recorded in
/// `skipped_with_reason` with `"filtered_by_only"` rather than dropped silently.
pub fn run_port_with_only(
    opts: &PortOptions,
    fw: &FrameworkInfo,
    only: &[String],
) -> Result<PortReport, SafetyError> {
    run_port_with_config(opts, fw, only, &crate::config::Config::default(), None, false)
}

/// Port a project honoring `rustport.toml` v2 settings (target-crate `edition`,
/// `[workspace]` mode, `[workspace.members.*]` overrides), explicit CLI/MCP
/// `workspace_cli` (`Some(true)` for `--workspace`, `Some(false)` for `--no-workspace`),
/// and `cli_framework_explicit` (`CLI --framework > [workspace.members.*] > defaults`).
pub fn run_port_with_config(
    opts: &PortOptions,
    fw: &FrameworkInfo,
    only: &[String],
    cfg: &crate::config::Config,
    workspace_cli: Option<bool>,
    cli_framework_explicit: bool,
) -> Result<PortReport, SafetyError> {
    if opts.resume && opts.files_only {
        return Err(SafetyError::new(
            "safety block: --resume cannot be combined with --files-only (no PORTING_STATE.json is written in files-only mode)",
        ));
    }
    opts.limits.validate()?;
    let only_patterns = normalize_only_patterns(only)?;
    let scan = scanner::scan_project_with_config(
        &opts.source,
        &opts.limits,
        &opts.exclude,
        &opts.warnings,
    )?;
    let out_root = safety::validate_output_dir(&opts.output, &scan.root)?;
    // Resume state is parsed and validated before anything is written, so a
    // malformed or hostile state file fails cleanly (exit 2) and is never
    // overwritten by the failed run.
    let resume_state = if opts.resume {
        load_resume_state(&out_root, fw.id)?
    } else {
        None
    };
    let persisted_manifest_meta = if opts.resume && resume_state.is_some() {
        manifest::load_manifest_resume_meta(&out_root)?
    } else {
        manifest::ManifestResumeMeta::default()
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
        warnings: opts.warnings.clone(),
        assets: Vec::new(),
        workspace_crates: Vec::new(),
        custom_mappings_applied: CustomMappingsApplied::default(),
        unmapped_components: Vec::new(),
    };
    for excluded in &scan.excluded_files {
        report
            .skipped_with_reason
            .push((excluded.clone(), "excluded_by_config".to_string()));
    }

    let ws_mode = cfg.effective_workspace_mode(workspace_cli);
    if ws_mode == crate::config::WorkspaceMode::Multi {
        if opts.files_only {
            return Err(SafetyError::new(
                "safety block: --workspace cannot be combined with --files-only",
            ));
        }
        if let Some(ws) = scan.workspace.clone() {
            if !ws.members.is_empty() {
                return run_port_workspace(
                    opts,
                    fw,
                    cfg,
                    &scan,
                    &out_root,
                    &ws,
                    report,
                    cli_framework_explicit,
                );
            }
        }
        report.warnings.push(
            "workspace mode requested, but no monorepo workspace manifest (package.json workspaces or pnpm-workspace.yaml) with members was detected; falling back to single-crate scaffold."
                .to_string(),
        );
    }
    // One cumulative byte budget across converted sources and copied
    // assets, matching the documented --max-bytes contract.
    let mut byte_budget_used: u64 = 0;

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
    let mut mapping_stats = MappingStats::default();
    let mut module_infos: Vec<ModuleInfo> = Vec::new();
    let mut styles: Vec<StyleMapping> = Vec::new();
    if let Some(state) = &resume_state {
        report.resumed = true;
        if let (Some(persisted), Some(expected)) = (
            persisted_manifest_meta.target_crate_version.as_deref(),
            fw.target_crate_version(),
        ) {
            if persisted != expected {
                report.warnings.push(format!(
                    "PORTING_MANIFEST.json recorded target_crate_version '{persisted}' for '{}', which differs from current pin '{expected}'",
                    fw.id
                ));
            }
        }
        let current_mappings_fp = cfg.mappings.fingerprint();
        if persisted_manifest_meta.mappings_fingerprint != current_mappings_fp {
            let old_fp = persisted_manifest_meta
                .mappings_fingerprint
                .as_deref()
                .unwrap_or("none");
            let new_fp = current_mappings_fp.as_deref().unwrap_or("none");
            report.warnings.push(format!(
                "PORTING_MANIFEST.json recorded mappings_fingerprint '{old_fp}', which differs from current [mappings.*] rules '{new_fp}'; previously converted modules were preserved (pass --force to regenerate)"
            ));
        }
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

    let native_gui_target = crate::gui_emit::NativeGuiTarget::from_framework_id(fw.id);
    let is_slint = native_gui_target == Some(crate::gui_emit::NativeGuiTarget::Slint);
    let mut slint_interfaces: Vec<crate::gui_emit::SlintComponentInterface> = Vec::new();
    let mut lowering_losses = crate::tailwind::LoweringLossCollector::new();
    let custom_tokens = if native_gui_target.is_some() {
        let mut config_candidates: Vec<String> = Vec::new();
        config_candidates.extend(scan.code_files.iter().cloned());
        config_candidates.extend(scan.other_files.iter().cloned());
        crate::tailwind::extract_project_custom_tokens(
            &scan.root,
            &scan.css_files,
            &config_candidates,
        )
    } else {
        crate::tailwind::CustomTokenMap::default()
    };

    // 1. Convert HTML, JSX/TSX, and SFC files for web macro targets or native GUI (`egui`/`iced`) targets.
    if fw.html_target != HtmlTarget::None || native_gui_target.is_some() {
        let mut used_mods: Vec<String> = Vec::new();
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
                if let Some(was_converted) = state.done_kind(rel_html, &candidate, is_slint) {
                    let mod_rel = converted_module_rel(&candidate, is_slint);
                    let present = is_safe_regular_target(&out_root, &mod_rel);
                    if present {
                        used_mods.push(candidate.clone());
                        module_sources.push((mod_rel, rel_html.clone()));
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
            if !only_patterns.is_empty() && !matches_only_filter(rel_html, &only_patterns) {
                report
                    .skipped_with_reason
                    .push((rel_html.clone(), "filtered_by_only".to_string()));
                continue;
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
            if byte_budget_used.saturating_add(meta.len()) > opts.limits.max_bytes {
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
            let remaining = opts.limits.max_bytes.saturating_sub(byte_budget_used);
            if std::io::Read::read_to_end(
                &mut std::io::Read::take(&mut src_file, remaining.saturating_add(1)),
                &mut source_bytes,
            )
            .is_err()
            {
                report
                    .skipped_with_reason
                    .push((rel_html.clone(), "unreadable".to_string()));
                continue;
            }
            if source_bytes.len() as u64 > remaining {
                // File grew past the cap after the metadata check.
                report
                    .skipped_with_reason
                    .push((rel_html.clone(), "byte_cap_exceeded".to_string()));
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

            let component_name = if is_slint {
                mod_name.clone()
            } else {
                to_pascal_case(&mod_name)
            };
            let mut conv_ctx = ConversionContext {
                rules: &cfg.mappings,
                stats: Some(&mut mapping_stats),
            };
            let converted = if let Some(gui_target) = native_gui_target {
                let doc = match kind {
                    ConvertKind::Html => crate::gui_ir::lower_html_with_context(
                        &source_text,
                        rel_html,
                        &component_name,
                        &custom_tokens,
                        Some(&mut conv_ctx),
                    ),
                    ConvertKind::Jsx => crate::gui_ir::lower_jsx_with_context(
                        &source_text,
                        rel_html,
                        &component_name,
                        &custom_tokens,
                        Some(&mut conv_ctx),
                    ),
                    ConvertKind::Sfc(format) => crate::gui_ir::lower_sfc_with_context(
                        &source_text,
                        format,
                        rel_html,
                        &component_name,
                        &custom_tokens,
                        Some(&mut conv_ctx),
                    ),
                };
                lowering_losses.merge(&doc.losses);
                if gui_target == crate::gui_emit::NativeGuiTarget::Slint {
                    let mut slint_out = crate::gui_emit::emit_slint_with_interface(&doc);
                    slint_out.interface.mod_name = mod_name.clone();
                    slint_interfaces.push(slint_out.interface);
                    slint_out.slint_source
                } else {
                    crate::gui_emit::emit_gui_module(&doc, gui_target)
                }
            } else {
                match kind {
                    ConvertKind::Html => html_convert::convert_html_with_context(
                        &source_text,
                        fw.html_target,
                        &component_name,
                        Some(&mut conv_ctx),
                    ),
                    ConvertKind::Jsx => jsx_convert::convert_jsx_with_context(
                        &source_text,
                        fw.html_target,
                        &component_name,
                        Some(&mut conv_ctx),
                    ),
                    ConvertKind::Sfc(format) => sfc_convert::convert_sfc_with_context(
                        &source_text,
                        format,
                        fw.html_target,
                        &component_name,
                        Some(&mut conv_ctx),
                    ),
                }
            };
            let asset_refs = extract_asset_refs(&source_text, rel_html, &scan);
            planned_modules.push(PlannedModule {
                mod_name,
                rel_source: rel_html.clone(),
                kind,
                text: converted,
                has_class: source_has_class(&source_text),
                asset_refs,
            });
            byte_budget_used = byte_budget_used.saturating_add(meta.len());
        }
    }

    if !cfg.mappings.is_empty() && (!report.resumed || !planned_modules.is_empty()) {
        for warn in mapping_stats.zero_hit_warnings(&cfg.mappings) {
            report.warnings.push(warn);
        }
    }
    report.custom_mappings_applied = mapping_stats.applied.clone();
    report.unmapped_components = mapping_stats.top_unmapped();

    if fw.html_target == HtmlTarget::None && native_gui_target.is_none() {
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

    // --files-only stops after writing standalone module files (no Cargo.toml, assets, manifest, or plan).
    if opts.files_only {
        write_planned_modules(
            &out_root,
            planned_modules,
            true,
            is_slint,
            &styles,
            &[],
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

    // Cargo.toml, src/main.rs, and index.html are written after asset/route extraction so router deps and stylesheets stay in sync.

    // 3. Asset pipeline: copy CSS + static assets (referenced ones and
    // unreferenced public assets alike) under assets/ with relative
    // structure preserved, portable sanitized names, and
    // case-insensitive collision deduplication. References from
    // converted modules and stylesheets are recorded for
    // PORTING_STATE and rewritten in generated code where the
    // reference is a simple string match.
    let mut asset_rewrites: Vec<(String, String)> = Vec::new();
    if opts.copy_assets {
        let mut referenced_by: Vec<(String, Vec<String>)> = Vec::new();
        let mut note_ref = |asset: &str, referrer: String| {
            if let Some((_, list)) = referenced_by.iter_mut().find(|(a, _)| a == asset) {
                if !list.contains(&referrer) {
                    list.push(referrer);
                }
            } else {
                referenced_by.push((asset.to_string(), vec![referrer]));
            }
        };
        for module in &planned_modules {
            for (_, asset) in &module.asset_refs {
                note_ref(asset, converted_module_rel(&module.mod_name, is_slint));
            }
        }
        let mut tailwind_css_files: Vec<String> = Vec::new();
        for css_rel in &scan.css_files {
            if let Some(text) = read_text_capped(&scan.root.join(css_rel), 1024 * 1024) {
                if is_tailwind_css(&text) {
                    tailwind_css_files.push(css_rel.clone());
                }
                for (_, asset) in extract_asset_refs(&text, css_rel, &scan) {
                    note_ref(&asset, css_rel.clone());
                }
            }
        }
        let mut copy_sources: Vec<String> = Vec::new();
        for rel in scan.css_files.iter().chain(scan.asset_files.iter()) {
            if !copy_sources.contains(rel) {
                copy_sources.push(rel.clone());
            }
        }
        for (asset, _) in &referenced_by {
            if !copy_sources.contains(asset) {
                copy_sources.push(asset.clone());
            }
        }
        copy_sources.sort();
        let targets: Vec<String> = copy_sources
            .iter()
            .map(|rel| format!("assets/{}", crate::paths::sanitize_rel_path(rel)))
            .collect();
        let targets = crate::paths::dedupe_case_insensitive(&targets);
        for (rel, target) in copy_sources.iter().zip(targets.iter()) {
            let is_css = scan.css_files.contains(rel);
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
            if byte_budget_used.saturating_add(meta.len()) > opts.limits.max_bytes {
                report
                    .skipped_with_reason
                    .push((rel.clone(), "byte_cap_exceeded".to_string()));
                continue;
            }
            let rel_target = PathBuf::from(target);
            let remaining = opts.limits.max_bytes.saturating_sub(byte_budget_used);
            let outcome = copy_asset_guarded(
                &out_root,
                &src_path,
                &rel_target,
                remaining,
                &opts.limits,
                &mut report,
            )?;
            match outcome {
                CopyOutcome::Copied(bytes) => {
                    byte_budget_used = byte_budget_used.saturating_add(bytes);
                    report.copied_assets_count += 1;
                }
                CopyOutcome::AlreadyExists => {}
                CopyOutcome::ByteCapExceeded => {
                    report
                        .skipped_with_reason
                        .push((rel.clone(), "byte_cap_exceeded".to_string()));
                    continue;
                }
            }
            let referrers = referenced_by
                .iter()
                .find(|(a, _)| a == rel)
                .map(|(_, list)| list.clone())
                .unwrap_or_default();
            report.assets.push(AssetMapping {
                source: rel.clone(),
                copied_to: target.clone(),
                referenced_by: referrers,
            });
            if is_css {
                styles.push(StyleMapping {
                    source: rel.clone(),
                    copied_to: target.clone(),
                    used_by: Vec::new(),
                    is_tailwind: tailwind_css_files.contains(rel),
                });
            }
        }
        for module in &planned_modules {
            for (original, asset) in &module.asset_refs {
                if let Some(mapping) = report.assets.iter().find(|a| &a.source == asset) {
                    let pair = (original.clone(), mapping.copied_to.clone());
                    if !asset_rewrites.contains(&pair) {
                        asset_rewrites.push(pair);
                    }
                }
            }
        }
        asset_rewrites.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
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
    let before_planned_written = report.written_files.len();
    write_planned_modules(
        &out_root,
        planned_modules,
        false,
        is_slint,
        &styles,
        &asset_rewrites,
        &opts.limits,
        &mut report,
        &mut converted_mods,
        &mut preexisting_mods,
        &mut module_sources,
        &mut module_infos,
    )?;
    let slint_modules_written = is_slint && report.written_files.len() > before_planned_written;
    let conv_prefix = if is_slint { "ui/converted/" } else { "src/converted/" };
    for asset in &mut report.assets {
        asset.referenced_by.retain(|referrer| {
            !referrer.starts_with(conv_prefix)
                || converted_mods
                    .iter()
                    .any(|m| referrer == &converted_module_rel(m, is_slint))
        });
    }
    let all_mods: Vec<&String> = converted_mods.iter().chain(preexisting_mods.iter()).collect();
    if !is_slint && !all_mods.is_empty() {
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
            .map(|info| converted_module_rel(&info.mod_name, is_slint))
            .collect();
    }

    let page_routes = routes::extract_page_routes(&scan, &module_sources);
    let backend_routes = if fw.id == "axum" {
        let remaining = opts.limits.max_bytes.saturating_sub(byte_budget_used);
        let (extracted, used) = backend_routes::extract_backend_routes(&scan, remaining, |rel| {
            matches_only_filter(rel, &only_patterns)
        });
        byte_budget_used = byte_budget_used.saturating_add(used);
        extracted
    } else {
        Vec::new()
    };
    let router_stub = if fw.id == "axum" {
        backend_routes::render_axum_router_stub(&backend_routes)
    } else {
        routes::render_router_stub(fw.id, &page_routes)
    };
    let routes_written = if let Some(ref stub) = router_stub {
        let before_created = report.written_files.len();
        write_guarded(
            &out_root,
            Path::new("src/routes.rs"),
            stub.as_bytes(),
            &opts.limits,
            &mut report,
        )?;
        report.written_files.len() > before_created
    } else {
        false
    };

    let tauri_commands = if fw.id == "tauri" {
        let remaining = opts.limits.max_bytes.saturating_sub(byte_budget_used);
        let (extracted, used) =
            tauri_ipc::extract_tauri_ipc_commands(&scan, remaining, |rel| {
                matches_only_filter(rel, &only_patterns)
            });
        byte_budget_used = byte_budget_used.saturating_add(used);
        extracted
    } else {
        Vec::new()
    };
    let gui_target = gui_hints::GuiTarget::from_framework_id(fw.id);
    let gui_mapping_hints = if let Some(target) = gui_target {
        let remaining = opts.limits.max_bytes.saturating_sub(byte_budget_used);
        let (extracted, used) = gui_hints::extract_gui_hints(&scan, target, remaining, |rel| {
            matches_only_filter(rel, &only_patterns)
        });
        byte_budget_used = byte_budget_used.saturating_add(used);
        extracted
    } else {
        Vec::new()
    };
    let _ = byte_budget_used;
    let tauri_ipc_stub = if fw.id == "tauri" {
        tauri_ipc::render_tauri_ipc_stub(&tauri_commands)
    } else {
        None
    };
    let commands_written = if let Some(ref stub) = tauri_ipc_stub {
        let before_created = report.written_files.len();
        write_guarded(
            &out_root,
            Path::new("src/commands.rs"),
            stub.as_bytes(),
            &opts.limits,
            &mut report,
        )?;
        report.written_files.len() > before_created
    } else {
        false
    };

    let gui_hints_stub = gui_target
        .and_then(|target| gui_hints::render_gui_hints_stub(target, &gui_mapping_hints));
    let ui_hints_written = if let Some(ref stub) = gui_hints_stub {
        let before_created = report.written_files.len();
        write_guarded(
            &out_root,
            Path::new("src/ui_hints.rs"),
            stub.as_bytes(),
            &opts.limits,
            &mut report,
        )?;
        report.written_files.len() > before_created
    } else {
        false
    };

    let mut main_mod_list = Vec::new();
    if !is_slint && !all_mods.is_empty() {
        main_mod_list.push("converted".to_string());
    }
    if router_stub.is_some() {
        main_mod_list.push("routes".to_string());
    }
    if tauri_ipc_stub.is_some() {
        main_mod_list.push("commands".to_string());
    }
    let ui_hints_available = ui_hints_written
        || (gui_hints_stub.is_some()
            && (opts.limits.dry_run || out_root.join("src/ui_hints.rs").is_file()));
    if ui_hints_available {
        main_mod_list.push("ui_hints".to_string());
    }
    let wired_styles = select_wired_stylesheets(&styles);
    let tailwind_css_path = wired_styles
        .iter()
        .find(|s| s.is_tailwind)
        .or_else(|| wired_styles.first())
        .map(|s| s.path.as_str());
    let is_web_target = matches!(fw.id, "dioxus" | "leptos" | "yew");
    let leptos_tw_path = if fw.id == "leptos" && scan.tailwind_version.is_some() {
        Some(tailwind_css_path.unwrap_or("assets/tailwind.css"))
    } else {
        None
    };
    let before_cargo_skip = report.skipped_files.len();
    write_guarded(
        &out_root,
        Path::new("Cargo.toml"),
        crate::templates::cargo_toml_with_edition(
            fw.id,
            &pkg_name,
            router_stub.is_some(),
            leptos_tw_path,
            cfg.effective_edition(),
        )
        .as_bytes(),
        &opts.limits,
        &mut report,
    )?;
    let cargo_skipped = report.skipped_files.len() > before_cargo_skip;
    let slint_callback_plan = if is_slint {
        Some(crate::templates::plan_slint_app_callbacks(&slint_interfaces))
    } else {
        None
    };
    let planned_slint_fp = slint_callback_plan
        .as_ref()
        .and_then(|plan| plan.fingerprint());

    let before_main_skip = report.skipped_files.len();
    write_guarded(
        &out_root,
        Path::new("src/main.rs"),
        crate::templates::main_rs_with_options(&crate::templates::MainRsOptions {
            framework_id: fw.id,
            app_title: &scan.project_name,
            converted_mods: &main_mod_list,
            styles: &wired_styles,
            slint_callbacks: slint_callback_plan.as_ref(),
        })
        .as_bytes(),
        &opts.limits,
        &mut report,
    )?;
    let main_skipped = report.skipped_files.len() > before_main_skip;
    if opts.resume && !opts.limits.allow_overwrite {
        if fw.id == "axum" {
            if routes_written && main_skipped {
                report.warnings.push(
                    "src/routes.rs was generated during --resume while existing src/main.rs was preserved; re-run with --force or wire `pub mod routes;` and `routes::api_router()` manually."
                        .to_string(),
                );
            }
        } else if routes_written && (cargo_skipped || main_skipped) {
            report.warnings.push(
                "src/routes.rs was generated during --resume while existing Cargo.toml/src/main.rs was preserved; re-run with --force or wire `pub mod routes;` and router dependencies manually."
                    .to_string(),
            );
        }
        if commands_written && main_skipped {
            report.warnings.push(
                "src/commands.rs was generated during --resume while existing src/main.rs was preserved; re-run with --force or wire `pub mod commands;` and `commands::invoke_handler()` manually."
                    .to_string(),
            );
        }
        if ui_hints_written && main_skipped {
            report.warnings.push(
                "src/ui_hints.rs was generated during --resume while existing src/main.rs was preserved; re-run with --force or wire `pub mod ui_hints;` manually."
                    .to_string(),
            );
        }
    }
    let mut app_slint_skipped = false;
    if is_slint {
        write_guarded(
            &out_root,
            Path::new("build.rs"),
            crate::templates::slint_build_rs().as_bytes(),
            &opts.limits,
            &mut report,
        )?;
        let slint_mods: Vec<String> = all_mods.iter().map(|m| (*m).clone()).collect();
        let before_app_slint_skip = report.skipped_files.len();
        write_guarded(
            &out_root,
            Path::new("ui/app.slint"),
            crate::templates::slint_app_file(
                &scan.project_name,
                &slint_mods,
                slint_callback_plan.as_ref(),
            )
            .as_bytes(),
            &opts.limits,
            &mut report,
        )?;
        app_slint_skipped = report.skipped_files.len() > before_app_slint_skip;
        if opts.resume && !opts.limits.allow_overwrite && slint_modules_written && app_slint_skipped {
            report.warnings.push(
                "New ui/converted/*.slint modules were generated during --resume while existing ui/app.slint was preserved; re-run with --force or import the new components in ui/app.slint manually."
                    .to_string(),
            );
        }
        if opts.resume
            && !opts.limits.allow_overwrite
            && !slint_interfaces.is_empty()
            && (app_slint_skipped || main_skipped)
            && planned_slint_fp.is_some()
            && planned_slint_fp != persisted_manifest_meta.slint_callbacks_fingerprint
        {
            let old_fp = persisted_manifest_meta
                .slint_callbacks_fingerprint
                .as_deref()
                .unwrap_or("none");
            let new_fp = planned_slint_fp.as_deref().unwrap_or("none");
            report.warnings.push(format!(
                "PORTING_MANIFEST.json recorded slint_callbacks_fingerprint '{old_fp}', which differs from newly planned Slint callbacks '{new_fp}' while existing ui/app.slint or src/main.rs was preserved; re-run with --force or wire the updated callbacks manually."
            ));
        }
    }
    if let Some(html) = crate::templates::index_html(fw.id, &scan.project_name, &wired_styles) {
        write_guarded(
            &out_root,
            Path::new("index.html"),
            html.as_bytes(),
            &opts.limits,
            &mut report,
        )?;
    }

    // Web target Tailwind v3/v4 config-only build wiring (zero subprocesses).
    if is_web_target {
        if let Some(tw_ver) = scan.tailwind_version.as_deref() {
            if tw_ver == "v3" {
                write_guarded(
                    &out_root,
                    Path::new("tailwind.config.js"),
                    crate::templates::tailwind_v3_config().as_bytes(),
                    &opts.limits,
                    &mut report,
                )?;
            } else if tw_ver == "v4" {
                let v4_css_rel = tailwind_css_path
                    .filter(|p| crate::tailwind::is_safe_rel_path(p))
                    .unwrap_or("assets/tailwind.css");
                if tailwind_css_path.is_none() {
                    report.warnings.push(
                        "Tailwind v4 detected without copied CSS assets (--copy-assets omitted); scaffolding minimal assets/tailwind.css with @source directive."
                            .to_string(),
                    );
                }
                let copied_this_run = report.written_files.iter().any(|w| w == v4_css_rel);
                let mut skip_v4_write = false;
                let updated_css = if !opts.limits.dry_run {
                    match crate::tailwind::read_text_capped_nofollow(
                        &out_root.join(v4_css_rel),
                        1024 * 1024,
                    ) {
                        Some((_, true)) => {
                            report.warnings.push(format!(
                                "Skipped injecting Tailwind v4 @source into `{v4_css_rel}` because file exceeds 1 MiB cap."
                            ));
                            skip_v4_write = true;
                            String::new()
                        }
                        Some((text, false)) => {
                            crate::templates::ensure_tailwind_v4_source_directive(&text)
                        }
                        None => crate::templates::ensure_tailwind_v4_source_directive(
                            "@import \"tailwindcss\";\n",
                        ),
                    }
                } else {
                    crate::templates::ensure_tailwind_v4_source_directive(
                        "@import \"tailwindcss\";\n",
                    )
                };
                if !skip_v4_write {
                    let mut v4_limits = opts.limits.clone();
                    if copied_this_run {
                        v4_limits.allow_overwrite = true;
                    }
                    write_guarded(
                        &out_root,
                        Path::new(v4_css_rel),
                        updated_css.as_bytes(),
                        &v4_limits,
                        &mut report,
                    )?;
                }
            }
            if fw.id == "dioxus" {
                write_guarded(
                    &out_root,
                    Path::new("Dioxus.toml"),
                    crate::templates::dioxus_toml(&pkg_name, tailwind_css_path).as_bytes(),
                    &opts.limits,
                    &mut report,
                )?;
            } else if fw.id == "yew" {
                write_guarded(
                    &out_root,
                    Path::new("Trunk.toml"),
                    crate::templates::trunk_toml(Some(tw_ver), tailwind_css_path).as_bytes(),
                    &opts.limits,
                    &mut report,
                )?;
            }
        }
    }

    // 5. Write agent-friendly manifest and human migration guide.
    let manifest_slint_fp = if is_slint
        && report.resumed
        && (app_slint_skipped
            || main_skipped
            || (!opts.limits.allow_overwrite && slint_interfaces.is_empty()))
    {
        persisted_manifest_meta.slint_callbacks_fingerprint.as_deref()
    } else {
        planned_slint_fp.as_deref()
    };
    let manifest_json = build_porting_manifest(
        &scan,
        fw,
        &report,
        &lowering_losses,
        Some(&mapping_stats),
        cfg.mappings.fingerprint().as_deref(),
        manifest_slint_fp,
    );
    write_guarded(
        &out_root,
        Path::new("PORTING_MANIFEST.json"),
        manifest_json.as_bytes(),
        &owned_limits,
        &mut report,
    )?;

    let state_json = build_porting_state(
        fw,
        &scan,
        &converted_mods,
        &preexisting_mods,
        &module_sources,
        &styles,
        &report,
    );
    write_guarded(
        &out_root,
        Path::new("PORTING_STATE.json"),
        state_json.as_bytes(),
        &owned_limits,
        &mut report,
    )?;

    let plan_md = build_porting_plan(
        &scan,
        fw,
        &converted_mods,
        &preexisting_mods,
        &styles,
        &page_routes,
        &backend_routes,
        &tauri_commands,
        &gui_mapping_hints,
        &report,
    );
    write_guarded(
        &out_root,
        Path::new("PORTING_PLAN.md"),
        plan_md.as_bytes(),
        &owned_limits,
        &mut report,
    )?;

    Ok(report)
}

fn converted_module_rel(mod_name: &str, is_slint: bool) -> String {
    if is_slint {
        format!("ui/converted/{mod_name}.slint")
    } else {
        format!("src/converted/{mod_name}.rs")
    }
}

#[cfg(windows)]
fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    meta.file_type().is_symlink() || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Verify every ancestor component is a non-symlink directory and the leaf is a
/// non-symlink regular file before trusting a `--resume` target.
fn is_safe_regular_target(out_root: &Path, rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return false;
    }
    let mut cur = out_root.to_path_buf();
    for (idx, part) in parts.iter().enumerate() {
        cur.push(part);
        let Ok(meta) = fs::symlink_metadata(&cur) else {
            return false;
        };
        if is_reparse_or_symlink(&meta) {
            return false;
        }
        if idx + 1 < parts.len() {
            if !meta.is_dir() {
                return false;
            }
        } else if !meta.is_file() {
            return false;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn write_planned_modules(
    out_root: &Path,
    planned: Vec<PlannedModule>,
    files_only: bool,
    is_slint: bool,
    styles: &[StyleMapping],
    asset_rewrites: &[(String, String)],
    limits: &SafetyLimits,
    report: &mut PortReport,
    converted_mods: &mut Vec<String>,
    preexisting_mods: &mut Vec<String>,
    module_sources: &mut Vec<(String, String)>,
    module_infos: &mut Vec<ModuleInfo>,
) -> Result<(), SafetyError> {
    for module in planned {
        let rel_target = if files_only {
            if is_slint {
                PathBuf::from(format!("{}.slint", module.mod_name))
            } else {
                PathBuf::from(format!("{}.rs", module.mod_name))
            }
        } else if is_slint {
            PathBuf::from("ui/converted").join(format!("{}.slint", module.mod_name))
        } else {
            PathBuf::from("src/converted").join(format!("{}.rs", module.mod_name))
        };
        let mut text = String::new();
        if !files_only {
            for style in styles {
                if style_applies(&style.source, &module.rel_source) {
                    text.push_str(&format!(
                        "// Stylesheet: {} (copied from {})\n",
                        safety::escape_rust_str(&style.copied_to),
                        safety::escape_rust_str(&style.source),
                    ));
                }
            }
        }
        let mut body = module.text.clone();
        const MAX_ASSET_REWRITES: usize = 512;
        for (original, copied_to) in asset_rewrites.iter().take(MAX_ASSET_REWRITES) {
            let quoted_orig = if is_slint {
                format!("\"{}\"", crate::gui_emit::escape_slint_string(original))
            } else {
                format!("\"{}\"", safety::escape_rust_str(original))
            };
            if body.contains(&quoted_orig) {
                let quoted_new = if is_slint {
                    format!("\"{}\"", crate::gui_emit::escape_slint_string(copied_to))
                } else {
                    format!("\"{}\"", safety::escape_rust_str(copied_to))
                };
                body = body.replace(&quoted_orig, &quoted_new);
            }
        }
        text.push_str(&body);
        if write_guarded(out_root, &rel_target, text.as_bytes(), limits, report)? {
            match module.kind {
                ConvertKind::Html => report.converted_html_count += 1,
                ConvertKind::Jsx => report.converted_jsx_count += 1,
                ConvertKind::Sfc(_) => report.converted_sfc_count += 1,
            }
            report.newly_converted += 1;
            module_sources.push((
                converted_module_rel(&module.mod_name, is_slint),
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
                converted_module_rel(&module.mod_name, is_slint),
                module.rel_source,
            ));
            preexisting_mods.push(module.mod_name);
        }
    }
    Ok(())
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
        if !report.written_files.iter().any(|w| w == &rel_str) {
            report.written_files.push(rel_str);
        }
        return Ok(true);
    }

    let rel_parent = rel.parent().unwrap_or_else(|| Path::new(""));
    let canon_parent = safety::create_dir_all_no_symlink(out_root, rel_parent)?;
    let file_name = rel.file_name().ok_or_else(|| {
        SafetyError::new(format!(
            "safety block: target path has no filename ({})",
            rel.display()
        ))
    })?;
    let safe_target = canon_parent.join(file_name);

    let Some(mut staged) = safety::open_staged_write_nofollow(&safe_target, limits.allow_overwrite)?
    else {
        report.skipped_files.push(rel_str);
        return Ok(false);
    };
    std::io::Write::write_all(staged.file_mut(), bytes).map_err(|e| {
        SafetyError::runtime(format!("cannot write file ({}): {e}", safe_target.display()))
    })?;
    staged.commit()?;
    if !report.written_files.iter().any(|w| w == &rel_str) {
        report.written_files.push(rel_str);
    }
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

/// Sanitize an arbitrary candidate into a valid Cargo crate slug (lowercase ASCII,
/// `[a-z0-9_]`, starting with an ASCII letter or `_`, max 64 chars, never a Rust
/// keyword or Windows reserved name).
fn sanitize_workspace_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_us = false;
    for ch in raw.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_us = false;
        } else if !prev_us && !out.is_empty() {
            out.push('_');
            prev_us = true;
        }
        if out.len() >= 56 {
            break;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    let mut slug = if trimmed.is_empty() {
        "member".to_string()
    } else if trimmed
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
    {
        format!("pkg_{trimmed}")
    } else {
        trimmed
    };
    if crate::config::validate_crate_name(&slug).is_err() {
        slug.push_str("_pkg");
    }
    slug
}

/// Derive deterministic, collision-resistant, case-insensitively unique Cargo
/// crate slugs for all discovered workspace members.
pub(crate) fn derive_workspace_crate_slugs(
    members: &[scanner::WorkspaceMember],
    cfg: &crate::config::Config,
) -> Vec<String> {
    use std::collections::{HashMap, HashSet};

    // Precompute candidate short/qualified forms per member.
    struct Candidate {
        explicit: Option<String>,
        short: String,
        scoped_qualified: Option<String>,
        path_qualified: String,
        basename_lower: String,
    }

    let mut shared_crate_used = false;
    let shared_override = cfg
        .workspace
        .as_ref()
        .and_then(|w| w.shared_crate.as_deref());

    let normalize_explicit = |raw: &str| -> String {
        let trimmed = raw.trim_matches(|c| c == '_' || c == '-').to_ascii_lowercase();
        if !trimmed.is_empty() && crate::config::validate_crate_name(&trimmed).is_ok() {
            trimmed
        } else {
            sanitize_workspace_slug(raw)
        }
    };

    let mut cands = Vec::with_capacity(members.len());
    for m in members {
        let explicit = cfg.effective_crate_name(&m.rel_path).map(normalize_explicit).or_else(|| {
            if !shared_crate_used && m.role == scanner::MemberRole::SharedLib {
                if let Some(sc) = shared_override {
                    shared_crate_used = true;
                    return Some(normalize_explicit(sc));
                }
            }
            None
        });
        let basename = m.rel_path.rsplit('/').next().unwrap_or(&m.rel_path);
        let basename_lower = sanitize_workspace_slug(basename);
        let path_qualified = sanitize_workspace_slug(&m.rel_path.replace('/', "_"));
        let (short, scoped_qualified) = match m.package_name.as_deref() {
            Some(pkg) if pkg.starts_with('@') && pkg.contains('/') => {
                let mut parts = pkg[1..].splitn(2, '/');
                let scope = parts.next().unwrap_or("");
                let name = parts.next().unwrap_or(basename);
                (
                    sanitize_workspace_slug(name),
                    Some(sanitize_workspace_slug(&format!("{scope}_{name}"))),
                )
            }
            Some(pkg) => (sanitize_workspace_slug(pkg), None),
            None => (basename_lower.clone(), None),
        };
        cands.push(Candidate {
            explicit,
            short,
            scoped_qualified,
            path_qualified,
            basename_lower,
        });
    }

    let norm_crate_key = |s: &str| s.to_ascii_lowercase().replace('-', "_");
    let mut short_counts: HashMap<String, usize> = HashMap::new();
    let mut base_counts: HashMap<String, usize> = HashMap::new();
    let mut scoped_counts: HashMap<String, usize> = HashMap::new();
    for c in &cands {
        *short_counts.entry(norm_crate_key(&c.short)).or_insert(0) += 1;
        *base_counts.entry(norm_crate_key(&c.basename_lower)).or_insert(0) += 1;
        if let Some(sq) = &c.scoped_qualified {
            *scoped_counts.entry(norm_crate_key(sq)).or_insert(0) += 1;
        }
    }

    let mut used_lower: HashSet<String> = HashSet::new();
    let mut slugs = Vec::with_capacity(cands.len());
    for c in cands {
        let base = if let Some(exp) = c.explicit {
            exp
        } else {
            let short_collides = short_counts
                .get(&norm_crate_key(&c.short))
                .copied()
                .unwrap_or(0)
                > 1;
            let base_collides = base_counts
                .get(&norm_crate_key(&c.basename_lower))
                .copied()
                .unwrap_or(0)
                > 1;
            if short_collides || base_collides {
                if let Some(sq) = &c.scoped_qualified {
                    if scoped_counts.get(&norm_crate_key(sq)).copied().unwrap_or(0) == 1 {
                        sq.clone()
                    } else {
                        c.path_qualified.clone()
                    }
                } else {
                    c.path_qualified.clone()
                }
            } else {
                c.short
            }
        };

        let mut unique = base.clone();
        let mut suffix = 2usize;
        while !used_lower.insert(norm_crate_key(&unique)) {
            let suffix_str = format!("_{suffix}");
            let max_stem = 64usize.saturating_sub(suffix_str.len());
            let stem = if base.len() > max_stem {
                base[..max_stem].trim_end_matches(['_', '-'])
            } else {
                base.as_str()
            };
            let stem = if stem.is_empty() { "member" } else { stem };
            unique = format!("{stem}{suffix_str}");
            suffix += 1;
        }
        slugs.push(unique);
    }
    slugs
}

fn resolve_member_framework<'a>(
    member: &scanner::WorkspaceMember,
    default_fw: &'a FrameworkInfo,
    cfg: &crate::config::Config,
    cli_framework_explicit: bool,
) -> Result<Option<&'a FrameworkInfo>, SafetyError> {
    // Precedence: role-compatible CLI --framework > [workspace.members."<rel_path>"] > role/root defaults.
    let cli_matches_role = match member.role {
        scanner::MemberRole::WebFrontend => matches!(default_fw.id, "dioxus" | "leptos" | "yew"),
        scanner::MemberRole::DesktopShell => {
            matches!(default_fw.id, "tauri" | "egui" | "iced" | "slint")
        }
        scanner::MemberRole::BackendApi => default_fw.id == "axum",
        scanner::MemberRole::SharedLib => false,
    };
    if cli_framework_explicit && cli_matches_role {
        return Ok(Some(default_fw));
    }
    if let Some(override_id) = cfg
        .workspace_members
        .get(&member.rel_path)
        .and_then(|m| m.framework.as_deref())
    {
        let info = crate::frameworks::find(override_id).ok_or_else(|| {
            SafetyError::new(format!(
                "config error: unknown framework '{override_id}' for workspace member '{}'",
                member.rel_path
            ))
        })?;
        return Ok(Some(info));
    }
    match member.role {
        scanner::MemberRole::SharedLib => Ok(None),
        scanner::MemberRole::BackendApi => Ok(crate::frameworks::find("axum")),
        scanner::MemberRole::WebFrontend => {
            if matches!(default_fw.id, "dioxus" | "leptos" | "yew") {
                Ok(Some(crate::frameworks::find(default_fw.id).unwrap_or(default_fw)))
            } else {
                Ok(crate::frameworks::find("dioxus"))
            }
        }
        scanner::MemberRole::DesktopShell => {
            if matches!(default_fw.id, "tauri" | "egui" | "iced" | "slint") {
                Ok(Some(crate::frameworks::find(default_fw.id).unwrap_or(default_fw)))
            } else {
                Ok(crate::frameworks::find("tauri"))
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_port_workspace(
    opts: &PortOptions,
    fw: &FrameworkInfo,
    cfg: &crate::config::Config,
    scan: &ProjectScan,
    out_root: &Path,
    ws: &scanner::WorkspaceMetadata,
    mut report: PortReport,
    cli_framework_explicit: bool,
) -> Result<PortReport, SafetyError> {
    use std::collections::{hash_map::Entry, HashMap};

    let slugs = derive_workspace_crate_slugs(&ws.members, cfg);
    let mut pkg_to_slug: HashMap<String, String> = HashMap::new();
    for (member, slug) in ws.members.iter().zip(slugs.iter()) {
        if let Some(pkg) = &member.package_name {
            match pkg_to_slug.entry(pkg.clone()) {
                Entry::Vacant(slot) => {
                    slot.insert(slug.clone());
                }
                Entry::Occupied(existing) => {
                    report.warnings.push(format!(
                        "duplicate workspace package name '{pkg}' at '{}' (keeping '{}' mapped to crate '{}')",
                        member.rel_path,
                        pkg,
                        existing.get()
                    ));
                }
            }
        }
    }

    // Validate all member framework overrides up front before writing any file.
    let mut member_fws: Vec<Option<&FrameworkInfo>> = Vec::with_capacity(ws.members.len());
    for member in &ws.members {
        member_fws.push(resolve_member_framework(
            member,
            fw,
            cfg,
            cli_framework_explicit,
        )?);
    }

    let edition = cfg.effective_edition();
    let owned_limits = SafetyLimits {
        allow_overwrite: true,
        ..opts.limits.clone()
    };

    // 1. Write root [workspace] Cargo.toml
    let root_cargo = crate::templates::cargo_workspace_root_toml(&slugs);
    write_guarded(
        out_root,
        Path::new("Cargo.toml"),
        root_cargo.as_bytes(),
        &opts.limits,
        &mut report,
    )?;

    // 2. Write each member crate under crates/<slug>/
    for ((member, slug), member_fw) in ws.members.iter().zip(slugs.iter()).zip(member_fws.iter()) {
        let mut sibling_deps: Vec<String> = member
            .internal_deps
            .iter()
            .filter_map(|dep_pkg| pkg_to_slug.get(dep_pkg).cloned())
            .filter(|dep_slug| dep_slug != slug)
            .collect();
        sibling_deps.sort();
        sibling_deps.dedup();

        let crate_dir = format!("crates/{slug}");
        let fw_id_opt = member_fw.map(|info| info.id);
        let cargo_toml = crate::templates::workspace_member_cargo_toml(
            fw_id_opt,
            slug,
            edition,
            &sibling_deps,
        );
        write_guarded(
            out_root,
            &PathBuf::from(&crate_dir).join("Cargo.toml"),
            cargo_toml.as_bytes(),
            &opts.limits,
            &mut report,
        )?;

        match member_fw {
            None => {
                let lib_rs = crate::templates::workspace_shared_lib_rs(slug, &member.rel_path);
                write_guarded(
                    out_root,
                    &PathBuf::from(&crate_dir).join("src/lib.rs"),
                    lib_rs.as_bytes(),
                    &opts.limits,
                    &mut report,
                )?;
            }
            Some(mfw) => {
                let main_rs = crate::templates::main_rs_with_options(&crate::templates::MainRsOptions { framework_id: mfw.id, app_title: slug, converted_mods: &[], styles: &[], slint_callbacks: None });
                write_guarded(
                    out_root,
                    &PathBuf::from(&crate_dir).join("src/main.rs"),
                    main_rs.as_bytes(),
                    &opts.limits,
                    &mut report,
                )?;
                if mfw.id == "slint" {
                    write_guarded(
                        out_root,
                        &PathBuf::from(&crate_dir).join("build.rs"),
                        crate::templates::slint_build_rs().as_bytes(),
                        &opts.limits,
                        &mut report,
                    )?;
                    write_guarded(
                        out_root,
                        &PathBuf::from(&crate_dir).join("ui/app.slint"),
                        crate::templates::slint_app_file(slug, &[], None).as_bytes(),
                        &opts.limits,
                        &mut report,
                    )?;
                }
                if let Some(html) = crate::templates::index_html(mfw.id, slug, &[]) {
                    write_guarded(
                        out_root,
                        &PathBuf::from(&crate_dir).join("index.html"),
                        html.as_bytes(),
                        &opts.limits,
                        &mut report,
                    )?;
                }
            }
        }

        report.workspace_crates.push(WorkspaceCrateMapping {
            rel_path: member.rel_path.clone(),
            package_name: member.package_name.clone(),
            crate_name: slug.clone(),
            crate_dir,
            role: member.role.as_str().to_string(),
            framework: fw_id_opt.map(|s| s.to_string()),
            sibling_deps,
        });
    }

    // 3. Write PORTING_MANIFEST.json, PORTING_STATE.json, PORTING_PLAN.md
    let manifest_json = build_porting_manifest(scan, fw, &report, &crate::tailwind::LoweringLossCollector::default(), None, cfg.mappings.fingerprint().as_deref(), None);
    write_guarded(
        out_root,
        Path::new("PORTING_MANIFEST.json"),
        manifest_json.as_bytes(),
        &owned_limits,
        &mut report,
    )?;

    let state_json = build_porting_state(fw, scan, &[], &[], &[], &[], &report);
    write_guarded(
        out_root,
        Path::new("PORTING_STATE.json"),
        state_json.as_bytes(),
        &owned_limits,
        &mut report,
    )?;

    let plan_md = build_porting_plan(scan, fw, &[], &[], &[], &[], &[], &[], &[], &report);
    write_guarded(
        out_root,
        Path::new("PORTING_PLAN.md"),
        plan_md.as_bytes(),
        &owned_limits,
        &mut report,
    )?;

    Ok(report)
}
