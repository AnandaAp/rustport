//! Agent-safe project scaffolder and porting orchestrator.

use std::fs;
use std::path::{Path, PathBuf};

use crate::frameworks::{FrameworkInfo, HtmlTarget};
use crate::html_convert;
use crate::json;
use crate::safety::{self, SafetyError, SafetyLimits};
use crate::scanner::{self, ProjectScan};

#[derive(Debug, Clone)]
pub struct PortOptions {
    pub source: PathBuf,
    pub output: PathBuf,
    pub copy_assets: bool,
    pub limits: SafetyLimits,
}

#[derive(Debug, Clone)]
pub struct PortReport {
    pub dry_run: bool,
    pub framework_id: String,
    pub output_dir: PathBuf,
    pub scan: ProjectScan,
    pub written_files: Vec<String>,
    pub skipped_files: Vec<String>,
    pub converted_html_count: usize,
    pub copied_assets_count: usize,
}

impl PortReport {
    pub fn to_json(&self) -> String {
        format!(
            concat!(
                "{{\n",
                "  \"dry_run\": {},\n",
                "  \"framework\": {},\n",
                "  \"output_dir\": {},\n",
                "  \"detected_stacks\": {},\n",
                "  \"converted_html_count\": {},\n",
                "  \"copied_assets_count\": {},\n",
                "  \"written_files\": {},\n",
                "  \"skipped_files\": {}\n",
                "}}"
            ),
            self.dry_run,
            json::escape(&self.framework_id),
            json::escape(&self.output_dir.display().to_string()),
            json::string_array(&self.scan.detected_stacks),
            self.converted_html_count,
            self.copied_assets_count,
            json::string_array(&self.written_files),
            json::string_array(&self.skipped_files),
        )
    }

    pub fn render_human(&self) {
        let mode = if self.dry_run { "DRY-RUN (no files written)" } else { "PORTED" };
        println!("Status         : {mode}");
        println!("Framework      : {}", self.framework_id);
        println!("Source         : {}", self.scan.root.display());
        println!("Output         : {}", self.output_dir.display());
        println!("Detected stack : {}", self.scan.detected_stacks.join(", "));
        println!("HTML converted : {}", self.converted_html_count);
        println!("Assets copied  : {}", self.copied_assets_count);
        println!("Planned/written: {} file(s)", self.written_files.len());
        for f in &self.written_files {
            println!("  + {f}");
        }
        if !self.skipped_files.is_empty() {
            println!("Skipped (exists): {} file(s)", self.skipped_files.len());
            for f in &self.skipped_files {
                println!("  ~ {f}");
            }
        }
    }
}

pub fn run_port(opts: &PortOptions, fw: &FrameworkInfo) -> Result<PortReport, SafetyError> {
    let scan = scanner::scan_project(&opts.source, &opts.limits)?;
    let out_root = safety::validate_output_dir(&opts.output, &scan.root)?;

    let mut report = PortReport {
        dry_run: opts.limits.dry_run,
        framework_id: fw.id.to_string(),
        output_dir: out_root.clone(),
        scan: scan.clone(),
        written_files: Vec::new(),
        skipped_files: Vec::new(),
        converted_html_count: 0,
        copied_assets_count: 0,
    };

    let pkg_name = safety::sanitize_ident(&scan.project_name);
    let mut converted_mods: Vec<String> = Vec::new();

    // 1. Convert HTML files when the target framework uses HTML-like Rust macros.
    if fw.html_target != HtmlTarget::None {
        let mut used_mods: Vec<String> = Vec::new();
        for rel_html in &scan.html_files {
            let src_path = scan.root.join(rel_html);
            let meta = match fs::symlink_metadata(&src_path) {
                Ok(m) if !m.file_type().is_symlink() && m.is_file() => m,
                _ => continue,
            };
            if meta.len() > opts.limits.max_bytes {
                continue;
            }
            let html_text = match fs::read_to_string(&src_path) {
                Ok(t) => t,
                Err(_) => continue,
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
            let converted = html_convert::convert_html(&html_text, fw.html_target, &component_name);
            let rel_target = PathBuf::from("src/converted").join(format!("{mod_name}.rs"));
            write_guarded(&out_root, &rel_target, converted.as_bytes(), &opts.limits, &mut report)?;
            converted_mods.push(mod_name);
            report.converted_html_count += 1;
        }

        if !converted_mods.is_empty() {
            let mut mod_rs = String::from("// Auto-generated converted HTML modules.\n");
            for m in &converted_mods {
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

    // 2. Write Cargo.toml and src/main.rs.
    let main_mod_list = if converted_mods.is_empty() {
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

    // 3. Optionally copy CSS and static assets safely.
    if opts.copy_assets {
        let mut copy_list = Vec::new();
        copy_list.extend(scan.css_files.iter());
        copy_list.extend(scan.asset_files.iter());
        for rel in copy_list {
            let src_path = scan.root.join(rel);
            let meta = match fs::symlink_metadata(&src_path) {
                Ok(m) if !m.file_type().is_symlink() && m.is_file() => m,
                _ => continue,
            };
            if meta.len() > opts.limits.max_bytes {
                continue;
            }
            let rel_target = PathBuf::from("assets").join(rel);
            let bytes = match fs::read(&src_path) {
                Ok(b) => b,
                Err(_) => continue,
            };
            if write_guarded(&out_root, &rel_target, &bytes, &opts.limits, &mut report)? {
                report.copied_assets_count += 1;
            }
        }
    }

    // 4. Write agent-friendly manifest and human migration guide.
    let manifest_json = format!(
        concat!(
            "{{\n",
            "  \"tool\": \"rustport\",\n",
            "  \"source_root\": {},\n",
            "  \"framework\": {},\n",
            "  \"detected_stacks\": {},\n",
            "  \"html_files\": {},\n",
            "  \"css_files\": {},\n",
            "  \"asset_files\": {},\n",
            "  \"code_files_pending_port\": {}\n",
            "}}\n"
        ),
        json::escape(&scan.root.display().to_string()),
        fw.to_json(),
        json::string_array(&scan.detected_stacks),
        json::string_array(&scan.html_files),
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

    let plan_md = build_porting_plan(&scan, fw, &converted_mods);
    write_guarded(
        &out_root,
        Path::new("PORTING_PLAN.md"),
        plan_md.as_bytes(),
        &opts.limits,
        &mut report,
    )?;

    Ok(report)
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
    let rel_str = rel.to_string_lossy().replace('\\', "/");

    if fs::symlink_metadata(&target).is_ok() && !limits.allow_overwrite {
        report.skipped_files.push(rel_str);
        return Ok(false);
    }

    if limits.dry_run {
        report.written_files.push(rel_str);
        return Ok(true);
    }

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            SafetyError::new(format!("cannot create directory ({}): {e}", parent.display()))
        })?;
    }
    fs::write(&target, bytes).map_err(|e| {
        SafetyError::new(format!("cannot write file ({}): {e}", target.display()))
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

fn build_porting_plan(scan: &ProjectScan, fw: &FrameworkInfo, converted_mods: &[String]) -> String {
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

    md.push_str("\n## Converted HTML Modules\n");
    if converted_mods.is_empty() {
        md.push_str("- _(none — convert/design UI manually for this framework)_\n");
    } else {
        for m in converted_mods {
            md.push_str(&format!("- `src/converted/{m}.rs`\n"));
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
