//! Std-only interactive first-run onboarding and `rustport setup` helper.
//!
//! Because `cargo install` intentionally does not execute interactive
//! post-install hooks, `rustport` offers plugin and MCP server integration
//! setup on the first interactive TTY run (once per user, persisted via a
//! lightweight marker file) and on demand via `rustport setup`.
//!
//! Preserves every `rustport` standing invariant: zero external dependencies,
//! zero `unsafe`, zero subprocesses, symlink-safe atomic writes, non-TTY
//! fail-fast behavior, and no destructive edits to existing agent configs.
//!
//! Note on platform TOCTOU: because `rustport` stays pure `std` with zero
//! `unsafe`, directory checks and staged writes use path-based
//! `create_dir_all_no_symlink` -> `open_staged_write_nofollow` rather than
//! platform-specific `openat`/`dirfd` pinning.

use std::env;
use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Component, Path, PathBuf};

use crate::json;
use crate::safety::{self, SafetyError};
use crate::update::sanitize_terminal_echo;

const MAX_SETUP_PROMPT_BYTES: usize = 1024;
const ONBOARDING_MARKER_NAME: &str = "onboarding_seen";
const APP_DIR_NAME: &str = "rustport";

pub const MCP_SNIPPET_JSON: &str = concat!(
    "{\n",
    "  \"mcpServers\": {\n",
    "    \"rustport\": {\n",
    "      \"command\": \"rustport\",\n",
    "      \"args\": [\"mcp\"]\n",
    "    }\n",
    "  }\n",
    "}\n"
);

