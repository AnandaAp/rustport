//! Agent-safety guardrails for filesystem inspection and writes.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// System directories that must never be used as an output target.
#[cfg(unix)]
const BLOCKED_OUTPUT_PREFIXES: &[&str] = &[
    "/bin",
    "/boot",
    "/dev",
    "/etc",
    "/lib",
    "/lib64",
    "/private/etc",
    "/private/var",
    "/proc",
    "/run",
    "/sbin",
    "/sys",
    "/System",
    "/usr",
    "/var",
];

#[derive(Debug, Clone)]
pub struct SafetyLimits {
    pub max_files: usize,
    pub max_bytes: u64,
    pub allow_overwrite: bool,
    pub dry_run: bool,
}

impl Default for SafetyLimits {
    fn default() -> Self {
        Self {
            max_files: 5_000,
            max_bytes: 256 * 1024 * 1024, // 256 MiB
            allow_overwrite: false,
            dry_run: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Usage or agent-safety policy violation (exit code 2).
    Safety,
    /// Runtime or filesystem I/O failure (exit code 1).
    Runtime,
}

#[derive(Debug, Clone)]
pub struct SafetyError {
    pub kind: ErrorKind,
    pub message: String,
}

impl SafetyError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Safety,
            message: message.into(),
        }
    }

    pub fn runtime(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Runtime,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for SafetyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Normalize a path lexically without touching the filesystem or following symlinks.
/// Display form of a relative path for reports/manifests. Windows separators
/// normalize to `/`; on Unix a backslash is a legal filename character and is
/// reported faithfully.
pub fn rel_display(path: &Path) -> String {
    #[cfg(windows)]
    {
        path.to_string_lossy().replace('\\', "/")
    }
    #[cfg(not(windows))]
    {
        path.to_string_lossy().into_owned()
    }
}

pub fn normalize_lexical(path: &Path) -> Result<PathBuf, SafetyError> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| SafetyError::runtime(format!("cannot read current directory: {e}")))?
            .join(path)
    };

    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return Err(SafetyError::new(
                        "path traversal escapes filesystem root".to_string(),
                    ));
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    Ok(out)
}

/// Reject raw paths containing `..` segments when strictly validating user/agent inputs.
pub fn reject_parent_traversal(path: &Path, label: &str) -> Result<(), SafetyError> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(SafetyError::new(format!(
            "safety block: {label} path must not contain '..' traversal ({})",
            path.display()
        )));
    }
    Ok(())
}

/// Validate a read-only source directory.
pub fn validate_source_dir(source: &Path) -> Result<PathBuf, SafetyError> {
    let meta = fs::symlink_metadata(source).map_err(|e| {
        SafetyError::new(format!("source directory unavailable ({}): {e}", source.display()))
    })?;
    if meta.file_type().is_symlink() {
        return Err(SafetyError::new(format!(
            "safety block: source root must not be a symlink ({})",
            source.display()
        )));
    }
    if !meta.is_dir() {
        return Err(SafetyError::new(format!(
            "source path is not a directory: {}",
            source.display()
        )));
    }
    let canon = fs::canonicalize(source)
        .map_err(|e| SafetyError::runtime(format!("cannot canonicalize source: {e}")))?;
    Ok(canon)
}

fn check_blocked_output_path(path: &Path) -> Result<(), SafetyError> {
    if path == Path::new("/") {
        return Err(SafetyError::new(
            "safety block: refusing to write to filesystem root '/'",
        ));
    }
    #[cfg(unix)]
    for prefix in BLOCKED_OUTPUT_PREFIXES {
        let p = Path::new(prefix);
        if path == p || path.starts_with(p) {
            return Err(SafetyError::new(format!(
                "safety block: refusing to write inside protected system directory '{}'",
                prefix
            )));
        }
    }
    #[cfg(windows)]
    {
        let lower = path.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
        let win_blocked = [
            "c:\\windows",
            "c:\\program files",
            "c:\\program files (x86)",
            "c:\\programdata",
        ];
        if lower.len() <= 3 && lower.ends_with(":\\") {
            return Err(SafetyError::new(
                "safety block: refusing to write to drive root",
            ));
        }
        for prefix in win_blocked {
            if lower == prefix || lower.starts_with(&format!("{prefix}\\")) {
                return Err(SafetyError::new(format!(
                    "safety block: refusing to write inside protected system directory '{prefix}'"
                )));
            }
        }
    }
    Ok(())
}

