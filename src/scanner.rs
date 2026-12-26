//! Read-only project scanner for Web and Desktop source repositories.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::config;
use crate::json;
use crate::safety::{self, SafetyError, SafetyLimits};

pub const MAX_WORKSPACE_MEMBERS: usize = 64;
const MAX_WORKSPACE_DEPTH: usize = 4;
const MAX_WORKSPACE_MANIFEST_BYTES: usize = 256 * 1024;
const MAX_WORKSPACE_PATTERNS: usize = 128;
const MAX_WORKSPACE_DIRS_VISITED: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceKind {
    Npm,
    Pnpm,
}

impl WorkspaceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceOrchestrator {
    Turbo,
    Nx,
}

impl WorkspaceOrchestrator {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Turbo => "turbo",
            Self::Nx => "nx",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberRole {
    WebFrontend,
    BackendApi,
    DesktopShell,
    SharedLib,
}

impl MemberRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::WebFrontend => "WebFrontend",
            Self::BackendApi => "BackendApi",
            Self::DesktopShell => "DesktopShell",
            Self::SharedLib => "SharedLib",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceMember {
    pub rel_path: String,
    pub package_name: Option<String>,
    pub role: MemberRole,
    pub detected_stacks: Vec<String>,
    pub internal_deps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceMetadata {
    pub kind: WorkspaceKind,
    pub orchestrator: Option<WorkspaceOrchestrator>,
    pub members: Vec<WorkspaceMember>,
    pub truncated: bool,
}

impl WorkspaceMetadata {
    pub fn to_json(&self) -> String {
        let orch = match self.orchestrator {
            Some(o) => json::escape(o.as_str()),
            None => "null".to_string(),
        };
        let members: Vec<String> = self
            .members
            .iter()
            .map(|m| {
                let pkg = match &m.package_name {
                    Some(name) => json::escape(name),
                    None => "null".to_string(),
                };
                format!(
                    "{{\"rel_path\": {}, \"package_name\": {}, \"role\": {}, \"detected_stacks\": {}, \"internal_deps\": {}}}",
                    json::escape(&m.rel_path),
                    pkg,
                    json::escape(m.role.as_str()),
                    json::string_array(&m.detected_stacks),
                    json::string_array(&m.internal_deps),
                )
            })
            .collect();
        format!(
            "{{\"kind\": {}, \"orchestrator\": {}, \"truncated\": {}, \"members\": [{}]}}",
            json::escape(self.kind.as_str()),
            orch,
            self.truncated,
            members.join(", "),
        )
    }
}

#[derive(Debug, Clone)]
pub struct ProjectScan {
    pub root: PathBuf,
    pub project_name: String,
    pub detected_stacks: Vec<String>,
    pub recommended_frameworks: Vec<String>,
    pub total_files: usize,
    pub total_bytes: u64,
    pub skipped_symlinks: usize,
    pub skipped_dirs: usize,
    pub truncated: bool,
    pub by_extension: BTreeMap<String, usize>,
    pub html_files: Vec<String>,
    pub jsx_files: Vec<String>,
    pub sfc_files: Vec<String>,
    pub css_files: Vec<String>,
    pub asset_files: Vec<String>,
    pub code_files: Vec<String>,
    /// Files in no other bucket (config, docs, lockfiles, ...). Listed so
    /// scan/port accounting never silently drops a file.
    pub other_files: Vec<String>,
    /// Files excluded by `rustport.toml` exclude patterns. Reported,
    /// never silently dropped; not counted in `total_files`.
    pub excluded_files: Vec<String>,
    /// Detected Tailwind CSS major version (`"v3"` or `"v4"`), if present.
    pub tailwind_version: Option<String>,
    /// Config warnings (unknown keys/sections), surfaced in output.
    pub warnings: Vec<String>,
    /// Bounded read-only monorepo workspace discovery metadata, if present.
    pub workspace: Option<WorkspaceMetadata>,
}

impl ProjectScan {
    pub fn to_json(&self) -> String {
        let ext_pairs: Vec<String> = self
            .by_extension
            .iter()
            .map(|(k, v)| format!("{}: {}", json::escape(k), v))
            .collect();

        format!(
            concat!(
                "{{\n",
                "  \"schema_version\": 1,\n",
                "  \"root\": {},\n",
                "  \"project_name\": {},\n",
                "  \"detected_stacks\": {},\n",
                "  \"recommended_frameworks\": {},\n",
                "  \"total_files\": {},\n",
                "  \"total_bytes\": {},\n",
                "  \"skipped_symlinks\": {},\n",
                "  \"skipped_dirs\": {},\n",
                "  \"truncated\": {},\n",
                "  \"by_extension\": {{{}}},\n",
                "  \"html_files\": {},\n",
                "  \"jsx_files\": {},\n",
                "  \"sfc_files\": {},\n",
                "  \"css_files\": {},\n",
                "  \"asset_files\": {},\n",
                "  \"code_files_count\": {},\n",
                "  \"other_files\": {},\n",
                "  \"excluded_files\": {},\n",
                "  \"warnings\": {}{}\n",
                "}}"
            ),
            json::escape(&crate::paths::normalize_display(&self.root.display().to_string())),
            json::escape(&self.project_name),
            json::string_array(&self.detected_stacks),
            json::string_array(&self.recommended_frameworks),
            self.total_files,
            self.total_bytes,
            self.skipped_symlinks,
            self.skipped_dirs,
            self.truncated,
            ext_pairs.join(", "),
            json::string_array(&self.html_files),
            json::string_array(&self.jsx_files),
            json::string_array(&self.sfc_files),
            json::string_array(&self.css_files),
            json::string_array(&self.asset_files),
            self.code_files.len(),
            json::string_array(&self.other_files),
            json::string_array(&self.excluded_files),
            json::string_array(&self.warnings),
            match &self.workspace {
                Some(ws) => format!(",\n  \"workspace\": {}", ws.to_json()),
                None => String::new(),
            },
        )
    }

    pub fn format_human(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("Source      : {}\n", self.root.display()));
        out.push_str(&format!("Project     : {}\n", self.project_name));
        out.push_str(&format!("Stacks      : {}\n", self.detected_stacks.join(", ")));
        out.push_str(&format!("Recommended : {}\n", self.recommended_frameworks.join(", ")));
        out.push_str(&format!(
            "Files       : {} ({} bytes){}\n",
            self.total_files,
            self.total_bytes,
            if self.truncated { " [TRUNCATED]" } else { "" }
        ));
        out.push_str(&format!(
            "Skipped     : {} symlink(s), {} ignored/unreadable dir(s)\n",
            self.skipped_symlinks, self.skipped_dirs
        ));
        out.push_str(&format!("HTML files  : {}\n", self.html_files.len()));
        out.push_str(&format!("JSX files   : {}\n", self.jsx_files.len()));
        out.push_str(&format!("SFC files   : {}\n", self.sfc_files.len()));
        out.push_str(&format!("CSS files   : {}\n", self.css_files.len()));
        out.push_str(&format!("Assets      : {}\n", self.asset_files.len()));
        out.push_str(&format!("Code files  : {}\n", self.code_files.len()));
        out.push_str(&format!("Other files : {}\n", self.other_files.len()));
        if !self.excluded_files.is_empty() {
            out.push_str(&format!("Excluded    : {} file(s) by config\n", self.excluded_files.len()));
            for f in &self.excluded_files {
                out.push_str(&format!("  - {f}\n"));
            }
        }
        if let Some(ws) = &self.workspace {
            let orch = ws
                .orchestrator
                .map(|o| format!(", orchestrator: {}", o.as_str()))
                .unwrap_or_default();
            let trunc = if ws.truncated { ", TRUNCATED" } else { "" };
            out.push_str(&format!(
                "Workspace   : {} ({} member(s){}{})\n",
                ws.kind.as_str(),
                ws.members.len(),
                orch,
                trunc
            ));
            for m in &ws.members {
                let pkg = m.package_name.as_deref().unwrap_or("(unnamed)");
                out.push_str(&format!("  - {} [{}] ({})\n", m.rel_path, m.role.as_str(), pkg));
            }
        }
        for w in &self.warnings {
            out.push_str(&format!("Warning     : {w}\n"));
        }
        if !self.by_extension.is_empty() {
            out.push_str("Extensions  :\n");
            for (ext, count) in &self.by_extension {
                out.push_str(&format!("  {ext}: {count}\n"));
            }
        }
        let mut tree_items: Vec<(&str, &str, Option<&str>)> = Vec::new();
        for f in &self.html_files {
            tree_items.push((f.as_str(), "H", Some("html")));
        }
        for f in &self.jsx_files {
            tree_items.push((f.as_str(), "J", Some("jsx")));
        }
        for f in &self.sfc_files {
            tree_items.push((f.as_str(), "S", Some("sfc")));
        }
        for f in &self.css_files {
            tree_items.push((f.as_str(), "C", Some("css")));
        }
        for f in &self.asset_files {
            tree_items.push((f.as_str(), "A", Some("asset")));
        }
        for f in &self.code_files {
            if !self.jsx_files.contains(f) && !self.sfc_files.contains(f) {
                tree_items.push((f.as_str(), "*", Some("code")));
            }
        }
        if !tree_items.is_empty() {
            out.push_str("Tree preview:\n");
            out.push_str(&crate::ui::render_grouped_tree(
                &tree_items,
                24,
                crate::ui::Style::plain(),
            ));
        }
        out
    }

}

pub fn scan_project(source: &Path, limits: &SafetyLimits) -> Result<ProjectScan, SafetyError> {
    scan_project_with_config(source, limits, &[], &[])
}

/// Scan honoring config `exclude` patterns and carrying config warnings
/// into the report so excluded files are accounted, not dropped.
pub fn scan_project_with_config(
    source: &Path,
    limits: &SafetyLimits,
    exclude: &[String],
    warnings: &[String],
) -> Result<ProjectScan, SafetyError> {
    limits.validate()?;
    let root = safety::validate_source_dir(source)?;
    let project_name = root
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ported_app".to_string());

    let mut scan = ProjectScan {
        root: root.clone(),
        project_name,
        detected_stacks: Vec::new(),
        recommended_frameworks: Vec::new(),
        total_files: 0,
        total_bytes: 0,
        skipped_symlinks: 0,
        skipped_dirs: 0,
        truncated: false,
        by_extension: BTreeMap::new(),
        html_files: Vec::new(),
        jsx_files: Vec::new(),
        sfc_files: Vec::new(),
        css_files: Vec::new(),
        asset_files: Vec::new(),
        code_files: Vec::new(),
        other_files: Vec::new(),
        excluded_files: Vec::new(),
        tailwind_version: None,
        warnings: warnings.to_vec(),
        workspace: None,
    };

    walk_dir(&root, limits, exclude, &mut scan)?;
    discover_workspace(&root, exclude, &mut scan);
    detect_stacks(&root, &mut scan);
    let mut tw_candidates = scan.code_files.clone();
    tw_candidates.extend(scan.other_files.iter().cloned());
    scan.tailwind_version =
        crate::tailwind::detect_tailwind_version(&root, &scan.css_files, &tw_candidates)
            .map(|v| v.as_str().to_string());
    recommend_frameworks(&mut scan);

    scan.html_files.sort();
    scan.jsx_files.sort();
    scan.sfc_files.sort();
    scan.css_files.sort();
    scan.asset_files.sort();
    scan.code_files.sort();
    scan.other_files.sort();
    scan.excluded_files.sort();

    Ok(scan)
}

fn walk_dir(
    root: &Path,
    limits: &SafetyLimits,
    exclude: &[String],
    scan: &mut ProjectScan,
) -> Result<(), SafetyError> {
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    let max_dirs = limits.max_files.saturating_mul(4).max(1);
    let mut visited_dirs: usize = 0;
    // Every regular file seen, including excluded ones, counts toward
    // the traversal cap so exclude patterns cannot hide unbounded work.
    let mut seen_files: usize = 0;

    while let Some(dir) = stack.pop() {
        if visited_dirs >= max_dirs {
            scan.truncated = true;
            return Ok(());
        }
        visited_dirs += 1;

        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if dir == root => {
                return Err(SafetyError::runtime(format!(
                    "cannot read directory ({}): {e}",
                    dir.display()
                )));
            }
            Err(_) => {
                scan.skipped_dirs += 1;
                continue;
            }
        };

        let entry_cap = limits.max_files.saturating_mul(4).saturating_add(1024);
        let mut sorted_entries: Vec<fs::DirEntry> = Vec::new();
        for entry in entries {
            match entry {
                Ok(e) => {
                    if sorted_entries.len() >= entry_cap {
                        scan.truncated = true;
                        break;
                    }
                    sorted_entries.push(e);
                }
                // Unreadable entries are accounted, not silently dropped.
                Err(_) => scan.skipped_dirs += 1,
            }
        }
        sorted_entries.sort_by_key(|e| e.file_name());

        for entry in sorted_entries {
            if seen_files >= limits.max_files || scan.total_bytes >= limits.max_bytes {
                scan.truncated = true;
                return Ok(());
            }

            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            if meta.file_type().is_symlink() {
                scan.skipped_symlinks += 1;
                continue;
            }
            if meta.is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if safety::is_ignored_dir(&name) {
                    scan.skipped_dirs += 1;
                    continue;
                }
                stack.push(path);
                continue;
            }
            if !meta.is_file() {
                continue;
            }

            let rel = match path.strip_prefix(root) {
                Ok(r) => safety::rel_display(r),
                Err(_) => continue,
            };
            seen_files += 1;
            if config::is_excluded(&rel, exclude) {
                scan.excluded_files.push(rel);
                continue;
            }

            scan.total_files += 1;
            scan.total_bytes = scan.total_bytes.saturating_add(meta.len());

            let ext = path
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy().to_ascii_lowercase()))
                .unwrap_or_else(|| "(no-ext)".to_string());
            *scan.by_extension.entry(ext.clone()).or_insert(0) += 1;

            match ext.as_str() {
                ".html" | ".htm" => scan.html_files.push(rel),
                ".css" | ".scss" | ".sass" | ".less" => scan.css_files.push(rel),
                ".png" | ".jpg" | ".jpeg" | ".gif" | ".svg" | ".webp" | ".avif" | ".ico"
                | ".woff" | ".woff2" | ".ttf" | ".otf" | ".mp4" | ".webm" | ".mov" | ".m4v"
                | ".mp3" | ".wav" | ".ogg" | ".oga" | ".flac" | ".pdf" | ".txt" | ".xml" => {
                    scan.asset_files.push(rel)
                }
                ".jsx" | ".tsx" => {
                    // Convertible markup, but component logic still needs manual porting.
                    scan.jsx_files.push(rel.clone());
                    scan.code_files.push(rel);
                }
".vue" | ".svelte" | ".astro" => {
                    // Convertible markup, but component logic still needs manual porting.
                    scan.sfc_files.push(rel.clone());
                    scan.code_files.push(rel);
                }
                ".js" | ".ts" | ".mjs" | ".cjs" | ".py"
                | ".go" | ".c" | ".h" | ".cpp" | ".cc" | ".hpp" | ".cs" | ".java" | ".kt"
                | ".php" | ".rb" | ".rs" => scan.code_files.push(rel),
                // Data files under public/ or assets/ are served/imported
                // assets (lottie JSON, llms index), not project config.
                ".json" | ".md"
                    if rel.starts_with("public/")
                        || rel.contains("/public/")
                        || rel.contains("/assets/") =>
                {
                    scan.asset_files.push(rel)
                }
                _ => scan.other_files.push(rel),
            }
        }
    }
    Ok(())
}