pub const CODEX_SNIPPET_TOML: &str = concat!(
    "[mcp_servers.rustport]\n",
    "command = \"rustport\"\n",
    "args = [\"mcp\"]\n"
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentTarget {
    Claude,
    Gemini,
    Codex,
    OpenCode,
    Generic,
}

impl AgentTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentTarget::Claude => "claude",
            AgentTarget::Gemini => "gemini",
            AgentTarget::Codex => "codex",
            AgentTarget::OpenCode => "opencode",
            AgentTarget::Generic => "generic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AgentTarget::Claude => "Claude Code",
            AgentTarget::Gemini => "Gemini CLI",
            AgentTarget::Codex => "OpenAI Codex",
            AgentTarget::OpenCode => "OpenCode",
            AgentTarget::Generic => "Generic MCP client",
        }
    }

    pub fn snippet_file_name(self) -> &'static str {
        match self {
            AgentTarget::Claude => "mcp.claude.json",
            AgentTarget::Gemini => "mcp.gemini.json",
            AgentTarget::Codex => "mcp.codex.toml",
            AgentTarget::OpenCode => "mcp.opencode.json",
            AgentTarget::Generic => "mcp.json",
        }
    }

    pub fn target_hint(self) -> &'static str {
        match self {
            AgentTarget::Claude => "~/.claude/settings.json (or project .mcp.json)",
            AgentTarget::Gemini => "~/.gemini/settings.json (or gemini-extension.json)",
            AgentTarget::Codex => "~/.codex/config.toml",
            AgentTarget::OpenCode => "~/.config/opencode/opencode.json",
            AgentTarget::Generic => "Your MCP client configuration file",
        }
    }

    pub fn snippet(self) -> &'static str {
        match self {
            AgentTarget::Codex => CODEX_SNIPPET_TOML,
            AgentTarget::Claude
            | AgentTarget::Gemini
            | AgentTarget::OpenCode
            | AgentTarget::Generic => MCP_SNIPPET_JSON,
        }
    }

    pub fn parse(raw: &str) -> Result<Vec<Self>, SafetyError> {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        match lower.as_str() {
            "all" => Ok(vec![
                AgentTarget::Claude,
                AgentTarget::Gemini,
                AgentTarget::Codex,
                AgentTarget::OpenCode,
                AgentTarget::Generic,
            ]),
            "claude" => Ok(vec![AgentTarget::Claude]),
            "gemini" => Ok(vec![AgentTarget::Gemini]),
            "codex" => Ok(vec![AgentTarget::Codex]),
            "opencode" => Ok(vec![AgentTarget::OpenCode]),
            "generic" => Ok(vec![AgentTarget::Generic]),
            _ => Err(SafetyError::new(format!(
                "unknown --agent value '{}' (expected claude, gemini, codex, opencode, generic, or all)",
                sanitize_terminal_echo(trimmed)
            ))),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SetupPlanItem {
    pub agent: &'static str,
    pub label: &'static str,
    pub snippet_path: String,
    pub target_hint: &'static str,
    pub action: &'static str,
    pub snippet: &'static str,
}

#[derive(Debug, Clone)]
pub struct SetupReport {
    pub config_dir: String,
    pub marker_path: String,
    pub dry_run: bool,
    pub items: Vec<SetupPlanItem>,
}

impl SetupReport {
    pub fn to_json(&self) -> String {
        let mut items_json = String::from("[");
        for (idx, item) in self.items.iter().enumerate() {
            if idx > 0 {
                items_json.push(',');
            }
            items_json.push_str(&format!(
                "\n    {{\"agent\": {}, \"label\": {}, \"snippet_path\": {}, \"target_hint\": {}, \"action\": {}, \"snippet\": {}}}",
                json::escape(item.agent),
                json::escape(item.label),
                json::escape(&item.snippet_path),
                json::escape(item.target_hint),
                json::escape(item.action),
                json::escape(item.snippet),
            ));
        }
        if !self.items.is_empty() {
            items_json.push_str("\n  ");
        }
        items_json.push(']');

        format!(
            concat!(
                "{{\n",
                "  \"schema_version\": 1,\n",
                "  \"tool\": \"rustport\",\n",
                "  \"command\": \"setup\",\n",
                "  \"config_dir\": {},\n",
                "  \"marker_path\": {},\n",
                "  \"dry_run\": {},\n",
                "  \"items\": {}\n",
                "}}\n"
            ),
            json::escape(&self.config_dir),
            json::escape(&self.marker_path),
            self.dry_run,
            items_json,
        )
    }

    pub fn to_human(&self) -> String {
        let mut out = String::new();
        let mode = if self.dry_run { "dry-run" } else { "applied" };
        out.push_str(&format!("rustport setup ({mode})\n"));
        out.push_str(&format!("  config dir: {}\n", self.config_dir));
        out.push_str("  note: existing agent settings files are never modified automatically.\n");
        out.push_str("  integrations:\n");
        for item in &self.items {
            out.push_str(&format!(
                "    - {} [{}]: {} -> merge into {}\n",
                item.label, item.action, item.snippet_path, item.target_hint
            ));
        }
        out.push_str("  mcp snippet (JSON):\n");
        for line in MCP_SNIPPET_JSON.lines() {
            out.push_str(&format!("    {line}\n"));
        }
        out
    }
}

fn is_safe_base_dir(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty()
        || raw.len() > 4096
        || raw.chars().any(|c| c.is_control())
        || raw.starts_with("\\\\")
        || raw.starts_with("//")
        || raw.starts_with("\\/")
        || raw.starts_with("/\\")
    {
        return false;
    }
    if !path.is_absolute() {
        return false;
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    true
}

/// Resolve the per-user configuration directory (`<config>/rustport`) safely
/// using only `std::env`, returning `None` if no valid absolute directory is set.
pub fn resolve_config_dir() -> Option<PathBuf> {
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
        let p = PathBuf::from(xdg);
        if is_safe_base_dir(&p) {
            return Some(p.join(APP_DIR_NAME));
        }
    }
    if cfg!(windows) {
        if let Some(appdata) = env::var_os("APPDATA") {
            let p = PathBuf::from(appdata);
            if is_safe_base_dir(&p) {
                return Some(p.join(APP_DIR_NAME));
            }
        }
    }
    if let Some(home) = env::var_os("HOME") {
        let p = PathBuf::from(home);
        if is_safe_base_dir(&p) {
            return Some(p.join(".config").join(APP_DIR_NAME));
        }
    }
    if cfg!(windows) {
        if let Some(profile) = env::var_os("USERPROFILE") {
            let p = PathBuf::from(profile);
            if is_safe_base_dir(&p) {
                return Some(p.join(".config").join(APP_DIR_NAME));
            }
        }
    }
    None
}

/// Return the path to the one-time first-run onboarding marker file.
pub fn onboarding_marker_path() -> Option<PathBuf> {
    resolve_config_dir().map(|d| d.join(ONBOARDING_MARKER_NAME))
}

/// Return `true` if the onboarding marker entry already exists without
/// following symlinks.
pub fn has_onboarding_seen(config_dir: &Path) -> bool {
    let marker = config_dir.join(ONBOARDING_MARKER_NAME);
    fs::symlink_metadata(&marker).is_ok()
}

/// Decide lazily whether to prompt the user for first-run plugin/MCP onboarding.
/// `probe_tty` is only invoked after every cheap guard passes.
pub fn should_prompt_onboarding<F: FnOnce() -> bool>(
    cmd: &str,
    args: &[String],
    marker_exists: bool,
    env_disabled: bool,
    probe_tty: F,
) -> bool {
    if env_disabled || marker_exists {
        return false;
    }
    if matches!(
        cmd,
        "mcp" | "setup" | "completions" | "version" | "help" | "-V" | "--version" | "-h" | "--help"
    ) {
        return false;
    }
    if args
        .iter()
        .any(|a| matches!(a.as_str(), "--json" | "--no-prompt" | "-h" | "--help"))
    {
        return false;
    }
    probe_tty()
}

/// True when `RUSTPORT_NO_ONBOARD` is set to a truthy value (`1`, `true`, `yes`).
pub fn onboarding_disabled_by_env() -> bool {
    env::var("RUSTPORT_NO_ONBOARD")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

/// Ensure `config_dir` exists without calling `fs::create_dir_all` on any
/// unverified ancestor path. Walks up to the nearest existing ancestor,
/// verifies it is a real directory (not a symlink), then creates remaining
/// segments via `safety::create_dir_all_no_symlink`.
fn ensure_config_dir_no_symlink(config_dir: &Path) -> Result<PathBuf, SafetyError> {
    if !is_safe_base_dir(config_dir) {
        return Err(SafetyError::new(
            "safety block: config directory must be an absolute path without traversal or control chars",
        ));
    }
    let mut existing_ancestor: Option<&Path> = None;
    for ancestor in config_dir.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(SafetyError::new(
                        "safety block: config directory ancestor must be a real directory, not a symlink",
                    ));
                }
                existing_ancestor = Some(ancestor);
                break;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            // POSIX returns ENOTDIR (20 on Linux/macOS/Android) when a path segment
            // beneath a regular file is probed. Kept as raw_os_error for MSRV 1.70
            // (ErrorKind::NotADirectory stabilized in Rust 1.83).
            Err(e) if cfg!(unix) && e.raw_os_error() == Some(20) => {
                return Err(SafetyError::new(
                    "safety block: config directory ancestor must be a real directory, not a symlink",
                ));
            }
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "failed to inspect config directory ancestor: {e}"
                )));
            }
        }
    }
    let root = existing_ancestor.ok_or_else(|| {
        SafetyError::new("safety block: could not locate an existing safe config directory root")
    })?;
    let rel = config_dir.strip_prefix(root).map_err(|_| {
        SafetyError::new("safety block: failed to compute relative config directory path")
    })?;
    if rel.as_os_str().is_empty() {
        return Ok(root.to_path_buf());
    }
    safety::create_dir_all_no_symlink(root, rel)
}