/// MSRV 1.70-compatible check for `NotFound` or Unix `ENOTDIR` (avoids 1.83+ `ErrorKind::NotADirectory`).
fn is_not_found_or_not_dir(e: &std::io::Error) -> bool {
    if e.kind() == std::io::ErrorKind::NotFound {
        return true;
    }
    #[cfg(unix)]
    if e.raw_os_error() == Some(20) {
        return true;
    }
    false
}

/// Resolve `path` by canonicalizing its nearest existing ancestor and appending
/// any trailing non-existent components.
fn resolve_with_existing_ancestor(path: &Path) -> Result<PathBuf, SafetyError> {
    let mut cur = path;
    let mut tail: Vec<std::ffi::OsString> = Vec::new();

    loop {
        match fs::symlink_metadata(cur) {
            Ok(meta) => {
                let mut resolved = fs::canonicalize(cur).map_err(|e| {
                    if meta.file_type().is_symlink() {
                        SafetyError::new(format!(
                            "safety block: refusing to traverse dangling symlink ({}): {e}",
                            cur.display()
                        ))
                    } else {
                        SafetyError::runtime(format!(
                            "cannot canonicalize path ({}): {e}",
                            cur.display()
                        ))
                    }
                })?;
                for part in tail.into_iter().rev() {
                    resolved.push(part);
                }
                return Ok(resolved);
            }
            Err(e) if is_not_found_or_not_dir(&e) => {
                if let Some(name) = cur.file_name() {
                    tail.push(name.to_os_string());
                }
                match cur.parent() {
                    Some(parent) if parent != cur => cur = parent,
                    _ => return Ok(path.to_path_buf()),
                }
            }
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "cannot inspect path ({}): {e}",
                    cur.display()
                )));
            }
        }
    }
}

/// Validate an output directory for safe non-destructive scaffolding.
pub fn validate_output_dir(output: &Path, source_canon: &Path) -> Result<PathBuf, SafetyError> {
    reject_parent_traversal(output, "output")?;
    let norm = normalize_lexical(output)?;
    check_blocked_output_path(&norm)?;

    // Reject a symlinked output root (including dangling symlinks) or existing non-directory.
    match fs::symlink_metadata(&norm) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(SafetyError::new(format!(
                    "safety block: output path must not be a symlink ({})",
                    output.display()
                )));
            }
            if !meta.is_dir() {
                return Err(SafetyError::new(format!(
                    "safety block: output path exists and is not a directory ({})",
                    output.display()
                )));
            }
        }
        Err(e) if is_not_found_or_not_dir(&e) => {}
        Err(e) => {
            return Err(SafetyError::runtime(format!(
                "cannot inspect output path ({}): {e}",
                output.display()
            )));
        }
    }

    // Resolve symlinks in any existing parent/ancestor before blocked-prefix & overlap checks.
    let resolved = resolve_with_existing_ancestor(&norm)?;
    let norm_out = strip_windows_verbatim(&resolved);
    check_blocked_output_path(&norm_out)?;

    let norm_src = strip_windows_verbatim(source_canon);

    if norm_out == norm_src || norm_out.starts_with(&norm_src) {
        return Err(SafetyError::new(
            "safety block: output directory must not be the source directory or inside it",
        ));
    }
    if norm_src.starts_with(&norm_out) {
        return Err(SafetyError::new(
            "safety block: output directory must not be a parent of the source directory",
        ));
    }

    Ok(resolved)
}