fn read_text_bounded(path: &Path, max_bytes: usize) -> Option<String> {
    use std::io::Read;
    let file = safety::open_file_nofollow(path).ok()?;
    let meta = file.metadata().ok()?;
    if meta.len() > max_bytes as u64 {
        return None;
    }
    let mut buf = Vec::new();
    file.take(max_bytes as u64 + 1).read_to_end(&mut buf).ok()?;
    if buf.len() > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

/// Read at most `max_bytes` from a regular file (nofollow), lossy UTF-8.
/// Used for package.json: an oversized or non-UTF-8 manifest degrades to a
/// bounded partial parse instead of losing detection entirely.
fn read_text_lossy_prefix(path: &Path, max_bytes: usize) -> Option<String> {
    use std::io::Read;
    let file = safety::open_file_nofollow(path).ok()?;
    let mut buf = Vec::new();
    file.take(max_bytes as u64).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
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

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.is_file() && !is_reparse_or_symlink(&m))
        .unwrap_or(false)
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.is_dir() && !is_reparse_or_symlink(&m))
        .unwrap_or(false)
}

fn any_real_file(root: &Path, names: &[&str]) -> bool {
    names.iter().any(|name| is_real_file(&root.join(name)))
}

/// Collect dependency names from the dependency objects of a package.json
/// document. Only keys of `dependencies`, `devDependencies`,
/// `peerDependencies`, and `optionalDependencies` count; keywords, scripts,
/// and other fields never trigger detection. Tolerant of truncated input:
/// keys seen before the cut are still returned.
fn package_dependency_names(content: &str) -> Vec<String> {
    let chars: Vec<char> = content.chars().collect();
    let mut pos = 0usize;
    let mut deps = Vec::new();
    skip_json_ws(&chars, &mut pos);
    if chars.get(pos) != Some(&'{') {
        return deps;
    }
    pos += 1;
    loop {
        skip_json_ws(&chars, &mut pos);
        let Some(key) = read_json_string(&chars, &mut pos) else {
            break;
        };
        skip_json_ws(&chars, &mut pos);
        if chars.get(pos) != Some(&':') {
            break;
        }
        pos += 1;
        skip_json_ws(&chars, &mut pos);
        if matches!(
            key.as_str(),
            "dependencies" | "devDependencies" | "peerDependencies" | "optionalDependencies"
        ) && chars.get(pos) == Some(&'{')
        {
            pos += 1;
            loop {
                skip_json_ws(&chars, &mut pos);
                let Some(dep) = read_json_string(&chars, &mut pos) else {
                    break;
                };
                deps.push(dep);
                skip_json_ws(&chars, &mut pos);
                if chars.get(pos) == Some(&':') {
                    pos += 1;
                    skip_json_value(&chars, &mut pos);
                }
                skip_json_ws(&chars, &mut pos);
                if chars.get(pos) == Some(&',') {
                    pos += 1;
                    continue;
                }
                break;
            }
            // Consume the closing brace of the dependency object if present.
            skip_json_ws(&chars, &mut pos);
            if chars.get(pos) == Some(&'}') {
                pos += 1;
            }
        } else {
            skip_json_value(&chars, &mut pos);
        }
        skip_json_ws(&chars, &mut pos);
        if chars.get(pos) == Some(&',') {
            pos += 1;
            continue;
        }
        break;
    }
    deps
}