/// Write the one-time onboarding marker safely without following symlinks.
pub fn mark_onboarding_seen(config_dir: &Path) -> Result<(), SafetyError> {
    let root = ensure_config_dir_no_symlink(config_dir)?;
    let marker = root.join(ONBOARDING_MARKER_NAME);
    // Rely directly on atomic nofollow creation instead of a racy `marker.exists()` check.
    let Some(mut staged) = safety::open_staged_write_nofollow(&marker, false)? else {
        return Ok(());
    };
    staged
        .file_mut()
        .write_all(b"1\n")
        .map_err(|e| SafetyError::runtime(format!("failed to write onboarding marker: {e}")))?;
    staged.commit()
}

pub fn run_onboarding_prompt_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
) -> Result<bool, SafetyError> {
    write!(
        writer,
        "First time running rustport! Set up AI agent plugin / MCP server snippets now? [y/N]: "
    )
    .map_err(|e| SafetyError::runtime(format!("failed to write onboarding prompt: {e}")))?;
    writer
        .flush()
        .map_err(|e| SafetyError::runtime(format!("failed to flush onboarding prompt: {e}")))?;
    let mut buf = Vec::new();
    let n = io::Read::take(reader, MAX_SETUP_PROMPT_BYTES as u64 + 1)
        .read_until(b'\n', &mut buf)
        .map_err(|e| SafetyError::runtime(format!("failed to read onboarding response: {e}")))?;
    if n == 0 {
        let _ = writeln!(writer);
        return Err(SafetyError::new("unexpected EOF on stdin"));
    }
    if buf.len() > MAX_SETUP_PROMPT_BYTES {
        return Err(SafetyError::new(format!(
            "input line exceeds {MAX_SETUP_PROMPT_BYTES}-byte limit"
        )));
    }
    let raw_str = String::from_utf8_lossy(&buf);
    let trimmed = raw_str.trim();
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "" | "n" | "no" => Ok(false),
        "y" | "yes" => Ok(true),
        _ => {
            let safe = sanitize_terminal_echo(trimmed);
            Err(SafetyError::new(format!(
                "invalid yes/no response: '{safe}' (expected y or n)"
            )))
        }
    }
}