fn strip_windows_verbatim(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path.to_path_buf()
}

/// Ensure a relative target path inside `output_root` stays strictly contained.
pub fn safe_join(output_root: &Path, rel: &Path) -> Result<PathBuf, SafetyError> {
    if rel.is_absolute() || rel.has_root() {
        return Err(SafetyError::new(format!(
            "safety block: refusing absolute relative path '{}'",
            rel.display()
        )));
    }
    reject_parent_traversal(rel, "target")?;
    let joined = output_root.join(rel);
    if !joined.starts_with(output_root) {
        return Err(SafetyError::new(format!(
            "safety block: target path escapes output root ({})",
            joined.display()
        )));
    }
    Ok(joined)
}

/// Check whether a directory name should be skipped during project scanning.
pub fn is_ignored_dir(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | ".hg"
            | ".svn"
            | "node_modules"
            | "target"
            | "dist"
            | "build"
            | ".next"
            | ".nuxt"
            | ".svelte-kit"
            | ".output"
            | "__pycache__"
            | ".venv"
            | "venv"
            | ".cache"
            | "coverage"
    )
}

/// Ensure no existing path component at or under `out_root/rel` is a symlink.
pub fn ensure_no_symlink_components(out_root: &Path, rel: &Path) -> Result<(), SafetyError> {
    let mut cur = out_root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp.as_os_str());
        if let Ok(meta) = fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() {
                return Err(SafetyError::new(format!(
                    "safety block: refusing to traverse or write through symlink ({})",
                    cur.display()
                )));
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn unix_o_nofollow() -> i32 {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    {
        0x0100
    }
    #[cfg(all(
        any(target_os = "linux", target_os = "android"),
        any(target_arch = "aarch64", target_arch = "arm")
    ))]
    {
        0x10000
    }
    #[cfg(all(
        any(target_os = "linux", target_os = "android"),
        not(any(target_arch = "aarch64", target_arch = "arm"))
    ))]
    {
        0x20000
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_os = "linux",
        target_os = "android"
    )))]
    {
        0
    }
}

#[cfg(unix)]
fn is_eloop(e: &std::io::Error) -> bool {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    const ELOOP: i32 = 62;
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )))]
    const ELOOP: i32 = 40;
    e.raw_os_error() == Some(ELOOP)
}

/// Open an existing regular file for reading without following symlinks (`O_NOFOLLOW` on Unix).
pub fn open_file_nofollow(path: &Path) -> Result<fs::File, SafetyError> {
    let meta = fs::symlink_metadata(path).map_err(|e| {
        SafetyError::runtime(format!("cannot inspect file ({}): {e}", path.display()))
    })?;
    if meta.file_type().is_symlink() {
        return Err(SafetyError::new(format!(
            "safety block: refusing to read symlink ({})",
            path.display()
        )));
    }
    if !meta.is_file() {
        return Err(SafetyError::new(format!(
            "safety block: path is not a regular file ({})",
            path.display()
        )));
    }

    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_o_nofollow());
    }
    let file = opts.open(path).map_err(|e| {
        #[cfg(unix)]
        if is_eloop(&e) {
            return SafetyError::new(format!(
                "safety block: refusing to read symlink ({})",
                path.display()
            ));
        }
        SafetyError::runtime(format!("cannot open file ({}): {e}", path.display()))
    })?;
    let opened_meta = file.metadata().map_err(|e| {
        SafetyError::runtime(format!("cannot stat opened file ({}): {e}", path.display()))
    })?;
    if !opened_meta.is_file() {
        return Err(SafetyError::new(format!(
            "safety block: opened path is not a regular file ({})",
            path.display()
        )));
    }
    Ok(file)
}

