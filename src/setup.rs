//! Std-only interactive first-run onboarding and `rustport setup` helper.
//!
//! Because `cargo install` intentionally does not execute interactive
//! post-install hooks, `rustport` offers optional plugin/skill and MCP server
//! integration setup:
//! - Automatically on bare `rustport` (no subcommand) in an interactive TTY
//!   when the global onboarding marker does not yet exist.
//! - Once via a `[y/N]` prompt on `stderr` for human interactive subcommands
//!   when the global onboarding marker does not yet exist.
//! - Anytime on demand via `rustport setup` (default **project-level** scope,
//!   global with `-g` / `--global`, mirroring `npx skills add` & `npx add-mcp`
//!   conventions inside a pure `cargo install rustport` binary).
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
const PROJECT_CONFIG_DIR_NAME: &str = ".rustport";
const CANONICAL_SKILL_REL_DIR: &str = ".agents/skills/rustport";
const SKILL_MD_CONTENT: &str = include_str!("../skills/rustport/SKILL.md");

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
pub enum SetupScope {
    Project,
    Global,
}

impl SetupScope {
    pub fn as_str(self) -> &'static str {
        match self {
            SetupScope::Project => "project",
            SetupScope::Global => "global",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupComponents {
    pub mcp: bool,
    pub plugin: bool,
}

impl Default for SetupComponents {
    fn default() -> Self {
        Self {
            mcp: true,
            plugin: true,
        }
    }
}

impl SetupComponents {
    pub fn is_empty(self) -> bool {
        !self.mcp && !self.plugin
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkillInstallMode {
    #[default]
    Copy,
    Symlink,
}

impl SkillInstallMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SkillInstallMode::Copy => "copy",
            SkillInstallMode::Symlink => "symlink",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentTarget {
    Claude,
    Gemini,
    Codex,
    Cursor,
    Antigravity,
    OpenCode,
    Generic,
}

impl AgentTarget {
    pub const ALL: &'static [AgentTarget] = &[
        AgentTarget::Claude,
        AgentTarget::Gemini,
        AgentTarget::Codex,
        AgentTarget::Cursor,
        AgentTarget::Antigravity,
        AgentTarget::OpenCode,
        AgentTarget::Generic,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AgentTarget::Claude => "claude",
            AgentTarget::Gemini => "gemini",
            AgentTarget::Codex => "codex",
            AgentTarget::Cursor => "cursor",
            AgentTarget::Antigravity => "antigravity",
            AgentTarget::OpenCode => "opencode",
            AgentTarget::Generic => "generic",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AgentTarget::Claude => "Claude Code",
            AgentTarget::Gemini => "Gemini CLI",
            AgentTarget::Codex => "OpenAI Codex",
            AgentTarget::Cursor => "Cursor",
            AgentTarget::Antigravity => "Antigravity",
            AgentTarget::OpenCode => "OpenCode",
            AgentTarget::Generic => "Generic MCP client",
        }
    }

    pub fn snippet_file_name(self) -> &'static str {
        match self {
            AgentTarget::Claude => "mcp.claude.json",
            AgentTarget::Gemini => "mcp.gemini.json",
            AgentTarget::Codex => "mcp.codex.toml",
            AgentTarget::Cursor => "mcp.cursor.json",
            AgentTarget::Antigravity => "mcp.antigravity.json",
            AgentTarget::OpenCode => "mcp.opencode.json",
            AgentTarget::Generic => "mcp.json",
        }
    }

    pub fn target_hint(self) -> &'static str {
        match self {
            AgentTarget::Claude => "~/.claude/settings.json (or project .mcp.json)",
            AgentTarget::Gemini => "~/.gemini/settings.json (or gemini-extension.json)",
            AgentTarget::Codex => "~/.codex/config.toml (or project .codex/config.toml)",
            AgentTarget::Cursor => "~/.cursor/mcp.json (or project .cursor/mcp.json)",
            AgentTarget::Antigravity => "~/.gemini/antigravity/mcp_config.json (or project .agent/mcp.json)",
            AgentTarget::OpenCode => "~/.config/opencode/opencode.json (or project .opencode/opencode.json)",
            AgentTarget::Generic => "Your MCP client configuration file",
        }
    }

    pub fn skill_rel_dir(self, scope: SetupScope) -> &'static str {
        match (self, scope) {
            (AgentTarget::Claude, _) => ".claude/skills/rustport",
            (AgentTarget::Gemini, _) => ".gemini/skills/rustport",
            (AgentTarget::Codex, _) => ".codex/skills/rustport",
            (AgentTarget::Cursor, _) => ".cursor/skills/rustport",
            (AgentTarget::Antigravity, SetupScope::Project) => ".agent/skills/rustport",
            (AgentTarget::Antigravity, SetupScope::Global) => ".gemini/antigravity/global_skills/rustport",
            (AgentTarget::OpenCode, SetupScope::Project) => ".opencode/skills/rustport",
            (AgentTarget::OpenCode, SetupScope::Global) => ".config/opencode/skills/rustport",
            (AgentTarget::Generic, _) => ".agents/skills/rustport",
        }
    }

    pub fn detect_markers(self, scope: SetupScope) -> &'static [&'static str] {
        match (self, scope) {
            (AgentTarget::Claude, _) => &[".claude", ".mcp.json"],
            (AgentTarget::Gemini, _) => &[".gemini", "gemini-extension.json"],
            (AgentTarget::Codex, _) => &[".codex"],
            (AgentTarget::Cursor, _) => &[".cursor"],
            (AgentTarget::Antigravity, SetupScope::Project) => &[".agent"],
            (AgentTarget::Antigravity, SetupScope::Global) => &[".gemini/antigravity"],
            (AgentTarget::OpenCode, SetupScope::Project) => &[".opencode"],
            (AgentTarget::OpenCode, SetupScope::Global) => &[".config/opencode"],
            (AgentTarget::Generic, _) => &[".agents"],
        }
    }

    pub fn snippet(self) -> &'static str {
        match self {
            AgentTarget::Codex => CODEX_SNIPPET_TOML,
            AgentTarget::Claude
            | AgentTarget::Gemini
            | AgentTarget::Cursor
            | AgentTarget::Antigravity
            | AgentTarget::OpenCode
            | AgentTarget::Generic => MCP_SNIPPET_JSON,
        }
    }

    pub fn parse(raw: &str) -> Result<Vec<Self>, SafetyError> {
        let mut out = Vec::new();
        for part in raw.split(',') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            match lower.as_str() {
                "all" => {
                    for t in Self::ALL {
                        if !out.contains(t) {
                            out.push(*t);
                        }
                    }
                }
                "claude" | "claude-code" => push_unique(&mut out, AgentTarget::Claude),
                "gemini" | "gemini-cli" => push_unique(&mut out, AgentTarget::Gemini),
                "codex" => push_unique(&mut out, AgentTarget::Codex),
                "cursor" => push_unique(&mut out, AgentTarget::Cursor),
                "antigravity" => push_unique(&mut out, AgentTarget::Antigravity),
                "opencode" => push_unique(&mut out, AgentTarget::OpenCode),
                "generic" => push_unique(&mut out, AgentTarget::Generic),
                _ => {
                    return Err(SafetyError::new(format!(
                        "unknown --agent value '{}' (expected claude, gemini, codex, cursor, antigravity, opencode, generic, or all)",
                        sanitize_terminal_echo(trimmed)
                    )));
                }
            }
        }
        if out.is_empty() {
            return Err(SafetyError::new(
                "missing --agent value (expected claude, gemini, codex, cursor, antigravity, opencode, generic, or all)",
            ));
        }
        Ok(out)
    }
}