/// Run the interactive first-run onboarding prompt on an interactive TTY.
/// Returns `Ok(true)` if the user wants to generate MCP/plugin snippets now.
pub fn prompt_onboarding() -> Result<bool, SafetyError> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() || !io::stderr().is_terminal() {
        return Ok(false);
    }
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stderr = io::stderr().lock();
    run_onboarding_prompt_io(&mut reader, &mut stderr)
}

/// Plan or write non-destructive standalone MCP config snippets into `config_dir`.
/// Never modifies existing user agent configuration files directly.
pub fn run_setup(
    targets: &[AgentTarget],
    dry_run: bool,
    force: bool,
    override_dir: Option<&Path>,
) -> Result<SetupReport, SafetyError> {
    let config_dir = match override_dir {
        Some(p) => p.to_path_buf(),
        None => resolve_config_dir().ok_or_else(|| {
            SafetyError::runtime(
                "could not resolve a safe user config directory (set HOME, XDG_CONFIG_HOME, or APPDATA)",
            )
        })?,
    };
    if !is_safe_base_dir(&config_dir) {
        return Err(SafetyError::new(
            "safety block: setup config directory must be an absolute path without traversal or control chars",
        ));
    }

    let root = if dry_run {
        config_dir.clone()
    } else {
        ensure_config_dir_no_symlink(&config_dir)?
    };

    let mut items = Vec::with_capacity(targets.len());
    for target in targets {
        let fname = target.snippet_file_name();
        let dest = root.join(fname);
        let exists = match fs::symlink_metadata(&dest) {
            Ok(_) => true,
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "failed to inspect setup snippet '{fname}': {e}"
                )));
            }
        };
        let action = if exists && !force {
            "skip_exists"
        } else if dry_run {
            "would_write"
        } else if let Some(mut staged) = safety::open_staged_write_nofollow(&dest, force)? {
            staged
                .file_mut()
                .write_all(target.snippet().as_bytes())
                .map_err(|e| {
                    SafetyError::runtime(format!("failed to write setup snippet '{fname}': {e}"))
                })?;
            staged.commit()?;
            "written"
        } else {
            "skip_exists"
        };
        items.push(SetupPlanItem {
            agent: target.as_str(),
            label: target.label(),
            snippet_path: dest.to_string_lossy().replace('\\', "/"),
            target_hint: target.target_hint(),
            action,
            snippet: target.snippet(),
        });
    }

    let marker_path = root
        .join(ONBOARDING_MARKER_NAME)
        .to_string_lossy()
        .replace('\\', "/");

    Ok(SetupReport {
        config_dir: root.to_string_lossy().replace('\\', "/"),
        marker_path,
        dry_run,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_prompt_onboarding_matrix() {
        let panic_probe = || -> bool { panic!("probe_tty must not be called when skipped") };
        assert!(!should_prompt_onboarding("mcp", &[], false, false, panic_probe));
        assert!(!should_prompt_onboarding("setup", &[], false, false, panic_probe));
        assert!(!should_prompt_onboarding("completions", &[], false, false, panic_probe));
        assert!(!should_prompt_onboarding("--version", &[], false, false, panic_probe));
        assert!(!should_prompt_onboarding("--help", &[], false, false, panic_probe));
        assert!(!should_prompt_onboarding("scan", &["--json".into()], false, false, panic_probe));
        assert!(!should_prompt_onboarding("scan", &["--no-prompt".into()], false, false, panic_probe));
        assert!(!should_prompt_onboarding("scan", &[], true, false, panic_probe));
        assert!(!should_prompt_onboarding("scan", &[], false, true, panic_probe));
        assert!(!should_prompt_onboarding("scan", &[], false, false, || false));
        assert!(should_prompt_onboarding("scan", &[], false, false, || true));
    }

    #[test]
    fn onboarding_prompt_parses_yes_no_eof_oversize_and_sanitizes_echo() {
        let mut out = Vec::new();
        let mut r_yes = io::Cursor::new(&b"yes\n"[..]);
        assert!(run_onboarding_prompt_io(&mut r_yes, &mut out).unwrap());
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(text.contains("Set up AI agent plugin / MCP server snippets now? [y/N]: "));

        let mut r_enter = io::Cursor::new(&b"\n"[..]);
        assert!(!run_onboarding_prompt_io(&mut r_enter, &mut out).unwrap());

        let mut r_eof = io::Cursor::new(&b""[..]);
        let err_eof = run_onboarding_prompt_io(&mut r_eof, &mut out).unwrap_err();
        assert_eq!(err_eof.kind, safety::ErrorKind::Safety);

        let big = vec![b'y'; MAX_SETUP_PROMPT_BYTES + 1];
        let mut r_big = io::Cursor::new(big);
        let err_big = run_onboarding_prompt_io(&mut r_big, &mut out).unwrap_err();
        assert_eq!(err_big.kind, safety::ErrorKind::Safety);

        let hostile = b"\x1b[31m\x1bP1$qbad\x1b\\\xE2\x80\xAEwat\n";
        let mut r_bad = io::Cursor::new(&hostile[..]);
        let err = run_onboarding_prompt_io(&mut r_bad, &mut out).unwrap_err();
        let s = err.to_string();
        assert!(!s.contains('\x1b'), "{s}");
        assert!(!s.contains('\u{202E}'), "{s}");
        assert!(s.contains("'wat'"), "{s}");
    }

    #[test]
    fn setup_dry_run_writes_nothing_and_respects_existing_files_without_force() {
        let tmp = env::current_dir()
            .unwrap()
            .join("target")
            .join("rustport-setup-test");
        let _ = fs::remove_dir_all(&tmp);
        let targets = AgentTarget::parse("all").unwrap();

        // Dry-run must not create the directory or any snippet files.
        let dry = run_setup(&targets, true, false, Some(&tmp)).unwrap();
        assert!(dry.dry_run);
        assert_eq!(dry.items.len(), 5);
        assert!(dry.items.iter().all(|i| i.action == "would_write"));
        assert!(!tmp.exists());
        assert!(dry.to_json().contains("\"schema_version\": 1"));

        // Real write creates snippets atomically (including nested missing parents).
        let nested = tmp.join("nested").join("cfg");
        let applied = run_setup(&targets, false, false, Some(&nested)).unwrap();
        assert!(applied.items.iter().all(|i| i.action == "written"));
        assert!(nested.join("mcp.claude.json").is_file());
        assert!(nested.join("mcp.codex.toml").is_file());

        // Re-running without --force skips existing files.
        let again = run_setup(&targets, false, false, Some(&nested)).unwrap();
        assert!(again.items.iter().all(|i| i.action == "skip_exists"));

        // Re-running with --force overwrites existing files.
        let forced = run_setup(&targets, false, true, Some(&nested)).unwrap();
        assert!(forced.items.iter().all(|i| i.action == "written"));

        // Marker check & atomic creation are idempotent.
        assert!(!has_onboarding_seen(&nested));
        mark_onboarding_seen(&nested).unwrap();
        assert!(has_onboarding_seen(&nested));
        mark_onboarding_seen(&nested).unwrap();

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn agent_target_parse_preserves_case_and_sanitizes_dcs() {
        assert_eq!(AgentTarget::parse("claude").unwrap(), vec![AgentTarget::Claude]);
        let err_case = AgentTarget::parse("MyAgent").unwrap_err().to_string();
        assert!(err_case.contains("'MyAgent'"), "{err_case}");

        let err_dcs = AgentTarget::parse("\x1bP1$qbad\x1b\\Nope")
            .unwrap_err()
            .to_string();
        assert!(!err_dcs.contains('\x1b'), "{err_dcs}");
        assert!(!err_dcs.contains("1$qbad"), "{err_dcs}");
        assert!(err_dcs.contains("'Nope'"), "{err_dcs}");
    }

    #[test]
    fn safe_base_dir_validation_edges() {
        assert!(!is_safe_base_dir(Path::new("")));
        assert!(!is_safe_base_dir(Path::new("relative/path")));
        assert!(!is_safe_base_dir(Path::new("\\\\server\\share")));
        assert!(!is_safe_base_dir(Path::new("//server/share")));
        assert!(!is_safe_base_dir(Path::new("\\/server/share")));
        assert!(!is_safe_base_dir(Path::new("/\\server/share")));

        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let exact = format!("{root}{}", "a".repeat(4096 - root.len()));
        assert_eq!(exact.len(), 4096);
        assert!(is_safe_base_dir(Path::new(&exact)));

        let too_long = format!("{root}{}", "a".repeat(4097 - root.len()));
        assert_eq!(too_long.len(), 4097);
        assert!(!is_safe_base_dir(Path::new(&too_long)));

        let traversal = format!("{root}foo/../bar");
        assert!(!is_safe_base_dir(Path::new(&traversal)));
        let ctl = format!("{root}foo\nbar");
        assert!(!is_safe_base_dir(Path::new(&ctl)));
    }

    #[test]
    fn ensure_config_dir_rejects_non_dir_ancestor() {
        let tmp = env::current_dir()
            .unwrap()
            .join("target")
            .join("rustport-setup-nondir-test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let file_ancestor = tmp.join("blocker_file");
        fs::write(&file_ancestor, b"not a dir").unwrap();

        let err = ensure_config_dir_no_symlink(&file_ancestor.join("sub")).unwrap_err();
        assert_eq!(err.kind, safety::ErrorKind::Safety);
        assert!(err.to_string().contains("real directory"), "{err}");

        let _ = fs::remove_dir_all(&tmp);
    }
}