fn skip_json_ws(chars: &[char], pos: &mut usize) {
    while chars.get(*pos).is_some_and(|c| c.is_whitespace()) {
        *pos += 1;
    }
}

fn read_json_string(chars: &[char], pos: &mut usize) -> Option<String> {
    if chars.get(*pos) != Some(&'"') {
        return None;
    }
    *pos += 1;
    let mut out = String::new();
    while *pos < chars.len() {
        match chars[*pos] {
            '"' => {
                *pos += 1;
                return Some(out);
            }
            '\\' => {
                *pos += 1;
                match chars.get(*pos) {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('u') => {
                        let hex: String = chars
                            .iter()
                            .skip(*pos + 1)
                            .take(4)
                            .collect();
                        if let Some(ch) =
                            u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                        {
                            out.push(ch);
                        }
                        *pos += 4;
                    }
                    Some(&c) => out.push(c),
                    None => return None,
                }
                *pos += 1;
            }
            c => {
                out.push(c);
                *pos += 1;
            }
        }
    }
    None
}

fn skip_json_value(chars: &[char], pos: &mut usize) {
    skip_json_ws(chars, pos);
    match chars.get(*pos) {
        Some('"') => {
            let _ = read_json_string(chars, pos);
        }
        Some('{') | Some('[') => {
            let open = chars[*pos];
            let close = if open == '{' { '}' } else { ']' };
            let mut depth = 0usize;
            while *pos < chars.len() {
                match chars[*pos] {
                    '"' => {
                        let _ = read_json_string(chars, pos);
                        continue;
                    }
                    c if c == open => depth += 1,
                    c if c == close => {
                        depth -= 1;
                        *pos += 1;
                        if depth == 0 {
                            return;
                        }
                        continue;
                    }
                    _ => {}
                }
                *pos += 1;
            }
        }
        Some(_) => {
            while chars
                .get(*pos)
                .is_some_and(|c| !matches!(c, ',' | '}' | ']') && !c.is_whitespace())
            {
                *pos += 1;
            }
        }
        None => {}
    }
}

fn stacks_from_deps(deps: &[String], stacks: &mut Vec<String>) {
    let has = |name: &str| deps.iter().any(|d| d == name);
    let has_prefix = |prefix: &str| deps.iter().any(|d| d.starts_with(prefix));
    let push = |stacks: &mut Vec<String>, label: &str| {
        if !stacks.iter().any(|s| s == label) {
            stacks.push(label.to_string());
        }
    };
    if has("electron") {
        push(stacks, "Electron (Desktop)");
    }
    if has_prefix("@tauri-apps/") {
        push(stacks, "Tauri");
    }
    if has("next") {
        push(stacks, "Next.js (Web)");
    }
    if has("react") {
        push(stacks, "React (Web)");
    }
    if has("@angular/core") {
        push(stacks, "Angular (Web)");
    }
    if has("astro") {
        push(stacks, "Astro (Web)");
    }
    if has("nuxt") {
        push(stacks, "Nuxt (Web)");
    }
    if has("vue") {
        push(stacks, "Vue (Web)");
    }
    if has("@sveltejs/kit") {
        push(stacks, "SvelteKit (Web)");
    } else if has("svelte") {
        push(stacks, "Svelte (Web)");
    }
    if has("vite") {
        push(stacks, "Vite (Web)");
    }
    if has("express") || has("fastify") || has("hono") {
        push(stacks, "Node.js Backend");
    }
}