fn push_unique(vec: &mut Vec<AgentTarget>, target: AgentTarget) {
    if !vec.contains(&target) {
        vec.push(target);
    }
}

#[derive(Debug, Clone)]
pub struct SetupPlanItem {
    pub agent: &'static str,
    pub label: &'static str,
    pub kind: &'static str,
    pub detected: bool,
    pub snippet_path: String,
    pub target_hint: &'static str,
    pub action: &'static str,
    pub snippet: &'static str,
}

#[derive(Debug, Clone)]
pub struct SetupReport {
    pub scope: &'static str,
    pub config_dir: String,
    pub marker_path: String,
    pub dry_run: bool,
    pub mcp: bool,
    pub plugin: bool,
    pub install_mode: &'static str,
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
                "\n    {{\"agent\": {}, \"label\": {}, \"kind\": {}, \"detected\": {}, \"snippet_path\": {}, \"target_hint\": {}, \"action\": {}, \"snippet\": {}}}",
                json::escape(item.agent),
                json::escape(item.label),
                json::escape(item.kind),
                item.detected,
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
                "  \"scope\": {},\n",
                "  \"config_dir\": {},\n",
                "  \"marker_path\": {},\n",
                "  \"dry_run\": {},\n",
                "  \"mcp\": {},\n",
                "  \"plugin\": {},\n",
                "  \"install_mode\": {},\n",
                "  \"items\": {}\n",
                "}}\n"
            ),
            json::escape(self.scope),
            json::escape(&self.config_dir),
            json::escape(&self.marker_path),
            self.dry_run,
            self.mcp,
            self.plugin,
            json::escape(self.install_mode),
            items_json,
        )
    }

    pub fn to_human(&self) -> String {
        let mut out = String::new();
        let mode = if self.dry_run { "dry-run" } else { "applied" };
        out.push_str(&format!("rustport setup ({}, {mode})\n", self.scope));
        out.push_str(&format!("  config dir: {}\n", self.config_dir));
        if self.plugin {
            out.push_str(&format!(
                "  components: mcp={}, plugin={} (install_mode={})\n",
                self.mcp, self.plugin, self.install_mode
            ));
        } else {
            out.push_str(&format!(
                "  components: mcp={}, plugin={}\n",
                self.mcp, self.plugin
            ));
        }
        out.push_str("  note: existing agent settings files are never modified automatically.\n");
        if self.items.is_empty() {
            out.push_str("  integrations: (none selected)\n");
            return out;
        }
        out.push_str("  integrations:\n");
        for item in &self.items {
            let det = if item.detected { " (detected)" } else { "" };
            out.push_str(&format!(
                "    - {} [{}:{}]{det}: {} -> {}\n",
                item.label, item.kind, item.action, item.snippet_path, item.target_hint
            ));
        }
        if self.mcp {
            out.push_str("  mcp snippet (JSON):\n");
            for line in MCP_SNIPPET_JSON.lines() {
                out.push_str(&format!("    {line}\n"));
            }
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

/// Resolve the per-user global home directory safely using only `std::env`.
pub fn resolve_home_dir() -> Option<PathBuf> {
    if let Some(home) = env::var_os("HOME") {
        let p = PathBuf::from(home);
        if is_safe_base_dir(&p) {
            return Some(p);
        }
    }
    if cfg!(windows) {
        if let Some(profile) = env::var_os("USERPROFILE") {
            let p = PathBuf::from(profile);
            if is_safe_base_dir(&p) {
                return Some(p);
            }
        }
    }
    None
}

/// Resolve the per-user global configuration directory (`<config>/rustport`)
/// safely using only `std::env`, returning `None` if no valid absolute dir is set.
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
    resolve_home_dir().map(|h| h.join(".config").join(APP_DIR_NAME))
}

/// Resolve the target base directory for `scope`:
/// - `Project`: current working directory
/// - `Global`: user home directory
pub fn resolve_scope_root(scope: SetupScope) -> Option<PathBuf> {
    match scope {
        SetupScope::Project => env::current_dir().ok().filter(|p| is_safe_base_dir(p)),
        SetupScope::Global => resolve_home_dir(),
    }
}

/// Resolve the snippet config directory for `scope`:
/// - `Project`: `<cwd>/.rustport`
/// - `Global`: `<XDG_CONFIG_HOME|APPDATA|HOME/.config>/rustport`
pub fn resolve_snippet_dir(scope: SetupScope) -> Option<PathBuf> {
    match scope {
        SetupScope::Project => env::current_dir()
            .ok()
            .filter(|p| is_safe_base_dir(p))
            .map(|p| p.join(PROJECT_CONFIG_DIR_NAME)),
        SetupScope::Global => resolve_config_dir(),
    }
}

/// Detect which agent harnesses appear present under `base_dir` for `scope`.
/// Uses `symlink_metadata` so symlinks are never followed.
pub fn detect_installed_agents(scope: SetupScope, base_dir: &Path) -> Vec<AgentTarget> {
    let mut found = Vec::new();
    for target in AgentTarget::ALL {
        let detected = target.detect_markers(scope).iter().any(|marker| {
            let candidate = base_dir.join(marker);
            let expects_file = marker.ends_with(".json");
            match fs::symlink_metadata(&candidate) {
                Ok(meta) if !meta.file_type().is_symlink() => {
                    if expects_file {
                        meta.is_file()
                    } else {
                        meta.is_dir()
                    }
                }
                _ => false,
            }
        });
        if detected {
            found.push(*target);
        }
    }
    found
}

/// Render supported harnesses and detection status for `rustport setup --list`.
pub fn format_agent_list(scope: SetupScope, base_dir: &Path, as_json: bool) -> String {
    let detected = detect_installed_agents(scope, base_dir);
    if as_json {
        let mut items = String::from("[");
        for (idx, target) in AgentTarget::ALL.iter().enumerate() {
            if idx > 0 {
                items.push(',');
            }
            let is_det = detected.contains(target);
            items.push_str(&format!(
                "\n    {{\"agent\": {}, \"label\": {}, \"detected\": {}, \"mcp_snippet\": {}, \"skill_dir\": {}, \"target_hint\": {}}}",
                json::escape(target.as_str()),
                json::escape(target.label()),
                is_det,
                json::escape(target.snippet_file_name()),
                json::escape(target.skill_rel_dir(scope)),
                json::escape(target.target_hint()),
            ));
        }
        if !AgentTarget::ALL.is_empty() {
            items.push_str("\n  ");
        }
        items.push(']');
        return format!(
            concat!(
                "{{\n",
                "  \"schema_version\": 1,\n",
                "  \"tool\": \"rustport\",\n",
                "  \"command\": \"setup\",\n",
                "  \"scope\": {},\n",
                "  \"agents\": {}\n",
                "}}\n"
            ),
            json::escape(scope.as_str()),
            items,
        );
    }

    let mut out = format!("Supported agent harnesses (scope: {}):\n", scope.as_str());
    for target in AgentTarget::ALL {
        let mark = if detected.contains(target) {
            "[detected]"
        } else {
            "[available]"
        };
        out.push_str(&format!(
            "  {:<12} {:<11} {}  (skill: {})\n",
            target.as_str(),
            mark,
            target.label(),
            target.skill_rel_dir(scope),
        ));
    }
    out.push_str("\nExamples:\n");
    out.push_str("  rustport setup -a claude -a cursor --mcp\n");
    out.push_str("  rustport setup -a antigravity --plugin -g\n");
    out.push_str("  rustport setup --all --yes\n");
    out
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

/// Decide lazily whether bare `rustport` (no subcommand) should auto-launch the
/// interactive setup wizard on first run.
pub fn should_auto_setup_bare_command<F: FnOnce() -> bool>(
    marker_exists: bool,
    env_disabled: bool,
    probe_tty: F,
) -> bool {
    if env_disabled || marker_exists {
        return false;
    }
    probe_tty()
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

/// True when `RUSTPORT_NO_ONBOARD` or `CI` is set to a truthy value (`1`, `true`, `yes`).
pub fn onboarding_disabled_by_env() -> bool {
    for key in ["RUSTPORT_NO_ONBOARD", "CI"] {
        let disabled = env::var(key)
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);
        if disabled {
            return true;
        }
    }
    false
}

/// Ensure `config_dir` exists without calling `fs::create_dir_all` on any
/// unverified ancestor path. Walks up to the nearest existing ancestor,
/// verifies it is a real directory (not a symlink), then creates remaining
/// segments via `safety::create_dir_all_no_symlink`.
/// Read-only validation verifying `config_dir` is safe and has no symlink or
/// non-directory ancestors. Returns the nearest existing safe ancestor root.
fn validate_config_dir_no_symlink(config_dir: &Path) -> Result<&Path, SafetyError> {
    if !is_safe_base_dir(config_dir) {
        return Err(SafetyError::new(
            "safety block: config directory must be an absolute path without traversal or control chars",
        ));
    }
    for ancestor in config_dir.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(SafetyError::new(
                        "safety block: config directory ancestor must be a real directory, not a symlink",
                    ));
                }
                return Ok(ancestor);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            // POSIX returns ENOTDIR (20 on Linux/macOS/Android) when a path segment
            // beneath a regular file is probed. Kept as raw_os_error for MSRV 1.70
            // (ErrorKind::NotADirectory stabilized in Rust 1.83).
            // Windows returns ERROR_DIRECTORY (267) when traversing beneath a file.
            Err(e)
                if (cfg!(unix) && e.raw_os_error() == Some(20))
                    || (cfg!(windows) && e.raw_os_error() == Some(267)) =>
            {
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
    Err(SafetyError::new(
        "safety block: could not locate an existing safe config directory root",
    ))
}

fn ensure_config_dir_no_symlink(config_dir: &Path) -> Result<PathBuf, SafetyError> {
    let root = validate_config_dir_no_symlink(config_dir)?;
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

fn read_prompt_line<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
) -> Result<String, SafetyError> {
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
    Ok(String::from_utf8_lossy(&buf).into_owned())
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
    let raw_str = read_prompt_line(reader, writer)?;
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

/// Interactive setup wizard mirroring `npx skills add` & `npx add-mcp` UX:
/// pre-selects detected harnesses, lets user pick harnesses + optional MCP/Plugin.
/// Returns `Ok(None)` when the user chooses to skip.
pub fn run_setup_wizard_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    scope: SetupScope,
    detected: &[AgentTarget],
) -> Result<Option<(Vec<AgentTarget>, SetupComponents, SkillInstallMode)>, SafetyError> {
    writeln!(writer, "rustport setup wizard (scope: {})", scope.as_str())
        .map_err(|e| SafetyError::runtime(format!("failed to write wizard output: {e}")))?;
    for (idx, target) in AgentTarget::ALL.iter().enumerate() {
        let mark = if detected.contains(target) { "*" } else { " " };
        writeln!(
            writer,
            "  [{}] {} {} ({})",
            idx + 1,
            mark,
            target.label(),
            target.as_str()
        )
        .map_err(|e| SafetyError::runtime(format!("failed to write wizard output: {e}")))?;
    }
    let default_hint = if detected.is_empty() {
        "all".to_string()
    } else {
        detected
            .iter()
            .map(|t| t.as_str())
            .collect::<Vec<_>>()
            .join(",")
    };
    write!(
        writer,
        "Select agents (comma-separated numbers/ids, 'all', 'skip', or Enter for [{default_hint}]): "
    )
    .map_err(|e| SafetyError::runtime(format!("failed to write wizard prompt: {e}")))?;
    writer
        .flush()
        .map_err(|e| SafetyError::runtime(format!("failed to flush wizard prompt: {e}")))?;

    let raw_agents = read_prompt_line(reader, writer)?;
    let trimmed_agents = raw_agents.trim();
    let targets = if trimmed_agents.is_empty() {
        if detected.is_empty() {
            AgentTarget::ALL.to_vec()
        } else {
            detected.to_vec()
        }
    } else if matches!(trimmed_agents.to_ascii_lowercase().as_str(), "skip" | "none" | "n" | "no") {
        return Ok(None);
    } else {
        parse_wizard_agent_selection(trimmed_agents)?
    };

    write!(
        writer,
        "Install components: [1] Both MCP + Plugin/Skill (default), [2] MCP only, [3] Plugin/Skill only, [4] Skip: "
    )
    .map_err(|e| SafetyError::runtime(format!("failed to write component prompt: {e}")))?;
    writer
        .flush()
        .map_err(|e| SafetyError::runtime(format!("failed to flush component prompt: {e}")))?;

    let raw_comp = read_prompt_line(reader, writer)?;
    let comp_trim = raw_comp.trim();
    let components = match comp_trim.to_ascii_lowercase().as_str() {
        "" | "1" | "both" => SetupComponents {
            mcp: true,
            plugin: true,
        },
        "2" | "mcp" => SetupComponents {
            mcp: true,
            plugin: false,
        },
        "3" | "plugin" | "skill" => SetupComponents {
            mcp: false,
            plugin: true,
        },
        "4" | "skip" | "none" | "n" | "no" => return Ok(None),
        _ => {
            return Err(SafetyError::new(format!(
                "invalid component choice: '{}' (expected 1, 2, 3, or 4)",
                sanitize_terminal_echo(comp_trim)
            )));
        }
    };

    let install_mode = if components.plugin {
        write!(
            writer,
            "Plugin install mode: [1] Dedicated copy (default), [2] Symlink via .agents/skills/rustport: "
        )
        .map_err(|e| SafetyError::runtime(format!("failed to write install mode prompt: {e}")))?;
        writer
            .flush()
            .map_err(|e| SafetyError::runtime(format!("failed to flush install mode prompt: {e}")))?;
        let raw_mode = read_prompt_line(reader, writer)?;
        let mode_trim = raw_mode.trim();
        match mode_trim.to_ascii_lowercase().as_str() {
            "" | "1" | "copy" | "dedicated" => SkillInstallMode::Copy,
            "2" | "symlink" | "link" => SkillInstallMode::Symlink,
            _ => {
                return Err(SafetyError::new(format!(
                    "invalid install mode choice: '{}' (expected 1/copy or 2/symlink)",
                    sanitize_terminal_echo(mode_trim)
                )));
            }
        }
    } else {
        SkillInstallMode::Copy
    };

    Ok(Some((targets, components, install_mode)))
}

fn parse_wizard_agent_selection(raw: &str) -> Result<Vec<AgentTarget>, SafetyError> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        if let Ok(num) = token.parse::<usize>() {
            if (1..=AgentTarget::ALL.len()).contains(&num) {
                push_unique(&mut out, AgentTarget::ALL[num - 1]);
                continue;
            }
            return Err(SafetyError::new(format!(
                "invalid agent number '{num}' (expected 1..={})",
                AgentTarget::ALL.len()
            )));
        }
        for target in AgentTarget::parse(token)? {
            push_unique(&mut out, target);
        }
    }
    if out.is_empty() {
        return Err(SafetyError::new("no agents selected"));
    }
    Ok(out)
}

