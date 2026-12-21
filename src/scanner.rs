//! Read-only project scanner for Web and Desktop source repositories.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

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
    pub css_files: Vec<String>,
    pub asset_files: Vec<String>,
    pub code_files: Vec<String>,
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
                "  \"css_files\": {},\n",
                "  \"asset_files\": {},\n",
                "  \"code_files_count\": {}\n",
                "}}"
            ),
            json::escape(&self.root.display().to_string()),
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
            json::string_array(&self.css_files),
            json::string_array(&self.asset_files),
            self.code_files.len(),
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
        out.push_str(&format!("CSS files   : {}\n", self.css_files.len()));
        out.push_str(&format!("Assets      : {}\n", self.asset_files.len()));
        out.push_str(&format!("Code files  : {}\n", self.code_files.len()));
        if !self.by_extension.is_empty() {
            out.push_str("Extensions  :\n");
            for (ext, count) in &self.by_extension {
                out.push_str(&format!("  {ext}: {count}\n"));
            }
        }
        out
    }

}

pub fn scan_project(source: &Path, limits: &SafetyLimits) -> Result<ProjectScan, SafetyError> {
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
        css_files: Vec::new(),
        asset_files: Vec::new(),
        code_files: Vec::new(),
    };

    walk_dir(&root, limits, &mut scan)?;
    detect_stacks(&root, &mut scan);
    recommend_frameworks(&mut scan);

    scan.html_files.sort();
    scan.jsx_files.sort();
    scan.css_files.sort();
    scan.asset_files.sort();
    scan.code_files.sort();

    Ok(scan)
}

fn walk_dir(
    root: &Path,
    limits: &SafetyLimits,
    scan: &mut ProjectScan,
) -> Result<(), SafetyError> {
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    let max_dirs = limits.max_files.saturating_mul(4).max(1);
    let mut visited_dirs: usize = 0;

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

        let mut sorted_entries: Vec<fs::DirEntry> = entries.filter_map(Result::ok).collect();
        sorted_entries.sort_by_key(|e| e.file_name());

        for entry in sorted_entries {
            if scan.total_files >= limits.max_files || scan.total_bytes >= limits.max_bytes {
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
                Ok(r) => r.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };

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
                ".png" | ".jpg" | ".jpeg" | ".gif" | ".svg" | ".webp" | ".ico" | ".woff"
                | ".woff2" | ".ttf" | ".otf" => scan.asset_files.push(rel),
                ".jsx" | ".tsx" => {
                    // Convertible markup, but component logic still needs manual porting.
                    scan.jsx_files.push(rel.clone());
                    scan.code_files.push(rel);
                }
                ".js" | ".ts" | ".mjs" | ".cjs" | ".vue" | ".svelte" | ".py"
                | ".go" | ".c" | ".h" | ".cpp" | ".cc" | ".hpp" | ".cs" | ".java" | ".kt"
                | ".php" | ".rb" | ".rs" => scan.code_files.push(rel),
                _ => {}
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

fn detect_stacks(root: &Path, scan: &mut ProjectScan) {
    let mut stacks: Vec<String> = Vec::new();

    let pkg_json = root.join("package.json");
    if let Some(content) = read_text_bounded(&pkg_json, 256 * 1024) {
        let lower = content.to_ascii_lowercase();
        if lower.contains("\"electron\"") {
            stacks.push("Electron (Desktop)".to_string());
        }
        if lower.contains("\"@tauri-apps/") || root.join("src-tauri").exists() {
            stacks.push("Tauri".to_string());
        }
        if lower.contains("\"next\"") {
            stacks.push("Next.js (Web)".to_string());
        }
        if lower.contains("\"react\"") {
            stacks.push("React (Web)".to_string());
        }
        if lower.contains("\"@angular/core\"") || root.join("angular.json").exists() {
            stacks.push("Angular (Web)".to_string());
        }
        if lower.contains("\"astro\"")
            || any_exists(root, &["astro.config.js", "astro.config.mjs", "astro.config.ts", "astro.config.cjs"])
        {
            stacks.push("Astro (Web)".to_string());
        }
        if lower.contains("\"nuxt\"")
            || any_exists(root, &["nuxt.config.js", "nuxt.config.ts", "nuxt.config.mjs"])
        {
            stacks.push("Nuxt (Web)".to_string());
        }
        if lower.contains("\"vue\"") {
            stacks.push("Vue (Web)".to_string());
        }
        if lower.contains("\"@sveltejs/kit\"") {
            stacks.push("SvelteKit (Web)".to_string());
        } else if lower.contains("\"svelte\"") {
            stacks.push("Svelte (Web)".to_string());
        }
        if lower.contains("\"vite\"") {
            stacks.push("Vite (Web)".to_string());
        }
        if lower.contains("\"express\"") || lower.contains("\"fastify\"") || lower.contains("\"hono\"")
        {
            stacks.push("Node.js Backend".to_string());
        }
        if stacks.is_empty() {
            stacks.push("JavaScript/TypeScript".to_string());
        }
    }

    if stacks.is_empty() {
        if root.join("angular.json").exists() {
            stacks.push("Angular (Web)".to_string());
        }
        if any_exists(root, &["astro.config.js", "astro.config.mjs", "astro.config.ts", "astro.config.cjs"]) {
            stacks.push("Astro (Web)".to_string());
        }
        if any_exists(root, &["nuxt.config.js", "nuxt.config.ts", "nuxt.config.mjs"]) {
            stacks.push("Nuxt (Web)".to_string());
        }
    }

    if root.join("Cargo.toml").exists() && !stacks.iter().any(|s| s.contains("Tauri")) {
        stacks.push("Rust".to_string());
    }
    if root.join("requirements.txt").exists() || root.join("pyproject.toml").exists() {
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
    if root.join("go.mod").exists() {
        stacks.push("Go".to_string());
    }
    if root.join("CMakeLists.txt").exists()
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

fn any_exists(root: &Path, names: &[&str]) -> bool {
    names.iter().any(|name| root.join(name).exists())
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
}
