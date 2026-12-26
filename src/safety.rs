//! Agent-safety guardrails for filesystem inspection and writes.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Maximum allowed length (bytes) for a CLI/MCP `--component` name.
pub const MAX_COMPONENT_NAME_BYTES: usize = 128;

/// Maximum bytes scanned inside a single `<style>`, `<script>`, or Tailwind config block.
pub const MAX_BLOCK_SCAN_BYTES: usize = 64 * 1024;
/// Maximum nesting depth for HTML/JSX/SFC trees, CSS blocks, and JS hook expressions.
pub const MAX_NESTING_DEPTH: usize = 64;
/// Maximum extracted items per block (style declarations, handler summaries, custom tokens).
pub const MAX_EXTRACTED_ITEMS: usize = 256;
/// Maximum image candidates accepted in a single HTML `srcset` attribute.
pub const MAX_SRCSET_CANDIDATES: usize = 32;
/// Maximum byte length of a single URL inside an HTML `srcset` attribute.
pub const MAX_SRCSET_URL_BYTES: usize = 2048;

/// Category of source span that hit a scanner cap or unsupported syntax boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpaqueSpanKind {
    StyleBlock,
    ScriptBlock,
    TailwindConfig,
    HookDeps,
    Srcset,
    GuiTree,
}

/// Reason a bounded single-pass scanner halted and emitted an [`OpaqueSpan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpaqueSpanReason {
    ByteCap,
    DepthCap,
    ItemCap,
    UnsupportedSyntax,
}

/// Diagnostic record emitted when a bounded `O(n)` scanner halts on a cap or unsupported span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpaqueSpan {
    pub kind: OpaqueSpanKind,
    pub byte_offset: usize,
    pub reason: OpaqueSpanReason,
}

/// Category of non-mappable or statically resolved styling recorded during lowering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LoweringLossCategory {
    CssEffect,
    CosmeticBreakpoint,
    InlineStyle,
    UnmappedToken,
}

impl LoweringLossCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CssEffect => "css_effect",
            Self::CosmeticBreakpoint => "cosmetic_breakpoint",
            Self::InlineStyle => "inline_style",
            Self::UnmappedToken => "unmapped_token",
        }
    }
}

/// Deduplicated diagnostic record for a non-mappable or overridden styling token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoweringLoss {
    pub category: LoweringLossCategory,
    pub token: String,
    pub occurrences: usize,
}

static STAGED_TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

/// Validate a user/agent-supplied component name consistently across CLI and MCP.
pub fn validate_component_name(name: &str) -> Result<(), SafetyError> {
    if name.len() > MAX_COMPONENT_NAME_BYTES {
        return Err(SafetyError::new(format!(
            "component name exceeds {MAX_COMPONENT_NAME_BYTES} byte limit"
        )));
    }
    if name.chars().any(|c| c.is_control()) {
        return Err(SafetyError::new(
            "component name must not contain control characters",
        ));
    }
    Ok(())
}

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
    "/Library",
    "/Applications",
    "/root",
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

impl SafetyLimits {
    /// Reject absurd limits before they size allocations or traversal.
    pub fn validate(&self) -> Result<(), SafetyError> {
        if self.max_files == 0 || self.max_files > crate::config::MAX_MAX_FILES {
            return Err(SafetyError::new(format!(
                "safety block: --max-files must be between 1 and {}",
                crate::config::MAX_MAX_FILES
            )));
        }
        if self.max_bytes == 0 || self.max_bytes > 16 * 1024 * 1024 * 1024 {
            return Err(SafetyError::new(
                "safety block: --max-bytes must be between 1 and 17179869184 (16 GiB)",
            ));
        }
        Ok(())
    }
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
    // Split on both separators: a backslash ".." segment is traversal on
    // Windows even when this binary runs on Unix (and vice versa the
    // generated scaffold may be moved between operating systems).
    let raw = path.to_string_lossy();
    if path.components().any(|c| matches!(c, Component::ParentDir))
        || raw.split(['/', '\\']).any(|seg| seg == "..")
    {
        return Err(SafetyError::new(format!(
            "safety block: {label} path must not contain '..' traversal ({})",
            path.display()
        )));
    }
    if raw.chars().any(|c| c.is_control()) {
        return Err(SafetyError::new(format!(
            "safety block: {label} path contains control characters"
        )));
    }
    Ok(())
}