/// Run the interactive first-run onboarding prompt on an interactive TTY.
/// Returns `Ok(true)` if the user wants to generate MCP/plugin snippets now.
pub fn prompt_onboarding() -> Result<bool, SafetyError> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Ok(false);
    }
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stderr = io::stderr().lock();
    run_onboarding_prompt_io(&mut reader, &mut stderr)
}

/// Run the interactive setup wizard on an interactive TTY.
pub fn prompt_setup_wizard(
    scope: SetupScope,
    detected: &[AgentTarget],
) -> Result<Option<(Vec<AgentTarget>, SetupComponents, SkillInstallMode)>, SafetyError> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Ok(None);
    }
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stderr = io::stderr().lock();
    run_setup_wizard_io(&mut reader, &mut stderr, scope, detected)
}

fn write_or_plan_file(
    dest: &Path,
    contents: &str,
    dry_run: bool,
    force: bool,
    label: &str,
) -> Result<&'static str, SafetyError> {
    let exists = match fs::symlink_metadata(dest) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || meta.is_dir() || is_windows_reparse_point(&meta) {
                return Err(SafetyError::new(format!(
                    "safety block: refusing to write setup file '{label}': destination is a symlink or directory"
                )));
            }
            true
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => {
            return Err(SafetyError::runtime(format!(
                "failed to inspect setup file '{label}': {e}"
            )));
        }
    };
    if exists && !force {
        Ok("skip_exists")
    } else if dry_run {
        Ok("would_write")
    } else if let Some(mut staged) = safety::open_staged_write_nofollow(dest, force)? {
        staged
            .file_mut()
            .write_all(contents.as_bytes())
            .map_err(|e| SafetyError::runtime(format!("failed to write setup file '{label}': {e}")))?;
        staged.commit()?;
        Ok("written")
    } else {
        Ok("skip_exists")
    }
}

