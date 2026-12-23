//! Asset reference extraction, stylesheet heuristics, and guarded asset copying.

use std::fs;
use std::path::Path;

use crate::safety::{self, SafetyError, SafetyLimits};
use crate::scanner::ProjectScan;

use super::PortReport;

/// Heuristic: source markup references classes via class/className or a
/// framework class directive.
pub(super) fn source_has_class(source_text: &str) -> bool {
    ["class=", "className", ":class", "class:", "class:list"]
        .iter()
        .any(|needle| source_text.contains(needle))
}

pub(super) fn read_source_has_class(path: &Path) -> bool {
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
pub(super) fn style_applies(css_source: &str, module_source: &str) -> bool {
    let css_dir = dir_of(css_source);
    if css_dir.is_empty() {
        return true;
    }
    let module_dir = dir_of(module_source);
    module_dir == css_dir || module_dir.starts_with(&format!("{css_dir}/"))
}

/// Read a source text file with a hard cap (nofollow); None on any
/// failure. Used for stylesheet reference scanning.
pub(super) fn read_text_capped(path: &Path, cap: u64) -> Option<String> {
    let mut file = safety::open_file_nofollow(path).ok()?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(&mut file, cap + 1), &mut bytes).ok()?;
    if bytes.len() as u64 > cap {
        return None;
    }
    String::from_utf8(bytes).ok()
}

const ASSET_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "svg", "webp", "avif", "ico", "woff", "woff2",
    "ttf", "otf", "eot", "mp4", "webm", "mov", "m4v", "mp3", "wav", "ogg",
    "oga", "flac", "pdf", "css",
];

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && (bytes[i + 1] as char).is_ascii_hexdigit()
            && (bytes[i + 2] as char).is_ascii_hexdigit()
        {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("0");
            out.push(u8::from_str_radix(hex, 16).unwrap_or(b'%'));
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Resolve a reference string to a source-relative asset path, or None.
/// Handles root-relative (`/logo.png`, also via `public/`), relative
/// (`./`, `../` staying inside the root), query/fragment suffixes, and
/// percent-encoding. External/data/blob references are ignored.
fn resolve_asset_ref(reference: &str, from_rel: &str, scan: &ProjectScan) -> Option<String> {
    let clean = reference.split(['?', '#']).next().unwrap_or("");
    if clean.is_empty()
        || clean.contains("://")
        || clean.starts_with("data:")
        || clean.starts_with("blob:")
        || clean.starts_with("mailto:")
        || clean.starts_with("//")
    {
        return None;
    }
    let decoded = percent_decode(clean);
    let ext = decoded
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if !ASSET_EXTS.contains(&ext.as_str()) {
        return None;
    }
    let known = |rel: &str| {
        scan.asset_files.iter().any(|f| f == rel)
            || scan.css_files.iter().any(|f| f == rel)
            || scan.other_files.iter().any(|f| f == rel)
    };
    let mut candidates: Vec<String> = Vec::new();
    if let Some(root_rel) = decoded.strip_prefix('/') {
        candidates.push(root_rel.to_string());
        candidates.push(format!("public/{root_rel}"));
    } else {
        // Lexically resolve against the referencing file's directory.
        let mut parts: Vec<&str> = dir_of(from_rel)
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        let mut escaped = false;
        for seg in decoded.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        escaped = true;
                        break;
                    }
                }
                s => parts.push(s),
            }
        }
        if escaped {
            return None;
        }
        candidates.push(parts.join("/"));
        candidates.push(decoded.trim_start_matches("./").to_string());
    }
    candidates.into_iter().find(|c| known(c))
}