/// True for Windows drive (`C:`, `C:\\...`, `C:/...`) or UNC
/// (`\\\\server\\share`) prefixes in a path string, on any host OS.
pub fn has_windows_drive_or_unc(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    (bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
        || raw.starts_with("\\\\")
        || raw.starts_with("//")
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
    // Windows rules apply to the path string on every host OS, so a
    // drive/UNC/system path is refused even when simulated on Unix.
    {
        let raw = path.to_string_lossy().replace('/', "\\");
        let lower = raw.to_ascii_lowercase();
        let bytes = lower.as_bytes();
        let is_drive = bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic();
        if is_drive {
            let rest = &lower[2..];
            if rest.is_empty() || rest == "\\" {
                return Err(SafetyError::new(
                    "safety block: refusing to write to drive root",
                ));
            }
            for dir in ["windows", "program files", "program files (x86)", "programdata"] {
                let prefix = format!("\\{dir}");
                if rest == prefix || rest.starts_with(&format!("{prefix}\\")) {
                    return Err(SafetyError::new(format!(
                        "safety block: refusing to write inside protected system directory '{dir}'"
                    )));
                }
            }
        }
        if lower.starts_with("\\\\") {
            // UNC: refuse the share root itself (\\\\server\\share).
            let parts: Vec<&str> = lower.trim_start_matches('\\').split('\\').filter(|s| !s.is_empty()).collect();
            if parts.len() <= 2 {
                return Err(SafetyError::new(
                    "safety block: refusing to write to UNC share root",
                ));
            }
        }
        // Root-relative Windows system dirs (\\Windows\\...) on any drive.
        for dir in ["windows", "program files", "program files (x86)", "programdata"] {
            let prefix = format!("\\{dir}");
            if lower == prefix || lower.starts_with(&format!("{prefix}\\")) {
                return Err(SafetyError::new(format!(
                    "safety block: refusing to write inside protected system directory '{dir}'"
                )));
            }
        }
    }
    #[cfg(unix)]
    for prefix in BLOCKED_OUTPUT_PREFIXES {
        let p = Path::new(prefix);
        if path == p || path.starts_with(p) || starts_with_case_insensitive(path, p) {
            return Err(SafetyError::new(format!(
                "safety block: refusing to write inside protected system directory '{}'",
                prefix
            )));
        }
    }
    Ok(())
}

/// Component-wise prefix check. Case-insensitive on Windows and
/// macOS/iOS (default APFS), where `SRC/out` and `src` are the same
/// directory; exact on Linux/Android. The case-insensitive form is
/// also compiled on other hosts for tests via
/// `starts_with_case_insensitive` directly.
pub fn starts_with_case_insensitive(path: &Path, prefix: &Path) -> bool {
    let mut path_comps = path.components();
    for prefix_comp in prefix.components() {
        match path_comps.next() {
            Some(comp) => {
                let a = comp.as_os_str().to_string_lossy().to_lowercase();
                let b = prefix_comp.as_os_str().to_string_lossy().to_lowercase();
                if a != b {
                    return false;
                }
            }
            None => return false,
        }
    }
    true
}

fn paths_overlap(a: &Path, b: &Path) -> bool {
    #[cfg(any(windows, target_os = "macos", target_os = "ios"))]
    {
        starts_with_case_insensitive(a, b)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "ios")))]
    {
        a.starts_with(b)
    }
}