fn detect_stacks(root: &Path, scan: &mut ProjectScan) {
    let mut stacks: Vec<String> = Vec::new();
    let push = |stacks: &mut Vec<String>, label: &str| {
        if !stacks.iter().any(|s| s == label) {
            stacks.push(label.to_string());
        }
    };

    // Root package.json: bounded lossy prefix parse of dependency keys only.
    let root_pkg = root.join("package.json");
    let root_pkg_exists = is_real_file(&root_pkg);
    if root_pkg_exists {
        if let Some(content) = read_text_lossy_prefix(&root_pkg, 1024 * 1024) {
            let deps = package_dependency_names(&content);
            stacks_from_deps(&deps, &mut stacks);
        }
    }

    // Monorepo fallback: one level under apps/ and packages/ (bounded).
    if stacks.is_empty() {
        let mut checked = 0usize;
        for parent in ["apps", "packages"] {
            let parent_dir = root.join(parent);
            if !is_real_dir(&parent_dir) {
                continue;
            }
            let Ok(entries) = fs::read_dir(&parent_dir) else {
                continue;
            };
            let mut dirs: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| is_real_dir(p))
                .collect();
            dirs.sort();
            for dir in dirs {
                if checked >= 32 {
                    break;
                }
                checked += 1;
                let pkg = dir.join("package.json");
                if is_real_file(&pkg) {
                    if let Some(content) = read_text_lossy_prefix(&pkg, 1024 * 1024) {
                        let deps = package_dependency_names(&content);
                        stacks_from_deps(&deps, &mut stacks);
                    }
                }
            }
        }
    }

    // Config-file and directory evidence (nofollow + is-file/is-dir),
    // independent of package.json presence.
    if is_real_file(&root.join("angular.json")) {
        push(&mut stacks, "Angular (Web)");
    }
    if any_real_file(
        root,
        &["astro.config.js", "astro.config.mjs", "astro.config.ts", "astro.config.cjs"],
    ) {
        push(&mut stacks, "Astro (Web)");
    }
    if any_real_file(root, &["nuxt.config.js", "nuxt.config.ts", "nuxt.config.mjs"]) {
        push(&mut stacks, "Nuxt (Web)");
    }
    if is_real_dir(&root.join("src-tauri")) {
        push(&mut stacks, "Tauri");
    }

    // Extension evidence fallback.
    let ext = |e: &str| scan.by_extension.contains_key(e);
    if ext(".vue") {
        push(&mut stacks, "Vue (Web)");
    }
    if ext(".svelte") && !stacks.iter().any(|s| s.contains("Svelte")) {
        push(&mut stacks, "Svelte (Web)");
    }
    if ext(".astro") {
        push(&mut stacks, "Astro (Web)");
    }
    if (ext(".tsx") || ext(".jsx")) && !stacks.iter().any(|s| s.contains("React")) {
        push(&mut stacks, "JSX/TSX (Web)");
    }

    if stacks.is_empty() && root_pkg_exists {
        stacks.push("JavaScript/TypeScript".to_string());
    }

    if is_real_file(&root.join("Cargo.toml")) && !stacks.iter().any(|s| s.contains("Tauri")) {
        stacks.push("Rust".to_string());
    }
    if is_real_file(&root.join("requirements.txt")) || is_real_file(&root.join("pyproject.toml")) {
        let mut py_label = "Python".to_string();
        if let Some(req) = read_text_bounded(&root.join("requirements.txt"), 128 * 1024)
            .or_else(|| read_text_bounded(&root.join("pyproject.toml"), 128 * 1024))
        {
            let lower = req.to_ascii_lowercase();
            if lower.contains("pyqt") || lower.contains("pyside") || lower.contains("tkinter") {
                py_label = "Python Desktop (Qt/Tk)".to_string();
            } else if lower.contains("fastapi") || lower.contains("flask") || lower.contains("django")
            {
                py_label = "Python Web Backend".to_string();
            }
        }
        stacks.push(py_label);
    }
    if is_real_file(&root.join("go.mod")) {
        stacks.push("Go".to_string());
    }
    if is_real_file(&root.join("CMakeLists.txt"))
        || scan.by_extension.contains_key(".c")
        || scan.by_extension.contains_key(".cpp")
    {
        stacks.push("C/C++".to_string());
    }
    if scan.by_extension.contains_key(".cs") {
        stacks.push("C#/.NET".to_string());
    }
    if !scan.html_files.is_empty() && stacks.is_empty() {
        stacks.push("Static HTML/CSS/JS (Web)".to_string());
    }
    if stacks.is_empty() {
        stacks.push("Unknown / Mixed".to_string());
    }

    scan.detected_stacks = stacks;
}

fn recommend_frameworks(scan: &mut ProjectScan) {
    let mut rec: Vec<String> = Vec::new();
    let joined = scan.detected_stacks.join(" ").to_ascii_lowercase();

    if joined.contains("electron") {
        rec.push("tauri".to_string());
        rec.push("dioxus".to_string());
    } else if joined.contains("desktop") || joined.contains("c/c++") || joined.contains("c#") {
        rec.push("egui".to_string());
        rec.push("iced".to_string());
        rec.push("slint".to_string());
    }

    if joined.contains("react")
        || joined.contains("next")
        || joined.contains("vue")
        || joined.contains("svelte")
        || joined.contains("angular")
        || joined.contains("astro")
        || joined.contains("nuxt")
        || joined.contains("jsx")
        || joined.contains("html")
    {
        push_unique(&mut rec, "dioxus");
        push_unique(&mut rec, "leptos");
        push_unique(&mut rec, "yew");
    }

    if joined.contains("backend") || joined.contains("go") || joined.contains("python web") {
        push_unique(&mut rec, "axum");
    }

    if rec.is_empty() {
        rec.push("dioxus".to_string());
        rec.push("egui".to_string());
        rec.push("axum".to_string());
    }

    scan.recommended_frameworks = rec;
}

fn push_unique(vec: &mut Vec<String>, item: &str) {
    if !vec.iter().any(|x| x == item) {
        vec.push(item.to_string());
    }
}

fn sanitize_workspace_pattern(raw: &str) -> Option<(bool, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 256 || trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    let (negated, body) = match trimmed.strip_prefix('!') {
        Some(rest) => (true, rest.trim()),
        None => (false, trimmed),
    };
    if body.is_empty() || body.contains('\\') {
        return None;
    }
    let mut pat = body;
    while let Some(rest) = pat.strip_prefix("./") {
        pat = rest;
    }
    let pat = pat.trim_end_matches('/');
    if pat.is_empty() || pat.starts_with('/') {
        return None;
    }
    let bytes = pat.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return None;
    }
    if pat.split('/').any(|seg| seg.is_empty() || seg == "." || seg == "..") {
        return None;
    }
    if pat.matches("**").count() > 4 {
        return None;
    }
    Some((negated, pat.to_string()))
}

fn strip_yaml_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
                continue;
            }
            if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        match c {
            '"' => in_double = true,
            '\'' => in_single = true,
            '#' => {
                let prev_ws = i == 0
                    || line[..i]
                        .chars()
                        .next_back()
                        .map(|p| p == ' ' || p == '\t')
                        .unwrap_or(true);
                if prev_ws {
                    return &line[..i];
                }
            }
            _ => {}
        }
    }
    line
}