#[cfg(windows)]
fn is_windows_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_windows_reparse_point(_meta: &fs::Metadata) -> bool {
    false
}

pub(crate) fn canonical_relative_target(skill_rel_dir: &str) -> String {
    debug_assert!(
        !skill_rel_dir.is_empty()
            && !skill_rel_dir.starts_with('/')
            && !skill_rel_dir.ends_with('/')
            && !skill_rel_dir.contains("//")
            && !skill_rel_dir.contains('\\')
            && !skill_rel_dir.split('/').any(|seg| seg == "." || seg == ".."),
        "skill_rel_dir must be a normalized relative POSIX path: {skill_rel_dir}"
    );
    let parent_depth = skill_rel_dir.matches('/').count();
    let mut rel = String::with_capacity(parent_depth * 3 + CANONICAL_SKILL_REL_DIR.len());
    for _ in 0..parent_depth {
        rel.push_str("../");
    }
    rel.push_str(CANONICAL_SKILL_REL_DIR);
    rel
}

fn create_dir_symlink(target_rel: &str, link_path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target_rel, link_path)
    }
    #[cfg(windows)]
    {
        let win_target = target_rel.replace('/', "\\");
        std::os::windows::fs::symlink_dir(win_target, link_path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (target_rel, link_path);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "directory symlinks are not supported on this platform",
        ))
    }
}