/// MSRV 1.70-compatible check for `NotFound` or Unix `ENOTDIR` (avoids 1.83+ `ErrorKind::NotADirectory`).
#[allow(clippy::needless_bool)]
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
    // Check the raw string too: on Unix a Windows drive path looks
    // relative and would otherwise be joined onto the cwd first.
    check_blocked_output_path(output)?;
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

    if paths_overlap(&norm_out, &norm_src) {
        return Err(SafetyError::new(
            "safety block: output directory must not be the source directory or inside it",
        ));
    }
    if paths_overlap(&norm_src, &norm_out) {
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
    if has_windows_drive_or_unc(&rel.to_string_lossy()) {
        return Err(SafetyError::new(format!(
            "safety block: refusing drive/UNC relative path '{}'",
            rel.display()
        )));
    }
    for comp in rel.components() {
        if let Component::Normal(part) = comp {
            let part = part.to_string_lossy();
            if crate::paths::is_windows_reserved(&part) {
                return Err(SafetyError::new(format!(
                    "safety block: refusing Windows reserved name '{part}' in generated path"
                )));
            }
        }
    }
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

/// Create every missing ancestor of `dir` one component at a time,
/// refusing symlinked components (unlike `create_dir_all`, which
/// happily traverses a pre-planted symlink).
fn create_ancestors_no_symlink(dir: &Path) -> Result<(), SafetyError> {
    let mut chain: Vec<PathBuf> = Vec::new();
    let mut cur = dir;
    loop {
        match fs::symlink_metadata(cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(SafetyError::new(format!(
                        "safety block: refusing to traverse symlink ({})",
                        cur.display()
                    )));
                }
                if !meta.is_dir() {
                    return Err(SafetyError::new(format!(
                        "safety block: path component is not a directory ({})",
                        cur.display()
                    )));
                }
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                chain.push(cur.to_path_buf());
                match cur.parent() {
                    Some(parent) if parent != cur => cur = parent,
                    _ => break,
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
    for path in chain.into_iter().rev() {
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let meta = fs::symlink_metadata(&path).map_err(|e| {
                    SafetyError::runtime(format!("cannot inspect directory ({}): {e}", path.display()))
                })?;
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(SafetyError::new(format!(
                        "safety block: refusing to traverse symlink ({})",
                        path.display()
                    )));
                }
            }
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "cannot create directory ({}): {e}",
                    path.display()
                )));
            }
        }
    }
    Ok(())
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
            create_ancestors_no_symlink(out_root)?;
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

/// A guarded file write handle. When `allow_overwrite` is true, writes go
/// to an exclusively created sibling temp file and are atomically renamed
/// into place on [`StagedFile::commit`]. This avoids truncating existing
/// hardlinks or destroying the prior file if writing fails or exceeds a
/// byte cap, and narrows symlink TOCTOU windows on platforms without
/// `O_NOFOLLOW`.
pub struct StagedFile {
    file: Option<fs::File>,
    target: PathBuf,
    temp_path: Option<PathBuf>,
    committed: bool,
}

impl StagedFile {
    pub fn file_mut(&mut self) -> &mut fs::File {
        self.file.as_mut().expect("staged file still open")
    }

    /// Finish writing and move a staged overwrite into place.
    pub fn commit(mut self) -> Result<(), SafetyError> {
        drop(self.file.take());
        if let Some(tmp) = self.temp_path.take() {
            if let Ok(meta) = fs::symlink_metadata(&self.target) {
                if meta.file_type().is_symlink() {
                    let _ = fs::remove_file(&tmp);
                    return Err(SafetyError::new(format!(
                        "safety block: refusing to overwrite symlink ({})",
                        self.target.display()
                    )));
                }
                if meta.is_dir() {
                    let _ = fs::remove_file(&tmp);
                    return Err(SafetyError::new(format!(
                        "safety block: refusing to overwrite directory ({})",
                        self.target.display()
                    )));
                }
            }
            if let Err(e) = fs::rename(&tmp, &self.target) {
                let _ = fs::remove_file(&tmp);
                return Err(SafetyError::runtime(format!(
                    "cannot commit file ({}): {e}",
                    self.target.display()
                )));
            }
        }
        self.committed = true;
        Ok(())
    }

    /// Discard the write and remove the newly created or staged file.
    pub fn abort(mut self) {
        drop(self.file.take());
        let path = self.temp_path.take().unwrap_or_else(|| self.target.clone());
        let _ = fs::remove_file(path);
        self.committed = true;
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if !self.committed {
            drop(self.file.take());
            if let Some(tmp) = self.temp_path.take() {
                let _ = fs::remove_file(tmp);
            }
        }
    }
}