/// Create `out_root/rel_dir` step-by-step without traversing symlinks, then verify
/// the canonical directory stays strictly inside canonical `out_root`.
pub fn create_dir_all_no_symlink(out_root: &Path, rel_dir: &Path) -> Result<PathBuf, SafetyError> {
    match fs::symlink_metadata(out_root) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(SafetyError::new(format!(
                    "safety block: output root must not be a symlink ({})",
                    out_root.display()
                )));
            }
            if !meta.is_dir() {
                return Err(SafetyError::new(format!(
                    "safety block: output root is not a directory ({})",
                    out_root.display()
                )));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(out_root).map_err(|e| {
                SafetyError::runtime(format!(
                    "cannot create output root ({}): {e}",
                    out_root.display()
                ))
            })?;
        }
        Err(e) => {
            return Err(SafetyError::runtime(format!(
                "cannot inspect output root ({}): {e}",
                out_root.display()
            )));
        }
    }

    let canon_root = fs::canonicalize(out_root).map_err(|e| {
        SafetyError::runtime(format!(
            "cannot canonicalize output root ({}): {e}",
            out_root.display()
        ))
    })?;
    check_blocked_output_path(&strip_windows_verbatim(&canon_root))?;

    let mut cur = canon_root.clone();
    for comp in rel_dir.components() {
        match comp {
            Component::CurDir => continue,
            Component::Normal(part) => cur.push(part),
            _ => {
                return Err(SafetyError::new(format!(
                    "safety block: invalid relative directory component ({})",
                    rel_dir.display()
                )));
            }
        }
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(SafetyError::new(format!(
                        "safety block: refusing to traverse or write through symlink ({})",
                        cur.display()
                    )));
                }
                if !meta.is_dir() {
                    return Err(SafetyError::new(format!(
                        "safety block: path component is not a directory ({})",
                        cur.display()
                    )));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                match fs::create_dir(&cur) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        let meta = fs::symlink_metadata(&cur).map_err(|e| {
                            SafetyError::runtime(format!(
                                "cannot inspect directory ({}): {e}",
                                cur.display()
                            ))
                        })?;
                        if meta.file_type().is_symlink() || !meta.is_dir() {
                            return Err(SafetyError::new(format!(
                                "safety block: refusing to traverse or write through symlink ({})",
                                cur.display()
                            )));
                        }
                    }
                    Err(e) => {
                        return Err(SafetyError::runtime(format!(
                            "cannot create directory ({}): {e}",
                            cur.display()
                        )));
                    }
                }
            }
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "cannot inspect directory ({}): {e}",
                    cur.display()
                )));
            }
        }
    }

    let canon_dir = fs::canonicalize(&cur).map_err(|e| {
        SafetyError::runtime(format!(
            "cannot canonicalize target directory ({}): {e}",
            cur.display()
        ))
    })?;
    if canon_dir != canon_root && !canon_dir.starts_with(&canon_root) {
        return Err(SafetyError::new(format!(
            "safety block: target directory escaped output root ({})",
            canon_dir.display()
        )));
    }
    Ok(canon_dir)
}

/// Open a target file for writing without following symlinks.
///
/// When `allow_overwrite` is `false`, uses atomic `create_new(true)` (`O_CREAT | O_EXCL`)
/// and returns `Ok(None)` if a regular file already exists (never following a symlink).
/// When `allow_overwrite` is `true`, uses `O_NOFOLLOW` on Unix and refuses symlinks.
pub fn open_write_nofollow(
    target: &Path,
    allow_overwrite: bool,
) -> Result<Option<fs::File>, SafetyError> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true);
    if allow_overwrite {
        if let Ok(meta) = fs::symlink_metadata(target) {
            if meta.file_type().is_symlink() {
                return Err(SafetyError::new(format!(
                    "safety block: refusing to overwrite symlink ({})",
                    target.display()
                )));
            }
        }
        opts.create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(unix_o_nofollow());
        }
    } else {
        opts.create_new(true);
    }

    match opts.open(target) {
        Ok(file) => Ok(Some(file)),
        Err(e) if !allow_overwrite && e.kind() == std::io::ErrorKind::AlreadyExists => {
            if let Ok(meta) = fs::symlink_metadata(target) {
                if meta.file_type().is_symlink() {
                    return Err(SafetyError::new(format!(
                        "safety block: refusing to traverse or write through symlink ({})",
                        target.display()
                    )));
                }
            }
            Ok(None)
        }
        Err(e) => {
            #[cfg(unix)]
            if is_eloop(&e) {
                return Err(SafetyError::new(format!(
                    "safety block: refusing to traverse or write through symlink ({})",
                    target.display()
                )));
            }
            Err(SafetyError::runtime(format!(
                "cannot open file for write ({}): {e}",
                target.display()
            )))
        }
    }
}