fn plan_or_create_skill_symlink(
    link_dir: &Path,
    canonical_rel_target: &str,
    dry_run: bool,
    force: bool,
    label: &str,
) -> Result<&'static str, SafetyError> {
    let parent = link_dir.parent().ok_or_else(|| {
        SafetyError::new(format!(
            "safety block: symlink destination '{label}' has no parent directory"
        ))
    })?;
    validate_config_dir_no_symlink(parent)?;

    match fs::symlink_metadata(link_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                let existing = fs::read_link(link_dir).map_err(|e| {
                    SafetyError::runtime(format!("failed to read symlink '{label}': {e}"))
                })?;
                let normalized = existing.to_string_lossy().replace('\\', "/");
                let normalized_trimmed = normalized.trim_end_matches('/');
                let matches_canonical = if cfg!(windows) {
                    normalized_trimmed.eq_ignore_ascii_case(canonical_rel_target)
                } else {
                    normalized_trimmed == canonical_rel_target
                };
                if matches_canonical {
                    return Ok("skip_exists");
                }
                return Err(SafetyError::new(format!(
                    "safety block: existing symlink at '{label}' does not point to canonical rustport skill store"
                )));
            }
            if is_windows_reparse_point(&meta) {
                return Err(SafetyError::new(format!(
                    "safety block: existing reparse point/junction at '{label}' is not a canonical rustport symlink"
                )));
            }
            if meta.is_dir() {
                if !force {
                    return Ok("skip_exists");
                }
                return Err(SafetyError::new(format!(
                    "safety block: cannot replace existing directory '{label}' with symlink; remove it first or use --copy"
                )));
            }
            Err(SafetyError::new(format!(
                "safety block: refusing to create symlink at '{label}': destination is a regular file"
            )))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if dry_run {
                return Ok("would_symlink");
            }
            ensure_config_dir_no_symlink(parent)?;
            match create_dir_symlink(canonical_rel_target, link_dir) {
                Ok(()) => Ok("symlinked"),
                // Windows without Developer Mode / Administrator returns ERROR_PRIVILEGE_NOT_HELD (1314).
                // Fall back cleanly to dedicated copy rather than crashing setup.
                Err(e) if cfg!(windows) && e.raw_os_error() == Some(1314) => {
                    let safe_dir = ensure_config_dir_no_symlink(link_dir)?;
                    let dest = safe_dir.join("SKILL.md");
                    write_or_plan_file(&dest, SKILL_MD_CONTENT, false, force, "SKILL.md")?;
                    Ok("copied_fallback")
                }
                Err(e) => Err(SafetyError::runtime(format!(
                    "failed to create skill symlink '{label}': {e}"
                ))),
            }
        }
        Err(e)
            if (cfg!(unix) && e.raw_os_error() == Some(20))
                || (cfg!(windows) && e.raw_os_error() == Some(267)) =>
        {
            Err(SafetyError::new(format!(
                "safety block: symlink ancestor for '{label}' must be a real directory"
            )))
        }
        Err(e) => Err(SafetyError::runtime(format!(
            "failed to inspect symlink destination '{label}': {e}"
        ))),
    }
}