fn unquote_yaml_scalar(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix('\'') {
        let inner = rest.strip_suffix('\'')?;
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    let _ = chars.next();
                    out.push('\'');
                } else {
                    return None;
                }
            } else {
                out.push(c);
            }
        }
        return Some(out);
    }
    if let Some(rest) = s.strip_prefix('"') {
        let inner = rest.strip_suffix('"')?;
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => return None,
                }
            } else if c == '"' {
                return None;
            } else {
                out.push(c);
            }
        }
        return Some(out);
    }
    Some(s.to_string())
}

fn split_yaml_flow_items(inner: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut start = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (i, c) in inner.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        match c {
            '"' => in_double = true,
            '\'' => in_single = true,
            ',' => {
                items.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    items.push(&inner[start..]);
    items
}

fn parse_pnpm_workspace_yaml(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_packages = false;
    for raw_line in text.lines().take(2_000) {
        let stripped = strip_yaml_comment(raw_line);
        let trimmed = stripped.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = stripped.len() - stripped.trim_start_matches([' ', '\t']).len();
        if indent == 0 {
            if let Some(rest) = trimmed.strip_prefix("packages:") {
                if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
                    in_packages = false;
                    continue;
                }
                in_packages = true;
                let rest = rest.trim();
                // Inline flow array: packages: ["apps/*", "packages/*"]
                if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    for item in split_yaml_flow_items(inner) {
                        if let Some(val) = unquote_yaml_scalar(item) {
                            if !val.is_empty() && out.len() < MAX_WORKSPACE_PATTERNS {
                                out.push(val);
                            }
                        }
                    }
                    in_packages = false;
                }
                continue;
            } else {
                in_packages = false;
            }
        }
        if in_packages {
            if let Some(item) = trimmed.strip_prefix('-') {
                if !item.is_empty() && !item.starts_with([' ', '\t']) {
                    continue;
                }
                if let Some(val) = unquote_yaml_scalar(item) {
                    if !val.is_empty() && out.len() < MAX_WORKSPACE_PATTERNS {
                        out.push(val);
                    }
                }
            } else if indent == 0 {
                in_packages = false;
            }
        }
    }
    out
}

fn parse_npm_workspaces_json(text: &str) -> Option<Vec<String>> {
    let val = json::parse(text).ok()?;
    let ws = val.get("workspaces")?;
    let arr = match ws {
        json::Value::Array(items) => items,
        json::Value::Object(_) => match ws.get("packages")? {
            json::Value::Array(items) => items,
            _ => return None,
        },
        _ => return None,
    };
    let mut out = Vec::new();
    for item in arr.iter().take(MAX_WORKSPACE_PATTERNS) {
        if let Some(s) = item.as_str() {
            out.push(s.to_string());
        }
    }
    Some(out)
}

fn read_member_pkg_info(pkg_path: &Path) -> (Option<String>, Vec<(String, String)>) {
    let Some(content) = read_text_bounded(pkg_path, MAX_WORKSPACE_MANIFEST_BYTES)
        .or_else(|| read_text_lossy_prefix(pkg_path, MAX_WORKSPACE_MANIFEST_BYTES))
    else {
        return (None, Vec::new());
    };
    if let Ok(val) = json::parse(&content) {
        let name = val
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty() && s.len() <= 214 && !s.chars().any(|c| c.is_control()))
            .map(|s| s.to_string());
        let mut deps = Vec::new();
        for key in [
            "dependencies",
            "devDependencies",
            "peerDependencies",
            "optionalDependencies",
        ] {
            if let Some(json::Value::Object(entries)) = val.get(key) {
                for (dep_name, dep_val) in entries {
                    let spec = dep_val.as_str().unwrap_or("").to_string();
                    deps.push((dep_name.clone(), spec));
                }
            }
        }
        return (name, deps);
    }
    let deps = package_dependency_names(&content)
        .into_iter()
        .map(|d| (d, String::new()))
        .collect();
    (None, deps)
}

fn classify_member_role(member_dir: &Path, stacks: &[String]) -> MemberRole {
    let joined = stacks.join(" ").to_ascii_lowercase();
    if joined.contains("electron") || joined.contains("tauri") || joined.contains("desktop") {
        return MemberRole::DesktopShell;
    }
    if joined.contains("react")
        || joined.contains("next")
        || joined.contains("vue")
        || joined.contains("nuxt")
        || joined.contains("svelte")
        || joined.contains("angular")
        || joined.contains("astro")
        || joined.contains("vite")
        || is_real_file(&member_dir.join("index.html"))
    {
        return MemberRole::WebFrontend;
    }
    if joined.contains("backend") || joined.contains("go") || joined.contains("python web") {
        return MemberRole::BackendApi;
    }
    MemberRole::SharedLib
}