/// Escape arbitrary text for safe inclusion inside a Rust double-quoted string literal.
pub fn escape_rust_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Escape arbitrary text for safe inclusion inside Rust format-like macros (`format!`, `rsx!`).
pub fn escape_rust_format_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in escape_rust_str(s).chars() {
        match ch {
            '{' => out.push_str("{{"),
            '}' => out.push_str("}}"),
            c => out.push(c),
        }
    }
    out
}

/// Sanitize a filename stem into a valid Rust module identifier.
pub fn sanitize_ident(raw: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = raw.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_uppercase() {
            // Keep camelCase word boundaries: AboutSection -> about_section,
            // HTMLView -> html_view (dogfood finding: names were flattened).
            let prev_raw = if i > 0 { Some(chars[i - 1]) } else { None };
            let next_is_lower = chars.get(i + 1).is_some_and(|c| c.is_ascii_lowercase());
            if !out.is_empty() && !out.ends_with('_') {
                if let Some(p) = prev_raw {
                    if p.is_ascii_lowercase()
                        || p.is_ascii_digit()
                        || (p.is_ascii_uppercase() && next_is_lower)
                    {
                        out.push('_');
                    }
                }
            }
            out.push(ch.to_ascii_lowercase());
        } else if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if (ch == '-' || ch == '_' || ch == ' ' || ch == '.') && !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        return "page".to_string();
    }
    let starts_digit = trimmed
        .chars()
        .next()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false);
    let candidate = if starts_digit {
        format!("m_{trimmed}")
    } else {
        trimmed
    };
    if is_rust_keyword(&candidate) {
        format!("{candidate}_page")
    } else {
        candidate
    }
}