/// Extract asset references from source text: quoted strings and CSS
/// `url(...)` values that resolve to known asset/css/other files.
/// Returns (original reference, source-relative asset path) pairs.
pub(super) fn extract_asset_refs(
    text: &str,
    from_rel: &str,
    scan: &ProjectScan,
) -> Vec<(String, String)> {
    let mut refs: Vec<(String, String)> = Vec::new();
    let mut consider = |candidate: &str| {
        let candidate = candidate.trim();
        if candidate.is_empty() || candidate.len() > 512 {
            return;
        }
        if let Some(asset) = resolve_asset_ref(candidate, from_rel, scan) {
            let pair = (candidate.to_string(), asset);
            if !refs.contains(&pair) {
                refs.push(pair);
            }
        }
    };
    // Quoted strings.
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' || c == '`' {
            let mut j = i + 1;
            let mut value = String::new();
            while j < chars.len() && chars[j] != c && value.len() <= 512 {
                if chars[j] == '\\' && j + 1 < chars.len() {
                    j += 1;
                }
                value.push(chars[j]);
                j += 1;
            }
            if j < chars.len() {
                consider(&value);
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    // CSS url(...) unquoted values.
    let lower = text.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(pos) = lower[search_from..].find("url(") {
        let start = search_from + pos + 4;
        if let Some(end_rel) = text[start..].find(')') {
            let raw = text[start..start + end_rel].trim().trim_matches(['"', '\'']);
            consider(raw);
            search_from = start + end_rel + 1;
        } else {
            break;
        }
    }
    refs.truncate(512);
    refs
}

pub(super) enum CopyOutcome {
    Copied(u64),
    AlreadyExists,
    ByteCapExceeded,
}

/// Copy one asset with a hard byte cap enforced during the copy, so a
/// file that grows after its metadata check cannot exceed the budget.
/// An over-cap partial copy is removed and reported, never kept.
pub(super) fn copy_asset_guarded(
    out_root: &Path,
    src_path: &Path,
    rel: &Path,
    max_bytes: u64,
    limits: &SafetyLimits,
    report: &mut PortReport,
) -> Result<CopyOutcome, SafetyError> {
    let target = safety::safe_join(out_root, rel)?;
    safety::ensure_no_symlink_components(out_root, rel)?;
    let rel_str = safety::rel_display(rel);

    if limits.dry_run {
        if fs::symlink_metadata(&target).is_ok() && !limits.allow_overwrite {
            report.skipped_files.push(rel_str);
            return Ok(CopyOutcome::AlreadyExists);
        }
        report.written_files.push(rel_str);
        return Ok(CopyOutcome::Copied(
            fs::symlink_metadata(src_path).map(|m| m.len()).unwrap_or(0),
        ));
    }

    let mut src_file = safety::open_file_nofollow(src_path)?;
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
        return Ok(CopyOutcome::AlreadyExists);
    };
    let copied = std::io::copy(
        &mut std::io::Read::take(&mut src_file, max_bytes.saturating_add(1)),
        staged.file_mut(),
    )
    .map_err(|e| {
        SafetyError::runtime(format!(
            "cannot copy asset ({} -> {}): {e}",
            src_path.display(),
            safe_target.display()
        ))
    })?;
    if copied > max_bytes {
        staged.abort();
        return Ok(CopyOutcome::ByteCapExceeded);
    }
    staged.commit()?;
    report.written_files.push(rel_str);
    Ok(CopyOutcome::Copied(copied))
}

/// Detect Tailwind CSS entry directives (v3 `@tailwind base|components|utilities`
/// or v4 `@import "tailwindcss"` / `@import 'tailwindcss'`).
pub(super) fn is_tailwind_css(text: &str) -> bool {
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with("@tailwind ")
            || line.starts_with("@tailwind\t")
            || line.contains("@import \"tailwindcss\"")
            || line.contains("@import 'tailwindcss'")
        {
            return true;
        }
    }
    false
}

fn is_css_module(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".module.css")
}

fn global_css_priority(source: &str, is_tailwind: bool) -> u8 {
    if is_tailwind {
        return 0;
    }
    let file = source
        .rsplit('/')
        .next()
        .unwrap_or(source)
        .to_ascii_lowercase();
    if matches!(
        file.as_str(),
        "globals.css"
            | "global.css"
            | "tailwind.css"
            | "index.css"
            | "app.css"
            | "main.css"
            | "style.css"
            | "styles.css"
    ) {
        1
    } else {
        2
    }
}

/// Select copied non-module stylesheets to wire into `main.rs` / `index.html`,
/// prioritizing Tailwind entries and canonical global stylesheets first.
pub(super) fn select_wired_stylesheets(
    styles: &[super::StyleMapping],
) -> Vec<crate::templates::WiredStylesheet> {
    let mut ranked: Vec<(u8, &super::StyleMapping)> = styles
        .iter()
        .filter(|s| !is_css_module(&s.source))
        .map(|s| (global_css_priority(&s.source, s.is_tailwind), s))
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.copied_to.cmp(&b.1.copied_to)));
    ranked
        .into_iter()
        .map(|(_, s)| crate::templates::WiredStylesheet {
            path: s.copied_to.clone(),
            is_tailwind: s.is_tailwind,
        })
        .collect()
}