/// Open a target file for guarded writing. Without `allow_overwrite`, uses
/// atomic `create_new(true)` directly at `target` (returning `Ok(None)` if
/// a regular file already exists). With `allow_overwrite`, stages writes in
/// an exclusively created sibling temp file and replaces `target` on commit.
pub fn open_staged_write_nofollow(
    target: &Path,
    allow_overwrite: bool,
) -> Result<Option<StagedFile>, SafetyError> {
    if !allow_overwrite {
        return Ok(open_write_nofollow(target, false)?.map(|file| StagedFile {
            file: Some(file),
            target: target.to_path_buf(),
            temp_path: None,
            committed: false,
        }));
    }

    if let Ok(meta) = fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            return Err(SafetyError::new(format!(
                "safety block: refusing to overwrite symlink ({})",
                target.display()
            )));
        }
        if meta.is_dir() {
            return Err(SafetyError::new(format!(
                "safety block: refusing to overwrite directory ({})",
                target.display()
            )));
        }
    }

    let parent = target.parent().ok_or_else(|| {
        SafetyError::new(format!(
            "safety block: target path has no parent directory ({})",
            target.display()
        ))
    })?;
    let pid = std::process::id();
    let seq = STAGED_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    for attempt in 0..32u32 {
        let tmp_path = parent.join(format!(".rustport-tmp-{pid}-{seq}-{attempt}"));
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        match opts.open(&tmp_path) {
            Ok(file) => {
                return Ok(Some(StagedFile {
                    file: Some(file),
                    target: target.to_path_buf(),
                    temp_path: Some(tmp_path),
                    committed: false,
                }));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "cannot create staged temp file ({}): {e}",
                    tmp_path.display()
                )));
            }
        }
    }
    Err(SafetyError::runtime(format!(
        "cannot allocate unique staged temp file in {}",
        parent.display()
    )))
}

/// Escape arbitrary text for safe inclusion inside a Rust double-quoted string literal.
pub fn escape_rust_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if is_bidi_or_zero_width(ch) {
            continue;
        }
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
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
    if is_rust_keyword(&candidate) || crate::paths::is_windows_reserved(&candidate) {
        // A module file "con.rs" / package "aux" is a reserved device
        // name on Windows; keep generated names portable.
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

/// Return true if `c` is a Unicode bidirectional override or zero-width character
/// that could spoof generated code or terminal output.
pub fn is_bidi_or_zero_width(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Return true if `c` is an ASCII/Unicode control character, BiDi override, or zero-width char.
pub fn is_control_or_bidi(c: char) -> bool {
    c.is_control() || is_bidi_or_zero_width(c)
}

/// Strip ASCII/Unicode control characters (`\x00..=\x1F`, `\x7F`), BiDi overrides
/// (`U+202A..=U+202E`, `U+2066..=U+2069`), and zero-width characters
/// (`U+200B..=U+200D`, `U+FEFF`).
pub fn strip_control_and_bidi(raw: &str) -> String {
    raw.chars().filter(|&c| !is_control_or_bidi(c)).collect()
}

/// Strip control/BiDi/zero-width characters and escape a string for safe inclusion
/// inside a Rust double-quoted string literal using `char::escape_debug`.
pub fn escape_rust_string_literal(raw: &str) -> String {
    let cleaned = strip_control_and_bidi(raw);
    let mut out = String::with_capacity(cleaned.len());
    for ch in cleaned.chars() {
        for esc in ch.escape_debug() {
            out.push(esc);
        }
    }
    out
}

/// Format untrusted source text as an escaped single-line `//` Rust comment.
/// Never emits `/* ... */`; normalizes newlines to spaces and strips control/BiDi/zero-width chars.
pub fn format_single_line_comment(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.chars() {
        if ch == '\r' || ch == '\n' || ch == '\t' {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push(' ');
                prev_space = true;
            }
        } else if is_control_or_bidi(ch) {
            continue;
        } else if ch == ' ' {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push(' ');
                prev_space = true;
            }
        } else {
            cleaned.push(ch);
            prev_space = false;
        }
    }
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "//".to_string()
    } else {
        format!("// {trimmed}")
    }
}

/// Return true if `s` is a strict or reserved Rust keyword or `_`.
pub fn is_rust_reserved_ident(s: &str) -> bool {
    is_rust_keyword(s)
        || matches!(
            s,
            "_" | "abstract"
                | "become"
                | "box"
                | "do"
                | "final"
                | "macro"
                | "override"
                | "priv"
                | "try"
                | "typeof"
                | "unsized"
                | "virtual"
                | "yield"
                | "gen"
        )
}

