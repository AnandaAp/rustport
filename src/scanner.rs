//! Read-only project scanner for Web and Desktop source repositories.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::config;
use crate::json;
use crate::safety::{self, SafetyError, SafetyLimits};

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
                "  \"warnings\": {}\n",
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
    };

    walk_dir(&root, limits, exclude, &mut scan)?;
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

fn is_real_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.is_file() && !m.file_type().is_symlink())
        .unwrap_or(false)
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.is_dir() && !m.file_type().is_symlink())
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
}