/// Plan or write non-destructive standalone MCP snippets and/or optional
/// plugin/skill (`SKILL.md`) files for the chosen `targets`, `scope`,
/// `components`, and `install_mode`. Never modifies existing user agent
/// settings files directly.
#[allow(clippy::too_many_arguments)]
pub fn run_setup_with_mode(
    targets: &[AgentTarget],
    scope: SetupScope,
    components: SetupComponents,
    install_mode: SkillInstallMode,
    dry_run: bool,
    force: bool,
    override_config_dir: Option<&Path>,
    override_scope_root: Option<&Path>,
) -> Result<SetupReport, SafetyError> {
    let config_dir = match override_config_dir {
        Some(p) => p.to_path_buf(),
        None => resolve_snippet_dir(scope).ok_or_else(|| {
            SafetyError::runtime(
                "could not resolve a safe config directory (set HOME, XDG_CONFIG_HOME, or APPDATA)",
            )
        })?,
    };
    if !is_safe_base_dir(&config_dir) {
        return Err(SafetyError::new(
            "safety block: setup config directory must be an absolute path without traversal or control chars",
        ));
    }

    let scope_root = match override_scope_root {
        Some(p) => p.to_path_buf(),
        None => resolve_scope_root(scope).ok_or_else(|| {
            SafetyError::runtime(
                "could not resolve a safe scope root directory (check current directory or HOME/USERPROFILE)",
            )
        })?,
    };
    if !is_safe_base_dir(&scope_root) {
        return Err(SafetyError::new(
            "safety block: setup scope root must be an absolute path without traversal or control chars",
        ));
    }

    let detected = detect_installed_agents(scope, &scope_root);
    let canonical_dir = scope_root.join(CANONICAL_SKILL_REL_DIR);
    let canonical_skill_dest = canonical_dir.join("SKILL.md");

    // Pre-validate all target directories/destinations before creating or writing
    // any files so a safety block on a later target never leaves partial artifacts.
    if components.mcp {
        validate_config_dir_no_symlink(&config_dir)?;
        for target in targets {
            let fname = target.snippet_file_name();
            let dest = config_dir.join(fname);
            let _ = write_or_plan_file(&dest, target.snippet(), true, force, fname)?;
        }
    }
    if components.plugin {
        match install_mode {
            SkillInstallMode::Copy => {
                for target in targets {
                    let skill_dir = scope_root.join(target.skill_rel_dir(scope));
                    validate_config_dir_no_symlink(&skill_dir)?;
                    let skill_dest = skill_dir.join("SKILL.md");
                    let _ = write_or_plan_file(&skill_dest, SKILL_MD_CONTENT, true, force, "SKILL.md")?;
                }
            }
            SkillInstallMode::Symlink => {
                validate_config_dir_no_symlink(&canonical_dir)?;
                let _ = write_or_plan_file(&canonical_skill_dest, SKILL_MD_CONTENT, true, force, "SKILL.md")?;
                for target in targets {
                    let rel_dir = target.skill_rel_dir(scope);
                    if rel_dir == CANONICAL_SKILL_REL_DIR {
                        continue;
                    }
                    let link_dir = scope_root.join(rel_dir);
                    let rel_target = canonical_relative_target(rel_dir);
                    let _ = plan_or_create_skill_symlink(&link_dir, &rel_target, true, force, target.as_str())?;
                }
            }
        }
    }

    let root = if components.mcp && !dry_run {
        ensure_config_dir_no_symlink(&config_dir)?
    } else {
        config_dir.clone()
    };

    let mut items = Vec::with_capacity(
        targets.len() * (usize::from(components.mcp) + usize::from(components.plugin)) + 1,
    );

    let has_generic = targets.contains(&AgentTarget::Generic);
    let mut canonical_action: Option<&'static str> = None;
    if components.plugin && install_mode == SkillInstallMode::Symlink {
        let safe_canonical = if dry_run {
            canonical_dir.clone()
        } else {
            ensure_config_dir_no_symlink(&canonical_dir)?
        };
        let dest = safe_canonical.join("SKILL.md");
        let action = write_or_plan_file(&dest, SKILL_MD_CONTENT, dry_run, force, "SKILL.md")?;
        canonical_action = Some(action);
        if !has_generic {
            items.push(SetupPlanItem {
                agent: "canonical",
                label: "Canonical skill store",
                kind: "plugin",
                detected: detected.contains(&AgentTarget::Generic),
                snippet_path: dest.to_string_lossy().replace('\\', "/"),
                target_hint: CANONICAL_SKILL_REL_DIR,
                action,
                snippet: "SKILL.md",
            });
        }
    }

    for target in targets {
        let is_detected = detected.contains(target);
        if components.mcp {
            let fname = target.snippet_file_name();
            let dest = root.join(fname);
            let action = write_or_plan_file(&dest, target.snippet(), dry_run, force, fname)?;
            items.push(SetupPlanItem {
                agent: target.as_str(),
                label: target.label(),
                kind: "mcp",
                detected: is_detected,
                snippet_path: dest.to_string_lossy().replace('\\', "/"),
                target_hint: target.target_hint(),
                action,
                snippet: target.snippet(),
            });
        }
        if components.plugin {
            let rel_dir = target.skill_rel_dir(scope);
            match install_mode {
                SkillInstallMode::Copy => {
                    let skill_dir = scope_root.join(rel_dir);
                    let safe_dir = if dry_run {
                        validate_config_dir_no_symlink(&skill_dir)?;
                        skill_dir.clone()
                    } else {
                        ensure_config_dir_no_symlink(&skill_dir)?
                    };
                    let dest = safe_dir.join("SKILL.md");
                    let action =
                        write_or_plan_file(&dest, SKILL_MD_CONTENT, dry_run, force, "SKILL.md")?;
                    items.push(SetupPlanItem {
                        agent: target.as_str(),
                        label: target.label(),
                        kind: "plugin",
                        detected: is_detected,
                        snippet_path: dest.to_string_lossy().replace('\\', "/"),
                        target_hint: rel_dir,
                        action,
                        snippet: "SKILL.md",
                    });
                }
                SkillInstallMode::Symlink => {
                    if rel_dir == CANONICAL_SKILL_REL_DIR {
                        let dest = canonical_dir.join("SKILL.md");
                        items.push(SetupPlanItem {
                            agent: target.as_str(),
                            label: target.label(),
                            kind: "plugin",
                            detected: is_detected,
                            snippet_path: dest.to_string_lossy().replace('\\', "/"),
                            target_hint: CANONICAL_SKILL_REL_DIR,
                            action: canonical_action.unwrap_or("skip_exists"),
                            snippet: "SKILL.md",
                        });
                    } else {
                        let link_dir = scope_root.join(rel_dir);
                        let rel_target = canonical_relative_target(rel_dir);
                        let action = plan_or_create_skill_symlink(
                            &link_dir,
                            &rel_target,
                            dry_run,
                            force,
                            target.as_str(),
                        )?;
                        let shown_path = if action == "copied_fallback" {
                            link_dir.join("SKILL.md")
                        } else {
                            link_dir
                        };
                        items.push(SetupPlanItem {
                            agent: target.as_str(),
                            label: target.label(),
                            kind: "plugin",
                            detected: is_detected,
                            snippet_path: shown_path.to_string_lossy().replace('\\', "/"),
                            target_hint: if action == "copied_fallback" {
                                rel_dir
                            } else {
                                CANONICAL_SKILL_REL_DIR
                            },
                            action,
                            snippet: if action == "copied_fallback" {
                                "SKILL.md"
                            } else {
                                "symlink -> .agents/skills/rustport"
                            },
                        });
                    }
                }
            }
        }
    }

    let marker_path = override_config_dir
        .map(Path::to_path_buf)
        .or_else(resolve_config_dir)
        .unwrap_or_else(|| root.clone())
        .join(ONBOARDING_MARKER_NAME)
        .to_string_lossy()
        .replace('\\', "/");

    Ok(SetupReport {
        scope: scope.as_str(),
        config_dir: root.to_string_lossy().replace('\\', "/"),
        marker_path,
        dry_run,
        mcp: components.mcp,
        plugin: components.plugin,
        install_mode: install_mode.as_str(),
        items,
    })
}

/// Plan or write non-destructive standalone MCP snippets and/or optional
/// plugin/skill (`SKILL.md`) files using dedicated copy mode.
pub fn run_setup_with_options(
    targets: &[AgentTarget],
    scope: SetupScope,
    components: SetupComponents,
    dry_run: bool,
    force: bool,
    override_config_dir: Option<&Path>,
    override_scope_root: Option<&Path>,
) -> Result<SetupReport, SafetyError> {
    run_setup_with_mode(
        targets,
        scope,
        components,
        SkillInstallMode::Copy,
        dry_run,
        force,
        override_config_dir,
        override_scope_root,
    )
}