pub fn is_rust_keyword(s: &str) -> bool {
    matches!(
        s,
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "async"
            | "await"
            | "dyn"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_system_dirs_and_traversal() {
        let src = std::env::temp_dir().join("rustport-src-test");
        #[cfg(unix)]
        {
            assert!(validate_output_dir(Path::new("/etc/evil"), &src).is_err());
            assert!(validate_output_dir(Path::new("/"), &src).is_err());
            assert!(validate_output_dir(Path::new("/tmp/../etc/evil"), &src).is_err());
        }
        #[cfg(windows)]
        {
            assert!(validate_output_dir(Path::new(r"C:\Windows\System32"), &src).is_err());
            assert!(validate_output_dir(Path::new(r"C:\"), &src).is_err());
            assert!(validate_output_dir(Path::new(r"C:\temp\..\Windows"), &src).is_err());
        }
    }

    #[test]
    fn blocks_source_overlap() {
        let base = fs::canonicalize(std::env::temp_dir()).unwrap();
        let src = base.join("rustport-src-overlap");
        assert!(validate_output_dir(&src, &src).is_err());
        assert!(validate_output_dir(&src.join("out"), &src).is_err());
        assert!(validate_output_dir(&base, &src).is_err());
    }

    #[test]
    fn safe_join_rejects_escape() {
        let root = Path::new("/tmp/out");
        assert!(safe_join(root, Path::new("../escape")).is_err());
        assert!(safe_join(root, Path::new("/etc/passwd")).is_err());
        assert_eq!(
            safe_join(root, Path::new("src/main.rs")).unwrap(),
            PathBuf::from("/tmp/out/src/main.rs")
        );
    }

    #[test]
    fn sanitizes_module_names() {
        assert_eq!(sanitize_ident("My-Page.html"), "my_page_html");
        assert_eq!(sanitize_ident("404"), "m_404");
        assert_eq!(sanitize_ident("type"), "type_page");
        // Dogfood: camelCase component files keep word boundaries.
        assert_eq!(sanitize_ident("AboutSection"), "about_section");
        assert_eq!(sanitize_ident("HTMLView"), "html_view");
        assert_eq!(sanitize_ident("App"), "app");
    }

    #[test]
    fn escapes_rust_strings_and_format_braces() {
        let payload = "app\"); std::process::exit(1); // {secret}\n\r\t\u{0001}";
        let escaped = escape_rust_str(payload);
        assert!(!escaped.contains('\n'));
        assert!(!escaped.contains('\r'));
        assert!(escaped.contains("\\\""));
        assert!(escaped.contains("\\u{1}"));

        let fmt_escaped = escape_rust_format_str(payload);
        assert!(fmt_escaped.contains("{{secret}}"));
        assert!(fmt_escaped.contains("\\u{{1}}"));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_components_and_dangling_targets() {
        let root = std::env::temp_dir().join(format!("rustport-sym-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let link = root.join("dangling.rs");
        std::os::unix::fs::symlink("/tmp/does-not-exist-rustport-target", &link).unwrap();
        assert!(ensure_no_symlink_components(&root, Path::new("dangling.rs")).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn blocks_symlinked_parent_into_source_and_system_dir() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("rustport-sym-parent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src = base.join("src");
        fs::create_dir_all(&src).unwrap();
        let src_canon = fs::canonicalize(&src).unwrap();

        let link_to_src = base.join("link-to-src");
        std::os::unix::fs::symlink(&src, &link_to_src).unwrap();
        let err = validate_output_dir(&link_to_src.join("evil-out"), &src_canon).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Safety);

        let link_to_etc = base.join("link-to-etc");
        std::os::unix::fs::symlink("/etc", &link_to_etc).unwrap();
        let err_sys = validate_output_dir(&link_to_etc.join("evil-out"), &src_canon).unwrap_err();
        assert_eq!(err_sys.kind, ErrorKind::Safety);

        // Normal non-existent nested output under a real directory still works.
        let nested_ok = base.join("real-out").join("nested").join("app");
        assert!(validate_output_dir(&nested_ok, &src_canon).is_ok());

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn nofollow_helpers_reject_symlinks_for_read_dir_and_write() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("rustport-nofollow-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let out_root = base.join("out");
        let outside = base.join("outside");
        fs::create_dir_all(&out_root).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let secret = outside.join("secret.txt");
        fs::write(&secret, "keep").unwrap();

        // open_file_nofollow rejects symlinked file.
        let read_link = out_root.join("link.txt");
        std::os::unix::fs::symlink(&secret, &read_link).unwrap();
        assert_eq!(open_file_nofollow(&read_link).unwrap_err().kind, ErrorKind::Safety);

        // open_write_nofollow rejects symlinked target for both !force and force.
        assert_eq!(open_write_nofollow(&read_link, false).unwrap_err().kind, ErrorKind::Safety);
        assert_eq!(open_write_nofollow(&read_link, true).unwrap_err().kind, ErrorKind::Safety);
        assert_eq!(fs::read_to_string(&secret).unwrap(), "keep");

        // create_dir_all_no_symlink rejects symlinked intermediate directory.
        let dir_link = out_root.join("sub");
        std::os::unix::fs::symlink(&outside, &dir_link).unwrap();
        assert_eq!(
            create_dir_all_no_symlink(&out_root, Path::new("sub/nested"))
                .unwrap_err()
                .kind,
            ErrorKind::Safety
        );
        assert!(!outside.join("nested").exists());

        let _ = fs::remove_dir_all(&base);
    }
}