fn discover_workspace(root: &Path, exclude: &[String], scan: &mut ProjectScan) {
    let pnpm_path = root.join("pnpm-workspace.yaml");
    let root_pkg_path = root.join("package.json");

    let (kind, raw_patterns) = if is_real_file(&pnpm_path) {
        let Some(text) = read_text_bounded(&pnpm_path, MAX_WORKSPACE_MANIFEST_BYTES) else {
            return;
        };
        let pats = parse_pnpm_workspace_yaml(&text);
        if pats.is_empty() {
            return;
        }
        (WorkspaceKind::Pnpm, pats)
    } else if is_real_file(&root_pkg_path) {
        let Some(text) = read_text_bounded(&root_pkg_path, MAX_WORKSPACE_MANIFEST_BYTES) else {
            return;
        };
        let Some(pats) = parse_npm_workspaces_json(&text) else {
            return;
        };
        if pats.is_empty() {
            return;
        }
        (WorkspaceKind::Npm, pats)
    } else {
        return;
    };

    let mut ordered_pats: Vec<(bool, String)> = Vec::new();
    let mut has_positive = false;
    for raw in &raw_patterns {
        if let Some((negated, pat)) = sanitize_workspace_pattern(raw) {
            if !negated {
                has_positive = true;
            }
            ordered_pats.push((negated, pat));
        }
    }
    if !has_positive {
        return;
    }

    let orchestrator = if is_real_file(&root.join("turbo.json")) {
        Some(WorkspaceOrchestrator::Turbo)
    } else if is_real_file(&root.join("nx.json")) {
        Some(WorkspaceOrchestrator::Nx)
    } else {
        None
    };

    // Bounded breadth-first walk up to MAX_WORKSPACE_DEPTH without following symlinks/reparse points.
    let mut queue: std::collections::VecDeque<(PathBuf, String, usize)> =
        std::collections::VecDeque::new();
    queue.push_back((root.to_path_buf(), String::new(), 0));
    let mut visited_dirs = 0usize;
    let mut hit_dir_limit = false;
    let mut matched: Vec<(String, PathBuf)> = Vec::new();

    while let Some((dir, rel, depth)) = queue.pop_front() {
        if visited_dirs >= MAX_WORKSPACE_DIRS_VISITED {
            hit_dir_limit = true;
            break;
        }
        visited_dirs += 1;

        if !rel.is_empty() {
            if config::is_excluded(&rel, exclude)
                || config::is_excluded(&format!("{rel}/package.json"), exclude)
            {
                continue;
            }
            let mut is_included = false;
            for (negated, pat) in &ordered_pats {
                if config::glob_match(pat, &rel) {
                    is_included = !*negated;
                }
            }
            if is_included && is_real_file(&dir.join("package.json")) {
                matched.push((rel.clone(), dir.clone()));
            }
        }

        if depth >= MAX_WORKSPACE_DEPTH {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut child_dirs: Vec<(String, PathBuf)> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if is_reparse_or_symlink(&meta) || !meta.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if safety::is_ignored_dir(&name) || name == ".git" || name == "node_modules" {
                continue;
            }
            let child_rel = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            child_dirs.push((child_rel, path));
        }
        child_dirs.sort_by(|a, b| a.0.cmp(&b.0));
        for (child_rel, child_path) in child_dirs {
            queue.push_back((child_path, child_rel, depth + 1));
        }
    }

    matched.sort_by(|a, b| a.0.cmp(&b.0));
    matched.dedup_by(|a, b| a.0 == b.0);

    let mut truncated = false;
    if hit_dir_limit {
        truncated = true;
        scan.warnings.push(format!(
            "workspace discovery truncated after visiting {MAX_WORKSPACE_DIRS_VISITED} directories (MAX_WORKSPACE_DIRS_VISITED)"
        ));
    }
    if matched.len() > MAX_WORKSPACE_MEMBERS {
        matched.truncate(MAX_WORKSPACE_MEMBERS);
        truncated = true;
        scan.warnings.push(format!(
            "workspace discovery truncated to {MAX_WORKSPACE_MEMBERS} members (MAX_WORKSPACE_MEMBERS)"
        ));
    }

    let mut raw_members: Vec<(WorkspaceMember, Vec<(String, String)>)> = Vec::new();
    for (rel_path, dir) in matched {
        let (package_name, dep_pairs) = read_member_pkg_info(&dir.join("package.json"));
        let dep_names: Vec<String> = dep_pairs.iter().map(|(n, _)| n.clone()).collect();
        let mut stacks = Vec::new();
        stacks_from_deps(&dep_names, &mut stacks);
        if is_real_file(&dir.join("angular.json")) {
            push_unique(&mut stacks, "Angular (Web)");
        }
        if any_real_file(
            &dir,
            &["astro.config.js", "astro.config.mjs", "astro.config.ts", "astro.config.cjs"],
        ) {
            push_unique(&mut stacks, "Astro (Web)");
        }
        if any_real_file(&dir, &["nuxt.config.js", "nuxt.config.ts", "nuxt.config.mjs"]) {
            push_unique(&mut stacks, "Nuxt (Web)");
        }
        if is_real_dir(&dir.join("src-tauri")) {
            push_unique(&mut stacks, "Tauri");
        }
        if is_real_file(&dir.join("go.mod")) {
            push_unique(&mut stacks, "Go");
        }
        if stacks.is_empty() {
            push_unique(&mut stacks, "JavaScript/TypeScript");
        }
        let role = classify_member_role(&dir, &stacks);
        raw_members.push((
            WorkspaceMember {
                rel_path,
                package_name,
                role,
                detected_stacks: stacks,
                internal_deps: Vec::new(),
            },
            dep_pairs,
        ));
    }

    // Resolve sibling internal dependencies across discovered members.
    let known_pkgs: std::collections::HashSet<String> = raw_members
        .iter()
        .filter_map(|(m, _)| m.package_name.clone())
        .collect();
    let mut members = Vec::with_capacity(raw_members.len());
    for (mut member, dep_pairs) in raw_members {
        let mut internal = Vec::new();
        for (dep_name, _dep_spec) in dep_pairs {
            let is_self = member.package_name.as_deref() == Some(dep_name.as_str());
            if is_self {
                continue;
            }
            if known_pkgs.contains(&dep_name) {
                push_unique(&mut internal, &dep_name);
            }
        }
        internal.sort();
        member.internal_deps = internal;
        members.push(member);
    }

    scan.workspace = Some(WorkspaceMetadata {
        kind,
        orchestrator,
        members,
        truncated,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn detects_react_and_skips_node_modules() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rustport_scan_{nanos}"));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        fs::write(dir.join("package.json"), r#"{"dependencies":{"react":"19.0.0"}}"#).unwrap();
        fs::write(dir.join("index.html"), "<html><body><h1>Hi</h1></body></html>").unwrap();
        fs::write(dir.join("src/style.css"), "body { color: #000; }").unwrap();
        fs::write(dir.join("node_modules/pkg/index.js"), "ignored").unwrap();

        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir);

        assert!(scan.detected_stacks.iter().any(|s| s.contains("React")));
        assert_eq!(scan.html_files, vec!["index.html"]);
        assert_eq!(scan.css_files, vec!["src/style.css"]);
        assert_eq!(scan.total_files, 3);
        assert!(scan.skipped_dirs >= 1);
    }

    #[test]
    fn dogfood_media_and_public_data_are_assets_rest_accounted() {
        // Real-project shapes: public videos, robots/sitemap, lottie JSON
        // under src/assets, plus config files that must stay accounted.
        let dir = fixture_dir("dogfood_assets");
        for rel in [
            "public/loading.mp4",
            "public/loading.webm",
            "public/robots.txt",
            "public/sitemap.xml",
            "public/index.md",
            "src/assets/anim.json",
            "package.json",
            "tsconfig.json",
            "README.md",
        ] {
            let path = dir.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "x").unwrap();
        }
        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir);
        for asset in [
            "public/loading.mp4",
            "public/loading.webm",
            "public/robots.txt",
            "public/sitemap.xml",
            "public/index.md",
            "src/assets/anim.json",
        ] {
            assert!(scan.asset_files.iter().any(|f| f == asset), "{asset}: {:?}", scan.asset_files);
        }
        assert_eq!(
            scan.other_files,
            vec!["README.md", "package.json", "tsconfig.json"]
        );
        let accounted = scan.html_files.len()
            + scan.jsx_files.len()
            + scan.sfc_files.len()
            + scan.css_files.len()
            + scan.asset_files.len()
            + scan.code_files.len()
            + scan.other_files.len();
        assert_eq!(accounted, scan.total_files);
    }

    fn fixture_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("rustport-scanner-tests")
            .join(format!("{label}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detects_angular_astro_nuxt_sveltekit() {
        type StackCase<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a str);
        let cases: &[StackCase<'_>] = &[
            (
                "angular_pkg",
                &[("package.json", r#"{"dependencies":{"@angular/core":"19.0.0"}}"#)],
                "Angular (Web)",
            ),
            (
                "angular_json",
                &[("angular.json", "{}"), ("src/main.ts", "bootstrap();")],
                "Angular (Web)",
            ),
            (
                "astro_pkg",
                &[("package.json", r#"{"dependencies":{"astro":"5.0.0"}}"#)],
                "Astro (Web)",
            ),
            (
                "astro_config",
                &[("astro.config.mjs", "export default {};")],
                "Astro (Web)",
            ),
            (
                "nuxt_pkg",
                &[("package.json", r#"{"dependencies":{"nuxt":"3.0.0","vue":"3.5.0"}}"#)],
                "Nuxt (Web)",
            ),
            (
                "nuxt_config",
                &[("nuxt.config.ts", "export default {};")],
                "Nuxt (Web)",
            ),
            (
                "sveltekit",
                &[("package.json", r#"{"devDependencies":{"@sveltejs/kit":"2.0.0","svelte":"5.0.0"}}"#)],
                "SvelteKit (Web)",
            ),
        ];
        for (label, files, expected) in cases {
            let dir = fixture_dir(label);
            for (rel, content) in *files {
                let full = dir.join(rel);
                if let Some(parent) = full.parent() {
                    fs::create_dir_all(parent).unwrap();
                }
                fs::write(full, content).unwrap();
            }
            let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
            let _ = fs::remove_dir_all(&dir);
            assert!(
                scan.detected_stacks.iter().any(|s| s == expected),
                "[{label}] expected {expected} in {:?}",
                scan.detected_stacks
            );
            assert!(
                scan.recommended_frameworks.iter().any(|r| r == "dioxus"),
                "[{label}] expected web framework recommendation in {:?}",
                scan.recommended_frameworks
            );
        }
    }

    #[test]
    fn truncates_unbounded_empty_dir_trees() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rustport_emptydirs_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        for i in 0..10 {
            fs::create_dir_all(dir.join(format!("empty_{i}"))).unwrap();
        }
        let limits = SafetyLimits {
            max_files: 1,
            ..SafetyLimits::default()
        };
        let scan = scan_project(&dir, &limits).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert!(scan.truncated);
    }

    #[cfg(unix)]
    #[test]
    fn skips_symlinked_manifest_files() {
        let base = fixture_dir("symlink_manifest");
        let external = base.join("external_pkg.json");
        let src = base.join("app");
        fs::create_dir_all(&src).unwrap();
        fs::write(&external, r#"{"dependencies":{"react":"19.0.0"}}"#).unwrap();
        std::os::unix::fs::symlink(&external, src.join("package.json")).unwrap();

        let scan = scan_project(&src, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&base);
        assert!(
            !scan.detected_stacks.iter().any(|s| s.contains("React")),
            "symlinked package.json must not influence stack detection: {:?}",
            scan.detected_stacks
        );
    }
    #[test]
    fn keywords_and_scripts_do_not_trigger_detection() {
        let dir = fixture_dir("keywords_fp");
        fs::write(
            dir.join("package.json"),
            r#"{"name":"x","keywords":["vue","astro","nuxt","react"],"scripts":{"dev":"next"},"dependencies":{"left-pad":"1.0.0"}}"#,
        )
        .unwrap();
        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(scan.detected_stacks, vec!["JavaScript/TypeScript".to_string()]);
    }

    #[test]
    fn extension_and_tauri_dir_fallbacks() {
        let vue = fixture_dir("vue_only");
        fs::write(vue.join("App.vue"), "<template><p>hi</p></template>").unwrap();
        let scan = scan_project(&vue, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&vue);
        assert!(scan.detected_stacks.iter().any(|s| s == "Vue (Web)"), "{:?}", scan.detected_stacks);

        let tauri = fixture_dir("tauri_dir");
        fs::create_dir_all(tauri.join("src-tauri")).unwrap();
        fs::write(tauri.join("index.html"), "<html></html>").unwrap();
        let scan = scan_project(&tauri, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&tauri);
        assert!(scan.detected_stacks.iter().any(|s| s == "Tauri"), "{:?}", scan.detected_stacks);
    }

    #[test]
    fn monorepo_one_level_detection() {
        let dir = fixture_dir("monorepo");
        fs::create_dir_all(dir.join("apps/web")).unwrap();
        fs::write(
            dir.join("apps/web/package.json"),
            r#"{"dependencies":{"react":"19.0.0","next":"15.0.0"}}"#,
        )
        .unwrap();
        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert!(scan.detected_stacks.iter().any(|s| s.contains("React")), "{:?}", scan.detected_stacks);
        assert!(scan.detected_stacks.iter().any(|s| s.contains("Next")), "{:?}", scan.detected_stacks);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_or_dir_config_does_not_trigger() {
        let dir = fixture_dir("config_symlink");
        std::os::unix::fs::symlink("/etc/passwd", dir.join("astro.config.mjs")).unwrap();
        fs::create_dir_all(dir.join("nuxt.config.ts")).unwrap();
        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert!(!scan.detected_stacks.iter().any(|s| s.contains("Astro")), "{:?}", scan.detected_stacks);
        assert!(!scan.detected_stacks.iter().any(|s| s.contains("Nuxt")), "{:?}", scan.detected_stacks);
    }

    #[test]
    fn oversized_and_invalid_utf8_package_json_degrade_gracefully() {
        let dir = fixture_dir("big_pkg");
        let mut content = String::from(r#"{"dependencies":{"react":"19.0.0"},"pad":""#);
        content.push_str(&"x".repeat(300 * 1024));
        content.push_str(r#""}"#);
        fs::write(dir.join("package.json"), content).unwrap();
        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert!(scan.detected_stacks.iter().any(|s| s.contains("React")), "{:?}", scan.detected_stacks);

        let dir2 = fixture_dir("utf8_pkg");
        let mut bytes = br#"{"dependencies":{"vue":"3.0.0"},"bad":""#.to_vec();
        bytes.extend_from_slice(&[0xe9, 0xff]);
        bytes.extend_from_slice(br#""}"#);
        fs::write(dir2.join("package.json"), bytes).unwrap();
        let scan = scan_project(&dir2, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir2);
        assert!(scan.detected_stacks.iter().any(|s| s.contains("Vue")), "{:?}", scan.detected_stacks);
    }

    #[test]
    fn excluded_files_reported_not_counted() {
        let dir = fixture_dir("excluded");
        fs::create_dir_all(dir.join("src/gen")).unwrap();
        fs::write(dir.join("index.html"), "<html></html>").unwrap();
        fs::write(dir.join("debug.log"), "x").unwrap();
        fs::write(dir.join("src/gen/page.tsx"), "export default () => <p/>;").unwrap();
        let scan = scan_project_with_config(
            &dir,
            &SafetyLimits::default(),
            &["*.log".to_string(), "src/gen".to_string()],
            &["unknown config key 'x' ignored".to_string()],
        )
        .unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(scan.excluded_files, vec!["debug.log", "src/gen/page.tsx"]);
        assert_eq!(scan.total_files, 1);
        assert_eq!(scan.html_files, vec!["index.html"]);
        assert!(scan.to_json().contains("\"excluded_files\""));
        assert!(scan.to_json().contains("unknown config key"));
    }

    #[test]
    fn discovers_pnpm_workspace_with_turbo_classification_and_internal_deps() {
        let dir = fixture_dir("pnpm_ws");
        fs::write(
            dir.join("pnpm-workspace.yaml"),
            "packages:\n  - 'apps/*'\n  - 'packages/*'\n  - '!packages/ignored'\n",
        )
        .unwrap();
        fs::write(dir.join("turbo.json"), r#"{"pipeline":{}}"#).unwrap();

        for (rel, pkg_json) in [
            (
                "apps/web",
                r#"{"name":"@acme/web","dependencies":{"react":"19.0.0","@acme/shared":"workspace:*"}}"#,
            ),
            (
                "apps/api",
                r#"{"name":"@acme/api","dependencies":{"express":"4.19.0","@acme/shared":"workspace:^"}}"#,
            ),
            (
                "apps/desktop",
                r#"{"name":"@acme/desktop","dependencies":{"electron":"33.0.0","@acme/shared":"1.0.0"}}"#,
            ),
            (
                "packages/shared",
                r#"{"name":"@acme/shared","version":"1.0.0"}"#,
            ),
            (
                "packages/ignored",
                r#"{"name":"@acme/ignored"}"#,
            ),
        ] {
            fs::create_dir_all(dir.join(rel)).unwrap();
            fs::write(dir.join(rel).join("package.json"), pkg_json).unwrap();
        }

        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir);

        let ws = scan.workspace.as_ref().expect("workspace metadata expected");
        assert_eq!(ws.kind, WorkspaceKind::Pnpm);
        assert_eq!(ws.orchestrator, Some(WorkspaceOrchestrator::Turbo));
        assert!(!ws.truncated);
        let paths: Vec<&str> = ws.members.iter().map(|m| m.rel_path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["apps/api", "apps/desktop", "apps/web", "packages/shared"]
        );
        assert_eq!(ws.members[0].role, MemberRole::BackendApi);
        assert_eq!(ws.members[0].internal_deps, vec!["@acme/shared"]);
        assert_eq!(ws.members[1].role, MemberRole::DesktopShell);
        assert_eq!(ws.members[1].internal_deps, vec!["@acme/shared"]);
        assert_eq!(ws.members[2].role, MemberRole::WebFrontend);
        assert_eq!(ws.members[2].internal_deps, vec!["@acme/shared"]);
        assert_eq!(ws.members[3].role, MemberRole::SharedLib);
        assert!(ws.members[3].internal_deps.is_empty());

        let json_out = scan.to_json();
        assert!(json_out.contains("\"workspace\":"), "{json_out}");
        assert!(json_out.contains("\"kind\": \"pnpm\""), "{json_out}");
        assert!(json_out.contains("\"orchestrator\": \"turbo\""), "{json_out}");
        let parsed = json::parse(&json_out).expect("scan --json must remain valid JSON");
        assert!(parsed.get("workspace").is_some());
    }

    #[test]
    fn discovers_npm_workspaces_object_form_with_nx_orchestrator() {
        let dir = fixture_dir("npm_ws_obj");
        fs::write(
            dir.join("package.json"),
            r#"{"name":"root","workspaces":{"packages":["packages/*"]}}"#,
        )
        .unwrap();
        fs::write(dir.join("nx.json"), r#"{}"#).unwrap();
        fs::create_dir_all(dir.join("packages/ui")).unwrap();
        fs::write(
            dir.join("packages/ui/package.json"),
            r#"{"name":"@scope/ui","dependencies":{"vue":"3.5.0"}}"#,
        )
        .unwrap();

        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir);

        let ws = scan.workspace.as_ref().expect("npm workspace expected");
        assert_eq!(ws.kind, WorkspaceKind::Npm);
        assert_eq!(ws.orchestrator, Some(WorkspaceOrchestrator::Nx));
        assert_eq!(ws.members.len(), 1);
        assert_eq!(ws.members[0].rel_path, "packages/ui");
        assert_eq!(ws.members[0].role, MemberRole::WebFrontend);
    }

    #[test]
    fn workspace_discovery_truncates_deterministically_at_64_members() {
        let dir = fixture_dir("ws_trunc_64");
        fs::write(
            dir.join("package.json"),
            r#"{"name":"big","workspaces":["packages/*"]}"#,
        )
        .unwrap();
        for i in 0..70 {
            let rel = format!("packages/pkg_{i:03}");
            fs::create_dir_all(dir.join(&rel)).unwrap();
            fs::write(
                dir.join(&rel).join("package.json"),
                format!(r#"{{"name":"pkg_{i:03}"}}"#),
            )
            .unwrap();
        }
        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir);

        let ws = scan.workspace.as_ref().expect("workspace expected");
        assert!(ws.truncated);
        assert_eq!(ws.members.len(), MAX_WORKSPACE_MEMBERS);
        assert_eq!(ws.members[0].rel_path, "packages/pkg_000");
        assert_eq!(ws.members[63].rel_path, "packages/pkg_063");
        assert!(
            scan.warnings.iter().any(|w| w.contains("64") && w.contains("truncated")),
            "{:?}",
            scan.warnings
        );
    }

    #[cfg(unix)]
    #[test]
    fn workspace_discovery_skips_symlinked_members_and_traversal_patterns() {
        let base = fixture_dir("ws_symlink");
        let outside = base.join("outside_pkg");
        let repo = base.join("repo");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("package.json"), r#"{"name":"evil"}"#).unwrap();
        fs::create_dir_all(repo.join("packages/good")).unwrap();
        fs::write(repo.join("packages/good/package.json"), r#"{"name":"good"}"#).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("packages/linked")).unwrap();
        fs::write(
            repo.join("package.json"),
            r#"{"workspaces":["packages/*","../outside_pkg"]}"#,
        )
        .unwrap();

        let scan = scan_project(&repo, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&base);

        let ws = scan.workspace.as_ref().expect("workspace expected");
        let paths: Vec<&str> = ws.members.iter().map(|m| m.rel_path.as_str()).collect();
        assert_eq!(paths, vec!["packages/good"]);
    }

    #[test]
    fn pnpm_yaml_parser_strict_syntax_and_last_match_wins_negation() {
        let yaml = r#"
packages:foo
packages:
  - 'packages/*'
  - '!packages/tmp'
  - 'packages/tmp'
  -foo
"#;
        let pats = parse_pnpm_workspace_yaml(yaml);
        assert_eq!(pats, vec!["packages/*", "!packages/tmp", "packages/tmp"]);

        let flow = r#"packages: ["apps/a,b", 'packages/*'] # trailing comment"#;
        let flow_pats = parse_pnpm_workspace_yaml(flow);
        assert_eq!(flow_pats, vec!["apps/a,b", "packages/*"]);

        let dir = fixture_dir("pnpm_last_match_wins");
        fs::write(dir.join("pnpm-workspace.yaml"), yaml).unwrap();
        fs::create_dir_all(dir.join("packages/tmp")).unwrap();
        fs::write(
            dir.join("packages/tmp/package.json"),
            r#"{"name":"@acme/tmp"}"#,
        )
        .unwrap();
        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let _ = fs::remove_dir_all(&dir);
        let ws = scan.workspace.as_ref().expect("workspace expected");
        assert_eq!(ws.members.len(), 1);
        assert_eq!(ws.members[0].rel_path, "packages/tmp");
    }

#[test]
    fn workspace_discovery_respects_exclude_and_rejects_adjacent_single_quoted_yaml() {
        assert_eq!(unquote_yaml_scalar("'a' 'b'"), None);
        assert_eq!(unquote_yaml_scalar("'it''s'"), Some("it's".to_string()));

        let dir = fixture_dir("ws_exclude_filter");
        fs::write(
            dir.join("package.json"),
            r#"{"name":"root","workspaces":["packages/*"]}"#,
        )
        .unwrap();
        for rel in ["packages/keep", "packages/legacy"] {
            fs::create_dir_all(dir.join(rel)).unwrap();
            fs::write(
                dir.join(rel).join("package.json"),
                format!(r#"{{"name":"{}"}}"#, rel.replace('/', "_")),
            )
            .unwrap();
        }
        let scan = scan_project_with_config(
            &dir,
            &SafetyLimits::default(),
            &["packages/legacy/**".to_string()],
            &[],
        )
        .unwrap();
        let _ = fs::remove_dir_all(&dir);
        let ws = scan.workspace.as_ref().expect("workspace expected");
        let paths: Vec<&str> = ws.members.iter().map(|m| m.rel_path.as_str()).collect();
        assert_eq!(paths, vec!["packages/keep"]);
    }
}