/// Convenience wrapper for legacy MCP-only global setup callers.
pub fn run_setup(
    targets: &[AgentTarget],
    dry_run: bool,
    force: bool,
    override_dir: Option<&Path>,
) -> Result<SetupReport, SafetyError> {
    run_setup_with_options(
        targets,
        SetupScope::Global,
        SetupComponents {
            mcp: true,
            plugin: false,
        },
        dry_run,
        force,
        override_dir,
        override_dir,
    )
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

        assert!(!should_auto_setup_bare_command(true, false, panic_probe));
        assert!(!should_auto_setup_bare_command(false, true, panic_probe));
        assert!(!should_auto_setup_bare_command(false, false, || false));
        assert!(should_auto_setup_bare_command(false, false, || true));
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
    fn setup_wizard_supports_default_subset_optional_components_and_skip() {
        let mut out = Vec::new();
        let detected = vec![AgentTarget::Claude, AgentTarget::Antigravity];

        // Enter accepts detected agents; "2" picks MCP only (skips install mode prompt).
        let mut r1 = io::Cursor::new(&b"\n2\n"[..]);
        let (t1, c1, m1) = run_setup_wizard_io(&mut r1, &mut out, SetupScope::Project, &detected)
            .unwrap()
            .unwrap();
        assert_eq!(t1, detected);
        assert!(c1.mcp && !c1.plugin);
        assert_eq!(m1, SkillInstallMode::Copy);

        // Numbers/aliases + "3" picks Plugin/Skill only + "2" picks Symlink mode.
        let mut r2 = io::Cursor::new(&b"1,cursor,antigravity\n3\n2\n"[..]);
        let (t2, c2, m2) = run_setup_wizard_io(&mut r2, &mut out, SetupScope::Project, &[])
            .unwrap()
            .unwrap();
        assert_eq!(
            t2,
            vec![AgentTarget::Claude, AgentTarget::Cursor, AgentTarget::Antigravity]
        );
        assert!(!c2.mcp && c2.plugin);
        assert_eq!(m2, SkillInstallMode::Symlink);

        // "skip" returns None without selecting anything.
        let mut r3 = io::Cursor::new(&b"skip\n"[..]);
        assert!(run_setup_wizard_io(&mut r3, &mut out, SetupScope::Project, &detected)
            .unwrap()
            .is_none());

        // Hostile component choice is sanitized.
        let mut r4 = io::Cursor::new(&b"claude\n\x1b[31mbad\n"[..]);
        let err = run_setup_wizard_io(&mut r4, &mut out, SetupScope::Project, &detected)
            .unwrap_err()
            .to_string();
        assert!(!err.contains('\x1b'), "{err}");
        assert!(err.contains("'bad'"), "{err}");
    }

    #[test]
    fn setup_dry_run_optional_components_and_force_behavior() {
        let tmp = env::current_dir()
            .unwrap()
            .join("target")
            .join("rustport-setup-test");
        let _ = fs::remove_dir_all(&tmp);
        let cfg_dir = tmp.join(".rustport");
        let targets = vec![AgentTarget::Claude, AgentTarget::Antigravity];

        // Dry-run with both MCP + Plugin writes nothing.
        let dry = run_setup_with_options(
            &targets,
            SetupScope::Project,
            SetupComponents {
                mcp: true,
                plugin: true,
            },
            true,
            false,
            Some(&cfg_dir),
            Some(&tmp),
        )
        .unwrap();
        assert!(dry.dry_run);
        assert_eq!(dry.scope, "project");
        assert_eq!(dry.items.len(), 4);
        assert!(dry.items.iter().all(|i| i.action == "would_write"));
        assert!(!cfg_dir.exists());
        assert!(!tmp.join(".claude").exists());

        // Plugin-only writes SKILL.md without touching .rustport MCP snippets.
        let plugin_only = run_setup_with_options(
            &targets,
            SetupScope::Project,
            SetupComponents {
                mcp: false,
                plugin: true,
            },
            false,
            false,
            Some(&cfg_dir),
            Some(&tmp),
        )
        .unwrap();
        assert!(plugin_only.items.iter().all(|i| i.kind == "plugin" && i.action == "written"));
        assert!(!cfg_dir.exists());
        assert!(tmp.join(".claude/skills/rustport/SKILL.md").is_file());
        assert!(tmp.join(".agent/skills/rustport/SKILL.md").is_file());

        // MCP-only writes snippets; re-run skips; --force overwrites.
        let mcp_only = run_setup_with_options(
            &targets,
            SetupScope::Project,
            SetupComponents {
                mcp: true,
                plugin: false,
            },
            false,
            false,
            Some(&cfg_dir),
            Some(&tmp),
        )
        .unwrap();
        assert!(mcp_only.items.iter().all(|i| i.kind == "mcp" && i.action == "written"));
        assert!(cfg_dir.join("mcp.claude.json").is_file());
        assert!(cfg_dir.join("mcp.antigravity.json").is_file());

        let again = run_setup_with_options(
            &targets,
            SetupScope::Project,
            SetupComponents {
                mcp: true,
                plugin: false,
            },
            false,
            false,
            Some(&cfg_dir),
            Some(&tmp),
        )
        .unwrap();
        assert!(again.items.iter().all(|i| i.action == "skip_exists"));

        let forced = run_setup_with_options(
            &targets,
            SetupScope::Project,
            SetupComponents {
                mcp: true,
                plugin: false,
            },
            false,
            true,
            Some(&cfg_dir),
            Some(&tmp),
        )
        .unwrap();
        assert!(forced.items.iter().all(|i| i.action == "written"));

        // Detection sees real directories.
        let det = detect_installed_agents(SetupScope::Project, &tmp);
        assert!(det.contains(&AgentTarget::Claude));
        assert!(det.contains(&AgentTarget::Antigravity));

        // Marker check & atomic creation are idempotent.
        assert!(!has_onboarding_seen(&cfg_dir));
        mark_onboarding_seen(&cfg_dir).unwrap();
        assert!(has_onboarding_seen(&cfg_dir));
        mark_onboarding_seen(&cfg_dir).unwrap();

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn agent_target_parse_aliases_preserves_case_and_sanitizes_dcs() {
        assert_eq!(AgentTarget::parse("claude-code").unwrap(), vec![AgentTarget::Claude]);
        assert_eq!(AgentTarget::parse("gemini-cli").unwrap(), vec![AgentTarget::Gemini]);
        assert_eq!(
            AgentTarget::parse("cursor,antigravity").unwrap(),
            vec![AgentTarget::Cursor, AgentTarget::Antigravity]
        );
        assert_eq!(AgentTarget::parse("all").unwrap().len(), 7);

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

    #[test]
    fn write_or_plan_file_rejects_dir_and_prevalidation_prevents_partial_writes() {
        let base = std::env::temp_dir().join(format!(
            "rustport_setup_dir_guard_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let cfg = base.join("cfg");
        let scope_root = base.join("proj");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&scope_root).unwrap();

        // 1) Existing directory at snippet destination must be blocked even on --dry-run / --force.
        let dir_dest = cfg.join("mcp.claude.json");
        fs::create_dir_all(&dir_dest).unwrap();
        let err_dry = run_setup_with_options(
            &[AgentTarget::Claude],
            SetupScope::Project,
            SetupComponents {
                mcp: true,
                plugin: false,
            },
            true,
            true,
            Some(&cfg),
            Some(&scope_root),
        )
        .unwrap_err();
        assert_eq!(err_dry.kind, crate::safety::ErrorKind::Safety);
        assert!(
            err_dry.message.contains("symlink or directory"),
            "{}",
            err_dry.message
        );
        let err_skip = run_setup_with_options(
            &[AgentTarget::Claude],
            SetupScope::Project,
            SetupComponents {
                mcp: true,
                plugin: false,
            },
            true,
            false,
            Some(&cfg),
            Some(&scope_root),
        )
        .unwrap_err();
        assert_eq!(err_skip.kind, crate::safety::ErrorKind::Safety);

        // 2) Pre-validation: regular file blocking second target (.cursor) prevents
        //    writing first target (.claude/skills/rustport/SKILL.md).
        fs::write(scope_root.join(".cursor"), b"not a dir").unwrap();
        let err_partial = run_setup_with_options(
            &[AgentTarget::Claude, AgentTarget::Cursor],
            SetupScope::Project,
            SetupComponents {
                mcp: false,
                plugin: true,
            },
            false,
            false,
            Some(&cfg),
            Some(&scope_root),
        )
        .unwrap_err();
        assert_eq!(err_partial.kind, crate::safety::ErrorKind::Safety);
        assert!(
            !scope_root.join(".claude/skills/rustport/SKILL.md").exists(),
            "first target must not be partially written when a later target fails validation"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn symlink_mode_plans_canonical_store_and_handles_live_idempotency_and_guards() {
        assert_eq!(
            canonical_relative_target(".claude/skills/rustport"),
            "../../.agents/skills/rustport"
        );
        assert_eq!(
            canonical_relative_target(".gemini/antigravity/global_skills/rustport"),
            "../../../.agents/skills/rustport"
        );

        let base = std::env::temp_dir().join(format!(
            "rustport_setup_symlink_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let cfg = base.join(".rustport");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        // 1) Dry-run plans canonical SKILL.md + agent symlink without writing anything.
        let dry = run_setup_with_mode(
            &[AgentTarget::Claude, AgentTarget::Cursor],
            SetupScope::Project,
            SetupComponents {
                mcp: false,
                plugin: true,
            },
            SkillInstallMode::Symlink,
            true,
            false,
            Some(&cfg),
            Some(&base),
        )
        .unwrap();
        assert_eq!(dry.install_mode, "symlink");
        assert_eq!(dry.items.len(), 3);
        assert_eq!(dry.items[0].agent, "canonical");
        assert_eq!(dry.items[0].action, "would_write");
        assert_eq!(dry.items[1].agent, "claude");
        assert_eq!(dry.items[1].action, "would_symlink");
        assert_eq!(dry.items[2].agent, "cursor");
        assert_eq!(dry.items[2].action, "would_symlink");
        assert!(!base.join(".agents").exists(), "dry-run must not write canonical store");
        assert!(!base.join(".claude").exists(), "dry-run must not write agent dir");

        // 2) Live symlink install writes canonical SKILL.md and creates symlinks (or copied_fallback on Windows without Developer Mode).
        let live = run_setup_with_mode(
            &[AgentTarget::Claude, AgentTarget::Generic],
            SetupScope::Project,
            SetupComponents {
                mcp: false,
                plugin: true,
            },
            SkillInstallMode::Symlink,
            false,
            false,
            Some(&cfg),
            Some(&base),
        )
        .unwrap();
        // Generic is in targets so no separate "canonical" item is duplicated.
        assert_eq!(live.items.len(), 2);
        assert!(base.join(".agents/skills/rustport/SKILL.md").is_file());
        let claude_action = live.items[0].action;
        assert!(
            matches!(claude_action, "symlinked" | "copied_fallback"),
            "unexpected action: {claude_action}"
        );
        assert_eq!(live.items[1].agent, "generic");
        assert_eq!(live.items[1].action, "written");

        // 3) Re-run without --force is idempotent (skip_exists).
        let rerun = run_setup_with_mode(
            &[AgentTarget::Claude, AgentTarget::Generic],
            SetupScope::Project,
            SetupComponents {
                mcp: false,
                plugin: true,
            },
            SkillInstallMode::Symlink,
            false,
            false,
            Some(&cfg),
            Some(&base),
        )
        .unwrap();
        assert_eq!(rerun.items[0].action, "skip_exists");
        assert_eq!(rerun.items[1].action, "skip_exists");

        // 4) Existing real directory with --force is refused rather than deleting user dir.
        let cursor_dir = base.join(".cursor/skills/rustport");
        fs::create_dir_all(&cursor_dir).unwrap();
        let err_dir = run_setup_with_mode(
            &[AgentTarget::Cursor],
            SetupScope::Project,
            SetupComponents {
                mcp: false,
                plugin: true,
            },
            SkillInstallMode::Symlink,
            false,
            true,
            Some(&cfg),
            Some(&base),
        )
        .unwrap_err();
        assert_eq!(err_dir.kind, crate::safety::ErrorKind::Safety);
        assert!(err_dir.message.contains("cannot replace existing directory"), "{}", err_dir.message);

        // 5) Copy pre-validation blocks before writing earlier targets if a later target's SKILL.md is a directory.
        let copy_base = base.join("copy_atomic");
        let copy_cfg = copy_base.join(".rustport");
        fs::create_dir_all(copy_base.join(".cursor/skills/rustport/SKILL.md")).unwrap();
        let err_copy = run_setup_with_mode(
            &[AgentTarget::Claude, AgentTarget::Cursor],
            SetupScope::Project,
            SetupComponents {
                mcp: false,
                plugin: true,
            },
            SkillInstallMode::Copy,
            false,
            true,
            Some(&copy_cfg),
            Some(&copy_base),
        )
        .unwrap_err();
        assert_eq!(err_copy.kind, crate::safety::ErrorKind::Safety);
        assert!(
            !copy_base.join(".claude/skills/rustport/SKILL.md").exists(),
            "pre-validation must prevent partial copy writes on earlier targets"
        );

        // 6) Human report omits install_mode when plugin=false and includes it when plugin=true.
        let mcp_only = run_setup_with_mode(
            &[AgentTarget::Claude],
            SetupScope::Project,
            SetupComponents {
                mcp: true,
                plugin: false,
            },
            SkillInstallMode::Copy,
            true,
            false,
            Some(&cfg),
            Some(&base),
        )
        .unwrap();
        assert!(!mcp_only.to_human().contains("install_mode="));
        assert!(dry.to_human().contains("install_mode=symlink"));

        let _ = fs::remove_dir_all(&base);
    }
}