/// Sanitize arbitrary source text into a safe ASCII `[A-Za-z0-9_]` Rust identifier.
/// Empty post-sanitization strings fall back to `"item"`; leading digits and
/// Rust keywords/reserved identifiers (`self`, `Self`, `super`, `crate`, `_`) are
/// prefixed with `r_`.
pub fn sanitize_rust_ident(raw: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = raw.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_uppercase() {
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
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        return "item".to_string();
    }
    let starts_digit = trimmed
        .chars()
        .next()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false);
    if starts_digit || is_rust_reserved_ident(&trimmed) {
        format!("r_{trimmed}")
    } else {
        trimmed
    }
}

/// Per-scope deterministic Rust identifier allocator appending `_2`, `_3`, ... on collision.
#[derive(Debug, Default, Clone)]
pub struct ScopeIdentRegistry {
    used: std::collections::HashSet<String>,
}

impl ScopeIdentRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allocate(&mut self, raw: &str) -> String {
        let base = sanitize_rust_ident(raw);
        if self.used.insert(base.clone()) {
            return base;
        }
        let mut suffix: usize = 2;
        loop {
            let candidate = format!("{base}_{suffix}");
            if self.used.insert(candidate.clone()) {
                return candidate;
            }
            suffix = suffix.saturating_add(1);
        }
    }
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

    #[test]
    fn windows_paths_blocked_on_any_host() {
        let src = std::env::temp_dir().join("rustport-src-win-test");
        for bad in [
            r"D:\Windows\System32",
            r"E:\Program Files\app",
            r"F:\",
            r"\\server\share",
            r"\Windows\evil",
            r"..\evil",
            "C:/ProgramData/app",
        ] {
            assert!(
                validate_output_dir(Path::new(bad), &src).is_err(),
                "{bad} must be blocked"
            );
        }
        assert!(has_windows_drive_or_unc(r"C:\app"));
        assert!(has_windows_drive_or_unc(r"\\server\share\app"));
        assert!(!has_windows_drive_or_unc("relative/app"));
    }

    #[test]
    fn case_insensitive_prefix_simulates_windows_and_apfs() {
        assert!(starts_with_case_insensitive(
            Path::new("/Users/App/SRC/out"),
            Path::new("/users/app/src")
        ));
        assert!(!starts_with_case_insensitive(
            Path::new("/Users/App/src2"),
            Path::new("/users/app/src")
        ));
        assert!(!starts_with_case_insensitive(
            Path::new("/a"),
            Path::new("/a/b")
        ));
    }

    #[test]
    fn safe_join_rejects_backslash_drive_and_reserved() {
        let root = Path::new("/tmp/out");
        assert!(safe_join(root, Path::new(r"..\escape")).is_err());
        assert!(safe_join(root, Path::new(r"C:\evil")).is_err());
        assert!(safe_join(root, Path::new("assets/CON.png")).is_err());
        assert!(safe_join(root, Path::new("assets/logo.png")).is_ok());
        assert_eq!(sanitize_ident("con"), "con_page");
        assert_eq!(sanitize_ident("aux"), "aux_page");
    }

    #[test]
    fn limits_are_bounded() {
        assert!(SafetyLimits::default().validate().is_ok());
        assert!(SafetyLimits { max_files: 0, ..SafetyLimits::default() }.validate().is_err());
        assert!(SafetyLimits { max_files: usize::MAX, ..SafetyLimits::default() }.validate().is_err());
        assert!(SafetyLimits { max_bytes: u64::MAX, ..SafetyLimits::default() }.validate().is_err());
    }

    #[test]
    fn component_name_validation_blocks_oversize_and_control() {
        assert!(validate_component_name("ConvertedPage").is_ok());
        assert!(validate_component_name(&"A".repeat(MAX_COMPONENT_NAME_BYTES)).is_ok());
        assert!(validate_component_name(&"A".repeat(MAX_COMPONENT_NAME_BYTES + 1)).is_err());
        assert!(validate_component_name("Bad\nName").is_err());
        assert!(validate_component_name("Bad\0Name").is_err());
    }

    #[test]
    fn staged_overwrite_preserves_hardlink_and_original_on_abort() {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("rustport-staged-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let target = base.join("out.txt");
        let hardlink = base.join("link.txt");
        fs::write(&target, "original").unwrap();
        fs::hard_link(&target, &hardlink).unwrap();

        // Aborted overwrite must leave the original target intact.
        let mut staged = open_staged_write_nofollow(&target, true).unwrap().unwrap();
        std::io::Write::write_all(staged.file_mut(), b"partial").unwrap();
        staged.abort();
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");

        // Committed overwrite replaces target without mutating the hardlink.
        let mut staged = open_staged_write_nofollow(&target, true).unwrap().unwrap();
        std::io::Write::write_all(staged.file_mut(), b"updated").unwrap();
        staged.commit().unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "updated");
        assert_eq!(fs::read_to_string(&hardlink).unwrap(), "original");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn shared_scanner_caps_and_opaque_span_contracts() {
        assert_eq!(MAX_BLOCK_SCAN_BYTES, 64 * 1024);
        assert_eq!(MAX_NESTING_DEPTH, 64);
        assert_eq!(MAX_EXTRACTED_ITEMS, 256);
        assert_eq!(MAX_SRCSET_CANDIDATES, 32);
        assert_eq!(MAX_SRCSET_URL_BYTES, 2048);

        let span = OpaqueSpan {
            kind: OpaqueSpanKind::StyleBlock,
            byte_offset: 65536,
            reason: OpaqueSpanReason::ByteCap,
        };
        assert_eq!(span.kind, OpaqueSpanKind::StyleBlock);
        assert_eq!(span.reason, OpaqueSpanReason::ByteCap);
    }

    #[test]
    fn rust_ident_sanitization_prefixing_fallback_and_collisions() {
        assert_eq!(sanitize_rust_ident("!!!"), "item");
        assert_eq!(sanitize_rust_ident("___"), "item");
        assert_eq!(sanitize_rust_ident("123-do!@#Thing()"), "r_123_do_thing");
        assert_eq!(sanitize_rust_ident("self"), "r_self");
        assert_eq!(sanitize_rust_ident("super"), "r_super");
        assert_eq!(sanitize_rust_ident("crate"), "r_crate");
        assert_eq!(sanitize_rust_ident("type"), "r_type");
        assert_eq!(sanitize_rust_ident("submitForm"), "submit_form");

        let mut scope = ScopeIdentRegistry::new();
        assert_eq!(scope.allocate("foo-bar()"), "foo_bar");
        assert_eq!(scope.allocate("foo_bar()"), "foo_bar_2");
        assert_eq!(scope.allocate("foo.bar"), "foo_bar_3");
        assert_eq!(scope.allocate("!!!"), "item");
        assert_eq!(scope.allocate("???"), "item_2");

        // Pre-existing `_2` identifier is skipped deterministically.
        assert_eq!(scope.allocate("dup_2"), "dup_2");
        assert_eq!(scope.allocate("dup"), "dup");
        assert_eq!(scope.allocate("dup"), "dup_3");
    }

    #[test]
    fn string_escaping_bidi_stripping_and_single_line_comments() {
        let hostile = "hello \" */ unsafe { panic!(); } /*\n\r\u{202E}\u{200B}\u{FEFF}\x07";
        let escaped = escape_rust_string_literal(hostile);
        assert!(!escaped.contains('\n'));
        assert!(!escaped.contains('\u{202E}'));
        assert!(!escaped.contains('\u{200B}'));
        assert!(!escaped.contains('\u{FEFF}'));
        assert!(escaped.contains("\\\""));

        let comment = format_single_line_comment("line1\n*/ unsafe { } /*\r\n\u{202E}line2");
        assert!(comment.starts_with("// "));
        assert!(!comment.contains('\n'));
        assert!(!comment.contains('\r'));
        assert!(!comment.contains('\u{202E}'));
        assert_eq!(format_single_line_comment(" \n\u{202E}\u{FEFF} "), "//");

        let esc_std = escape_rust_str("abc\u{202E}\u{200B}\u{FEFF}\x7fdef");
        assert!(!esc_std.contains('\u{202E}'));
        assert!(!esc_std.contains('\u{200B}'));
        assert!(!esc_std.contains('\u{FEFF}'));
        assert!(esc_std.contains("\\u{7f}"));
    }
}
