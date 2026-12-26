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
const PLUGIN_JSON_CONTENT: &str = include_str!("../plugin.json");
const AGENTS_MD_CONTENT: &str = include_str!("../AGENTS.md");
const README_MD_CONTENT: &str = include_str!("../README.md");
const COMMAND_UPDATE_MD_CONTENT: &str = include_str!("../commands/update.md");
const COMMAND_UPDATE_TOML_CONTENT: &str = include_str!("../commands/update.toml");

/// Single-source list of files eligible for opt-in local plugin bundle refresh.
/// Each tuple is `(relative_path, embedded_content, only_if_already_present)`.
/// `mcp_config.json` is NEVER in this list and remains strictly read-only.
/// `plugin.json` is ordered LAST so a partial failure (e.g. Windows
/// `ERROR_SHARING_VIOLATION` / `write_locked`) leaves `plugin.json` at the older
/// version and subsequent runs keep reporting `external_outdated` for safe retry.
pub const LOCAL_PLUGIN_REFRESH_FILES: &[(&str, &str, bool)] = &[
    ("skills/rustport/SKILL.md", SKILL_MD_CONTENT, false),
    ("AGENTS.md", AGENTS_MD_CONTENT, true),
    ("README.md", README_MD_CONTENT, true),
    ("commands/update.md", COMMAND_UPDATE_MD_CONTENT, true),
    ("commands/update.toml", COMMAND_UPDATE_TOML_CONTENT, true),
    ("plugin.json", PLUGIN_JSON_CONTENT, false),
];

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

pub const HERMES_SNIPPET_YAML: &str = concat!(
    "mcp_servers:\n",
    "  rustport:\n",
    "    command: rustport\n",
    "    args: [\"mcp\"]\n",
    "    enabled: true\n"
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
    Hermes,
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
        AgentTarget::Hermes,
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
            AgentTarget::Hermes => "hermes",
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
            AgentTarget::Hermes => "Hermes Agent",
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
            AgentTarget::Hermes => "mcp.hermes.yaml",
            AgentTarget::Generic => "mcp.json",
        }
    }

    pub fn target_hint(self) -> &'static str {
        match self {
            AgentTarget::Claude => "~/.claude/settings.json (or project .mcp.json)",
            AgentTarget::Gemini => "~/.gemini/settings.json (or gemini-extension.json)",
            AgentTarget::Codex => "~/.codex/config.toml (or project .codex/config.toml)",
            AgentTarget::Cursor => "~/.cursor/mcp.json (or project .cursor/mcp.json)",
            AgentTarget::Antigravity => {
                "~/.gemini/config/mcp_config.json (or ~/.gemini/antigravity/mcp_config.json, project .agents/mcp_config.json)"
            }
            AgentTarget::OpenCode => "~/.config/opencode/opencode.json (or project .opencode/opencode.json)",
            AgentTarget::Hermes => "~/.hermes/config.yaml (or project .hermes/config.yaml)",
            AgentTarget::Generic => "Your MCP client configuration file",
        }
    }

    pub fn skill_rel_dir(self, scope: SetupScope) -> &'static str {
        match (self, scope) {
            (AgentTarget::Claude, _) => ".claude/skills/rustport",
            (AgentTarget::Gemini, _) => ".gemini/skills/rustport",
            (AgentTarget::Codex, _) => ".codex/skills/rustport",
            (AgentTarget::Cursor, _) => ".cursor/skills/rustport",
            (AgentTarget::Antigravity, SetupScope::Project) => ".agents/skills/rustport",
            (AgentTarget::Antigravity, SetupScope::Global) => ".gemini/config/skills/rustport",
            (AgentTarget::OpenCode, SetupScope::Project) => ".opencode/skills/rustport",
            (AgentTarget::OpenCode, SetupScope::Global) => ".config/opencode/skills/rustport",
            (AgentTarget::Hermes, _) => ".hermes/skills/rustport",
            (AgentTarget::Generic, _) => ".agents/skills/rustport",
        }
    }

    /// Alternate or legacy per-harness skill directories scanned during
    /// `--refresh` and existing-installation detection.
    pub fn extra_skill_rel_dirs(self, scope: SetupScope) -> &'static [&'static str] {
        match (self, scope) {
            (AgentTarget::Antigravity, SetupScope::Project) => &[".agent/skills/rustport"],
            (AgentTarget::Antigravity, SetupScope::Global) => &[
                ".gemini/antigravity/skills/rustport",
                ".gemini/antigravity/global_skills/rustport",
                ".gemini/antigravity-cli/skills/rustport",
            ],
            _ => &[],
        }
    }

    /// Read-only harness-managed plugin bundle markers checked to detect
    /// externally installed `rustport` plugins without modifying them.
    pub fn plugin_bundle_markers(self, scope: SetupScope) -> &'static [&'static str] {
        match (self, scope) {
            (AgentTarget::Antigravity, SetupScope::Global) => &[
                ".gemini/config/plugins/rustport/plugin.json",
                ".gemini/config/plugins/rustport/skills/rustport/SKILL.md",
            ],
            (AgentTarget::Antigravity, SetupScope::Project) => {
                &[".agents/plugins/rustport/plugin.json"]
            }
            (AgentTarget::Claude, SetupScope::Global) => {
                &[".claude/plugins/installed_plugins.json", ".claude/plugins/rustport/plugin.json"]
            }
            (AgentTarget::Claude, SetupScope::Project) => &[".claude/plugins/rustport/plugin.json"],
            (AgentTarget::Codex, SetupScope::Global) => &[".codex/plugins/rustport/plugin.json"],
            (AgentTarget::OpenCode, SetupScope::Global) => {
                &[".config/opencode/plugins/rustport/plugin.json"]
            }
            (AgentTarget::Hermes, _) => &[".hermes/plugins/rustport/plugin.json"],
            _ => &[],
        }
    }

    /// Read-only native MCP configuration files checked to detect whether
    /// `rustport` is already configured directly in the harness settings.
    pub fn native_mcp_config_rel_paths(self, scope: SetupScope) -> &'static [&'static str] {
        match (self, scope) {
            (AgentTarget::Claude, SetupScope::Global) => &[".claude/settings.json", ".claude.json"],
            (AgentTarget::Claude, SetupScope::Project) => &[".mcp.json", ".claude/settings.json"],
            (AgentTarget::Gemini, SetupScope::Global) => &[".gemini/settings.json"],
            (AgentTarget::Gemini, SetupScope::Project) => {
                &[".gemini/settings.json", "gemini-extension.json"]
            }
            (AgentTarget::Codex, _) => &[".codex/config.toml"],
            (AgentTarget::Cursor, _) => &[".cursor/mcp.json"],
            (AgentTarget::Antigravity, SetupScope::Global) => &[
                ".gemini/config/mcp_config.json",
                ".gemini/antigravity/mcp_config.json",
                ".gemini/config/plugins/rustport/mcp_config.json",
            ],
            (AgentTarget::Antigravity, SetupScope::Project) => {
                &[".agents/mcp_config.json", ".agent/mcp.json"]
            }
            (AgentTarget::OpenCode, SetupScope::Global) => &[".config/opencode/opencode.json"],
            (AgentTarget::OpenCode, SetupScope::Project) => {
                &[".opencode/opencode.json", "opencode.json"]
            }
            (AgentTarget::Hermes, _) => &[".hermes/config.yaml"],
            (AgentTarget::Generic, _) => &[],
        }
    }

    pub fn detect_markers(self, scope: SetupScope) -> &'static [&'static str] {
        match (self, scope) {
            (AgentTarget::Claude, _) => &[".claude", ".mcp.json"],
            (AgentTarget::Gemini, _) => &[".gemini", "gemini-extension.json"],
            (AgentTarget::Codex, _) => &[".codex"],
            (AgentTarget::Cursor, _) => &[".cursor"],
            (AgentTarget::Antigravity, SetupScope::Project) => &[".agents", ".agent"],
            (AgentTarget::Antigravity, SetupScope::Global) => &[
                ".gemini/config",
                ".gemini/antigravity",
                ".gemini/antigravity-cli",
            ],
            (AgentTarget::OpenCode, SetupScope::Project) => &[".opencode"],
            (AgentTarget::OpenCode, SetupScope::Global) => &[".config/opencode"],
            (AgentTarget::Hermes, _) => &[".hermes"],
            (AgentTarget::Generic, _) => &[".agents"],
        }
    }

    pub fn snippet(self) -> &'static str {
        match self {
            AgentTarget::Codex => CODEX_SNIPPET_TOML,
            AgentTarget::Hermes => HERMES_SNIPPET_YAML,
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
                "hermes" | "hermes-agent" => push_unique(&mut out, AgentTarget::Hermes),
                "generic" => push_unique(&mut out, AgentTarget::Generic),
                _ => {
                    return Err(SafetyError::new(format!(
                        "unknown --agent value '{}' (expected claude, gemini, codex, cursor, antigravity, opencode, hermes, generic, or all)",
                        sanitize_terminal_echo(trimmed)
                    )));
                }
            }
        }
        if out.is_empty() {
            return Err(SafetyError::new(
                "missing --agent value (expected claude, gemini, codex, cursor, antigravity, opencode, hermes, generic, or all)",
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
        if let (Some(drive), Some(path)) = (env::var_os("HOMEDRIVE"), env::var_os("HOMEPATH")) {
            if let (Some(drive_str), Some(path_str)) = (drive.to_str(), path.to_str()) {
                let dbytes = drive_str.as_bytes();
                let valid_drive =
                    dbytes.len() == 2 && dbytes[0].is_ascii_alphabetic() && dbytes[1] == b':';
                let valid_path = path_str.starts_with('\\') || path_str.starts_with('/');
                if valid_drive && valid_path {
                    let p = PathBuf::from(format!("{drive_str}{path_str}"));
                    if is_safe_base_dir(&p) {
                        return Some(p);
                    }
                }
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
            let expects_file = marker.ends_with(".json")
                || marker.ends_with(".toml")
                || marker.ends_with(".yaml")
                || marker.ends_with(".yml");
            match fs::symlink_metadata(&candidate) {
                Ok(meta) if !meta.file_type().is_symlink() && !is_windows_reparse_point(&meta) => {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExistingInstallStatus {
    pub plugin_installed: bool,
    pub mcp_installed: bool,
}

fn is_rustport_command_value(raw: &str) -> bool {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'').trim();
    if trimmed.is_empty() {
        return false;
    }
    let basename = trimmed
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(trimmed);
    basename.eq_ignore_ascii_case("rustport") || basename.eq_ignore_ascii_case("rustport.exe")
}

fn strip_unquoted_hash_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_single && !in_double => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn json_object_is_disabled(entries: &[(String, json::Value)]) -> bool {
    entries.iter().any(|(k, v)| {
        (k.eq_ignore_ascii_case("disabled") && v.as_bool() == Some(true))
            || (k.eq_ignore_ascii_case("enabled") && v.as_bool() == Some(false))
    })
}

fn strip_jsonc_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            i += ch.len_utf8();
            continue;
        }
        if b == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            out.push(' ');
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn json_value_mentions_rustport(val: &json::Value, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    match val {
        json::Value::Object(entries) => {
            let self_disabled = json_object_is_disabled(entries);
            for (k, v) in entries {
                let kl = k.to_ascii_lowercase();
                if matches!(
                    kl.as_str(),
                    "disabledmcpservers" | "disabled_mcp_servers" | "denylist" | "blocked"
                ) {
                    continue;
                }
                if kl == "rustport" || kl.starts_with("rustport@") {
                    match v {
                        json::Value::Bool(false) | json::Value::Null => continue,
                        json::Value::Object(inner) if json_object_is_disabled(inner) => continue,
                        _ => return true,
                    }
                }
                if !self_disabled && kl == "name" {
                    if let Some(s) = v.as_str() {
                        let sl = s.to_ascii_lowercase();
                        if sl == "rustport" || sl.starts_with("rustport@") {
                            return true;
                        }
                    }
                }
                if !self_disabled && kl == "command" {
                    if let Some(s) = v.as_str() {
                        if is_rustport_command_value(s) {
                            return true;
                        }
                    }
                }
                if json_value_mentions_rustport(v, depth + 1) {
                    return true;
                }
            }
            false
        }
        json::Value::Array(items) => items
            .iter()
            .any(|item| json_value_mentions_rustport(item, depth + 1)),
        _ => false,
    }
}

fn toml_mentions_rustport(text: &str) -> bool {
    let mut section_is_rustport = false;
    let mut section_has_cmd = false;
    let mut section_disabled = false;
    let mut active_match = false;

    let flush = |is_rp: bool, has_cmd: bool, disabled: bool, acc: &mut bool| {
        if (is_rp || has_cmd) && !disabled {
            *acc = true;
        }
    };

    for raw_line in text.lines() {
        let line = strip_unquoted_hash_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            flush(
                section_is_rustport,
                section_has_cmd,
                section_disabled,
                &mut active_match,
            );
            let header = line.trim_matches(['[', ']']).trim();
            let normalized: String = header
                .chars()
                .filter(|c| !c.is_whitespace() && *c != '"' && *c != '\'')
                .collect::<String>()
                .to_ascii_lowercase();
            section_is_rustport = normalized == "mcp_servers.rustport"
                || normalized.ends_with(".mcp_servers.rustport");
            section_has_cmd = false;
            section_disabled = false;
            continue;
        }
        if let Some((k_raw, v_raw)) = line.split_once('=') {
            let k = k_raw.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
            let v = v_raw.trim();
            if (k == "enabled" && v.eq_ignore_ascii_case("false"))
                || (k == "disabled" && v.eq_ignore_ascii_case("true"))
            {
                section_disabled = true;
            } else if k == "command" && is_rustport_command_value(v) {
                section_has_cmd = true;
            }
        }
    }

    flush(
        section_is_rustport,
        section_has_cmd,
        section_disabled,
        &mut active_match,
    );
    active_match
}

fn yaml_mentions_rustport(text: &str) -> bool {
    let mut ignored_indent: Option<usize> = None;
    let mut block_indent: Option<usize> = None;
    let mut block_is_container = false;
    let mut block_is_rustport = false;
    let mut block_has_cmd = false;
    let mut block_disabled = false;
    let mut active_match = false;

    let flush = |is_rp: bool, has_cmd: bool, disabled: bool, acc: &mut bool| {
        if (is_rp || has_cmd) && !disabled {
            *acc = true;
        }
    };

    for raw_line in text.lines() {
        let stripped = strip_unquoted_hash_comment(raw_line);
        let trimmed = stripped.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = raw_line.len() - raw_line.trim_start_matches([' ', '\t']).len();
        if let Some(ig) = ignored_indent {
            if indent > ig {
                continue;
            }
            ignored_indent = None;
        }
        if let Some(base) = block_indent {
            if indent <= base {
                flush(
                    block_is_rustport,
                    block_has_cmd,
                    block_disabled,
                    &mut active_match,
                );
                block_indent = None;
                block_is_container = false;
                block_is_rustport = false;
                block_has_cmd = false;
                block_disabled = false;
            }
        }
        let is_seq_item = trimmed == "-" || trimmed.starts_with("- ");
        if is_seq_item && (block_indent.is_none() || block_is_container) {
            flush(
                block_is_rustport,
                block_has_cmd,
                block_disabled,
                &mut active_match,
            );
            block_indent = Some(indent);
            block_is_container = false;
            block_is_rustport = false;
            block_has_cmd = false;
            block_disabled = false;
            if trimmed == "-" {
                continue;
            }
        }
        let clean_entry = trimmed.strip_prefix("- ").unwrap_or(trimmed).trim();
        if let Some((k_raw, v_raw)) = clean_entry.split_once(':') {
            let k = k_raw.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
            let v = v_raw.trim();
            if matches!(
                k.as_str(),
                "disabledmcpservers" | "disabled_mcp_servers" | "denylist" | "blocked"
            ) {
                flush(
                    block_is_rustport,
                    block_has_cmd,
                    block_disabled,
                    &mut active_match,
                );
                block_indent = None;
                block_is_container = false;
                block_is_rustport = false;
                block_has_cmd = false;
                block_disabled = false;
                ignored_indent = Some(indent);
                continue;
            }
            if k == "rustport" {
                flush(
                    block_is_rustport,
                    block_has_cmd,
                    block_disabled,
                    &mut active_match,
                );
                if v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("null") || v == "~" {
                    block_indent = None;
                    block_is_container = false;
                    block_is_rustport = false;
                    block_has_cmd = false;
                    block_disabled = false;
                    continue;
                }
                block_indent = Some(indent);
                block_is_container = false;
                block_is_rustport = true;
                block_has_cmd = false;
                block_disabled = false;
            } else if k == "name" {
                let vn = v.trim_matches(['"', '\'']).to_ascii_lowercase();
                if vn == "rustport" || vn.starts_with("rustport@") {
                    block_is_rustport = true;
                }
            } else if v.is_empty() && (block_indent.is_none() || block_is_container) {
                // Step into a top-level container (e.g. `mcp_servers:`) or its direct child server block
                // without letting nested sub-maps (`env:`, `args:`) overwrite the server entry's indent.
                let is_outer_container = matches!(
                    k.as_str(),
                    "mcp_servers" | "mcpservers" | "servers" | "mcp"
                );
                block_indent = Some(indent);
                block_is_container = is_outer_container;
                block_is_rustport = false;
                block_has_cmd = false;
                block_disabled = false;
            } else if (k == "enabled" && v.eq_ignore_ascii_case("false"))
                || (k == "disabled" && v.eq_ignore_ascii_case("true"))
            {
                block_disabled = true;
            } else if k == "command" && is_rustport_command_value(v) {
                block_has_cmd = true;
            }
        }
    }

    flush(
        block_is_rustport,
        block_has_cmd,
        block_disabled,
        &mut active_match,
    );
    active_match
}

fn config_mentions_rustport(path: &Path, text: &str) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "json" | "jsonc" => {
            if let Ok(parsed) = json::parse(text) {
                json_value_mentions_rustport(&parsed, 0)
            } else {
                let stripped = strip_jsonc_comments(text);
                if let Ok(parsed) = json::parse(&stripped) {
                    json_value_mentions_rustport(&parsed, 0)
                } else {
                    false
                }
            }
        }
        "toml" => toml_mentions_rustport(text),
        "yaml" | "yml" => yaml_mentions_rustport(text),
        "md" => {
            let mut end = text.len().min(4096);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let head = &text[..end];
            head.to_ascii_lowercase().contains("rustport")
        }
        _ => false,
    }
}

/// Verify that every intermediate parent directory of `rel_path` beneath
/// `scope_root` is a real directory (not a symlink or Windows reparse point).
fn relative_ancestors_no_symlink(scope_root: &Path, rel_path: &str) -> bool {
    let mut cur = scope_root.to_path_buf();
    let parent = match Path::new(rel_path).parent() {
        Some(p) => p,
        None => return true,
    };
    for comp in parent.components() {
        match comp {
            Component::Normal(seg) => {
                cur.push(seg);
                match fs::symlink_metadata(&cur) {
                    Ok(meta)
                        if meta.is_dir()
                            && !meta.file_type().is_symlink()
                            && !is_windows_reparse_point(&meta) => {}
                    _ => return false,
                }
            }
            Component::CurDir => {}
            _ => return false,
        }
    }
    true
}

/// Strictly read-only, bounded, symlink-safe (including all relative parent
/// directories under `scope_root`) check for whether a native harness config
/// or plugin manifest references `rustport`.
fn file_mentions_rustport_readonly(scope_root: &Path, rel_path: &str) -> bool {
    if !relative_ancestors_no_symlink(scope_root, rel_path) {
        return false;
    }
    let path = scope_root.join(rel_path);
    let meta = match fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if meta.file_type().is_symlink()
        || meta.is_dir()
        || is_windows_reparse_point(&meta)
        || !meta.is_file()
        || meta.len() > MAX_REFRESH_FILE_BYTES
    {
        return false;
    }
    let mut file = match safety::open_file_nofollow(&path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let fmeta = match file.metadata() {
        Ok(m) => m,
        Err(_) => return false,
    };
    if fmeta.file_type().is_symlink()
        || fmeta.is_dir()
        || is_windows_reparse_point(&fmeta)
        || !fmeta.is_file()
        || fmeta.len() > MAX_REFRESH_FILE_BYTES
    {
        return false;
    }
    let mut bytes = Vec::new();
    if std::io::Read::read_to_end(
        &mut std::io::Read::take(&mut file, MAX_REFRESH_FILE_BYTES + 1),
        &mut bytes,
    )
    .is_err()
        || bytes.len() as u64 > MAX_REFRESH_FILE_BYTES
    {
        return false;
    }
    let text = String::from_utf8_lossy(&bytes);
    config_mentions_rustport(&path, &text)
}

fn find_existing_native_mcp(
    target: AgentTarget,
    scope: SetupScope,
    scope_root: &Path,
) -> Option<PathBuf> {
    for rel in target.native_mcp_config_rel_paths(scope) {
        if file_mentions_rustport_readonly(scope_root, rel) {
            return Some(scope_root.join(rel));
        }
    }
    None
}

fn find_existing_external_plugin(
    target: AgentTarget,
    scope: SetupScope,
    scope_root: &Path,
) -> Option<PathBuf> {
    for rel in target.plugin_bundle_markers(scope) {
        if file_mentions_rustport_readonly(scope_root, rel) {
            return Some(scope_root.join(rel));
        }
    }
    None
}

/// Inspect whether `scope_root/<rel_dir>/SKILL.md` is a valid, symlink-safe
/// installation (either a real directory containing a regular `SKILL.md`, or a
/// canonical symlink pointing to `CANONICAL_SKILL_REL_DIR` whose `SKILL.md` is
/// a regular file).
fn inspect_skill_dir_present(scope_root: &Path, rel_dir: &str) -> Option<PathBuf> {
    if !relative_ancestors_no_symlink(scope_root, rel_dir) {
        return None;
    }
    let dir = scope_root.join(rel_dir);
    let dir_meta = fs::symlink_metadata(&dir).ok()?;
    if dir_meta.file_type().is_symlink() {
        let existing = fs::read_link(&dir).ok()?;
        let normalized = existing.to_string_lossy().replace('\\', "/");
        let normalized_trimmed = normalized.trim_end_matches('/');
        let expected_rel = canonical_relative_target(rel_dir);
        let matches_canonical = if cfg!(windows) {
            normalized_trimmed.eq_ignore_ascii_case(&expected_rel)
        } else {
            normalized_trimmed == expected_rel
        };
        if !matches_canonical {
            return None;
        }
        let canonical_skill = scope_root.join(CANONICAL_SKILL_REL_DIR).join("SKILL.md");
        if !relative_ancestors_no_symlink(scope_root, &format!("{CANONICAL_SKILL_REL_DIR}/SKILL.md")) {
            return None;
        }
        let file_meta = fs::symlink_metadata(&canonical_skill).ok()?;
        if file_meta.is_file()
            && !file_meta.file_type().is_symlink()
            && !is_windows_reparse_point(&file_meta)
        {
            return Some(dir.join("SKILL.md"));
        }
        return None;
    }
    if !dir_meta.is_dir() || is_windows_reparse_point(&dir_meta) {
        return None;
    }
    let skill_file = dir.join("SKILL.md");
    let file_meta = fs::symlink_metadata(&skill_file).ok()?;
    if file_meta.is_file()
        && !file_meta.file_type().is_symlink()
        && !is_windows_reparse_point(&file_meta)
    {
        Some(skill_file)
    } else {
        None
    }
}

fn find_existing_extra_skill_file(
    target: AgentTarget,
    scope: SetupScope,
    scope_root: &Path,
) -> Option<PathBuf> {
    for extra in target.extra_skill_rel_dirs(scope) {
        if let Some(found) = inspect_skill_dir_present(scope_root, extra) {
            return Some(found);
        }
    }
    None
}

fn find_existing_skill_file(
    target: AgentTarget,
    scope: SetupScope,
    scope_root: &Path,
) -> Option<PathBuf> {
    if let Some(found) = inspect_skill_dir_present(scope_root, target.skill_rel_dir(scope)) {
        return Some(found);
    }
    find_existing_extra_skill_file(target, scope, scope_root)
}

/// Inspect existing `rustport` plugin/skill and MCP installations for `target`
/// under `scope_root` (and optional standalone `snippet_dir`) without modifying
/// any files.
pub fn detect_existing_rustport(
    target: AgentTarget,
    scope: SetupScope,
    scope_root: &Path,
    snippet_dir: Option<&Path>,
) -> ExistingInstallStatus {
    let plugin_installed = find_existing_skill_file(target, scope, scope_root).is_some()
        || find_existing_external_plugin(target, scope, scope_root).is_some();
    let snippet_exists = snippet_dir
        .map(|dir| {
            let p = dir.join(target.snippet_file_name());
            matches!(fs::symlink_metadata(&p), Ok(m) if m.is_file() && !m.file_type().is_symlink() && !is_windows_reparse_point(&m))
        })
        .unwrap_or(false);
    let mcp_installed =
        snippet_exists || find_existing_native_mcp(target, scope, scope_root).is_some();
    ExistingInstallStatus {
        plugin_installed,
        mcp_installed,
    }
}

/// Render supported harnesses and detection status for `rustport setup --list`.
pub fn format_agent_list(scope: SetupScope, base_dir: &Path, as_json: bool) -> String {
    let detected = detect_installed_agents(scope, base_dir);
    let snippet_dir = match scope {
        SetupScope::Project => Some(base_dir.join(PROJECT_CONFIG_DIR_NAME)),
        SetupScope::Global => resolve_config_dir(),
    };
    if as_json {
        let mut items = String::from("[");
        for (idx, target) in AgentTarget::ALL.iter().enumerate() {
            if idx > 0 {
                items.push(',');
            }
            let is_det = detected.contains(target);
            let existing =
                detect_existing_rustport(*target, scope, base_dir, snippet_dir.as_deref());
            items.push_str(&format!(
                "\n    {{\"agent\": {}, \"label\": {}, \"detected\": {}, \"plugin_installed\": {}, \"mcp_installed\": {}, \"mcp_snippet\": {}, \"skill_dir\": {}, \"target_hint\": {}}}",
                json::escape(target.as_str()),
                json::escape(target.label()),
                is_det,
                existing.plugin_installed,
                existing.mcp_installed,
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
        let existing = detect_existing_rustport(*target, scope, base_dir, snippet_dir.as_deref());
        let mark = match (
            detected.contains(target),
            existing.plugin_installed,
            existing.mcp_installed,
        ) {
            (true, true, true) => "[detected, plugin+mcp]",
            (true, true, false) => "[detected, plugin]",
            (true, false, true) => "[detected, mcp]",
            (true, false, false) => "[detected]",
            (false, true, true) => "[installed: plugin+mcp]",
            (false, true, false) => "[installed: plugin]",
            (false, false, true) => "[installed: mcp]",
            (false, false, false) => "[available]",
        };
        out.push_str(&format!(
            "  {:<12} {:<26} {}  (skill: {})\n",
            target.as_str(),
            mark,
            target.label(),
            target.skill_rel_dir(scope),
        ));
    }
    out.push_str("\nExamples:\n");
    out.push_str("  rustport setup -a claude -a cursor --mcp\n");
    out.push_str("  rustport setup -a antigravity --plugin -g\n");
    out.push_str("  rustport setup -a hermes -g\n");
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
                if meta.file_type().is_symlink() || is_windows_reparse_point(&meta) || !meta.is_dir() {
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

    // Pre-compute read-only existing-install skips BEFORE pre-validation or
    // creating any directories so an all-skipped run never touches disk and
    // never fails on unrelated destination paths.
    let mcp_native: Vec<Option<PathBuf>> = targets
        .iter()
        .map(|target| {
            if !components.mcp || force {
                return None;
            }
            let dest = config_dir.join(target.snippet_file_name());
            if fs::symlink_metadata(&dest).is_ok() {
                return None;
            }
            find_existing_native_mcp(*target, scope, &scope_root)
        })
        .collect();

    let plugin_existing: Vec<Option<PathBuf>> = targets
        .iter()
        .map(|target| {
            if !components.plugin || force {
                return None;
            }
            let rel_dir = target.skill_rel_dir(scope);
            let primary_skill = scope_root.join(rel_dir).join("SKILL.md");
            if fs::symlink_metadata(&primary_skill).is_ok() {
                return None;
            }
            find_existing_extra_skill_file(*target, scope, &scope_root)
                .or_else(|| find_existing_external_plugin(*target, scope, &scope_root))
        })
        .collect();

    let any_mcp_write = components.mcp && mcp_native.iter().any(Option::is_none);
    let any_plugin_write = components.plugin && plugin_existing.iter().any(Option::is_none);

    // Pre-validate all target directories/destinations that will actually be
    // written or symlinked before creating any files so a safety block on a
    // later target never leaves partial artifacts.
    if any_mcp_write {
        validate_config_dir_no_symlink(&config_dir)?;
        for (idx, target) in targets.iter().enumerate() {
            if mcp_native[idx].is_some() {
                continue;
            }
            let fname = target.snippet_file_name();
            let dest = config_dir.join(fname);
            let _ = write_or_plan_file(&dest, target.snippet(), true, force, fname)?;
        }
    }
    if any_plugin_write {
        match install_mode {
            SkillInstallMode::Copy => {
                for (idx, target) in targets.iter().enumerate() {
                    if plugin_existing[idx].is_some() {
                        continue;
                    }
                    let skill_dir = scope_root.join(target.skill_rel_dir(scope));
                    validate_config_dir_no_symlink(&skill_dir)?;
                    let skill_dest = skill_dir.join("SKILL.md");
                    let _ =
                        write_or_plan_file(&skill_dest, SKILL_MD_CONTENT, true, force, "SKILL.md")?;
                }
            }
            SkillInstallMode::Symlink => {
                validate_config_dir_no_symlink(&canonical_dir)?;
                let _ = write_or_plan_file(
                    &canonical_skill_dest,
                    SKILL_MD_CONTENT,
                    true,
                    force,
                    "SKILL.md",
                )?;
                for (idx, target) in targets.iter().enumerate() {
                    if plugin_existing[idx].is_some() {
                        continue;
                    }
                    let rel_dir = target.skill_rel_dir(scope);
                    if rel_dir == CANONICAL_SKILL_REL_DIR {
                        continue;
                    }
                    let link_dir = scope_root.join(rel_dir);
                    let rel_target = canonical_relative_target(rel_dir);
                    let _ = plan_or_create_skill_symlink(
                        &link_dir,
                        &rel_target,
                        true,
                        force,
                        target.as_str(),
                    )?;
                }
            }
        }
    }

    let root = if any_mcp_write && !dry_run {
        ensure_config_dir_no_symlink(&config_dir)?
    } else {
        config_dir.clone()
    };

    let mut items = Vec::with_capacity(
        targets.len() * (usize::from(components.mcp) + usize::from(components.plugin)) + 1,
    );

    let has_canonical_target = targets.iter().enumerate().any(|(idx, t)| {
        plugin_existing[idx].is_none() && t.skill_rel_dir(scope) == CANONICAL_SKILL_REL_DIR
    });
    let mut canonical_action: Option<&'static str> = None;
    if any_plugin_write && install_mode == SkillInstallMode::Symlink {
        let safe_canonical = if dry_run {
            canonical_dir.clone()
        } else {
            ensure_config_dir_no_symlink(&canonical_dir)?
        };
        let dest = safe_canonical.join("SKILL.md");
        let action = write_or_plan_file(&dest, SKILL_MD_CONTENT, dry_run, force, "SKILL.md")?;
        canonical_action = Some(action);
        if !has_canonical_target {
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

    let mut copied_rel_dirs: Vec<(&'static str, &'static str)> = Vec::new();
    for (idx, target) in targets.iter().enumerate() {
        let is_detected = detected.contains(target);
        if components.mcp {
            if let Some(ref native_path) = mcp_native[idx] {
                items.push(SetupPlanItem {
                    agent: target.as_str(),
                    label: target.label(),
                    kind: "mcp",
                    detected: true,
                    snippet_path: native_path.to_string_lossy().replace('\\', "/"),
                    target_hint: target.target_hint(),
                    action: "already_configured",
                    snippet: target.snippet(),
                });
            } else {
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
        }
        if components.plugin {
            let rel_dir = target.skill_rel_dir(scope);
            if let Some(ref ext_path) = plugin_existing[idx] {
                items.push(SetupPlanItem {
                    agent: target.as_str(),
                    label: target.label(),
                    kind: "plugin",
                    detected: true,
                    snippet_path: ext_path.to_string_lossy().replace('\\', "/"),
                    target_hint: rel_dir,
                    action: "already_installed",
                    snippet: "SKILL.md",
                });
                continue;
            }
            match install_mode {
                SkillInstallMode::Copy => {
                    let skill_dir = scope_root.join(rel_dir);
                    let dest = skill_dir.join("SKILL.md");
                    let action = if let Some((_, prior_action)) =
                        copied_rel_dirs.iter().find(|(d, _)| *d == rel_dir)
                    {
                        *prior_action
                    } else {
                        let safe_dir = if dry_run {
                            validate_config_dir_no_symlink(&skill_dir)?;
                            skill_dir.clone()
                        } else {
                            ensure_config_dir_no_symlink(&skill_dir)?
                        };
                        let safe_dest = safe_dir.join("SKILL.md");
                        let a = write_or_plan_file(
                            &safe_dest,
                            SKILL_MD_CONTENT,
                            dry_run,
                            force,
                            "SKILL.md",
                        )?;
                        copied_rel_dirs.push((rel_dir, a));
                        a
                    };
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


const MAX_REFRESH_FILE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct SetupRefreshItem {
    pub scope: &'static str,
    pub agent: &'static str,
    pub label: &'static str,
    pub kind: &'static str,
    pub path: String,
    pub action: &'static str,
    pub blocked_reason: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct SetupRefreshReport {
    pub scopes: Vec<&'static str>,
    pub dry_run: bool,
    pub mcp: bool,
    pub plugin: bool,
    pub updated_count: usize,
    pub up_to_date_count: usize,
    pub outdated_external_count: usize,
    pub items: Vec<SetupRefreshItem>,
}

impl SetupRefreshReport {
    pub fn to_json(&self) -> String {
        let mut scopes_json = String::from("[");
        for (idx, s) in self.scopes.iter().enumerate() {
            if idx > 0 {
                scopes_json.push_str(", ");
            }
            scopes_json.push_str(&json::escape(s));
        }
        scopes_json.push(']');

        let mut items_json = String::from("[");
        for (idx, item) in self.items.iter().enumerate() {
            if idx > 0 {
                items_json.push(',');
            }
            let blocked_suffix = match item.blocked_reason {
                Some(reason) => format!(", \"blocked_reason\": {}", json::escape(reason)),
                None => String::new(),
            };
            items_json.push_str(&format!(
                "\n    {{\"scope\": {}, \"agent\": {}, \"label\": {}, \"kind\": {}, \"path\": {}, \"action\": {}{}}}",
                json::escape(item.scope),
                json::escape(item.agent),
                json::escape(item.label),
                json::escape(item.kind),
                json::escape(&item.path),
                json::escape(item.action),
                blocked_suffix,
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
                "  \"mode\": \"refresh\",\n",
                "  \"scopes\": {},\n",
                "  \"dry_run\": {},\n",
                "  \"mcp\": {},\n",
                "  \"plugin\": {},\n",
                "  \"updated_count\": {},\n",
                "  \"up_to_date_count\": {},\n",
                "  \"outdated_external_count\": {},\n",
                "  \"items\": {}\n",
                "}}\n"
            ),
            scopes_json,
            self.dry_run,
            self.mcp,
            self.plugin,
            self.updated_count,
            self.up_to_date_count,
            self.outdated_external_count,
            items_json,
        )
    }

    pub fn to_human(&self) -> String {
        let mut out = String::new();
        let mode = if self.dry_run { "dry-run" } else { "applied" };
        out.push_str(&format!(
            "rustport setup --refresh ({}, {mode})\n",
            self.scopes.join("+")
        ));
        out.push_str(&format!(
            "  components: mcp={}, plugin={}\n",
            self.mcp, self.plugin
        ));
        if self.items.is_empty() {
            out.push_str("  refreshed: (no installed plugins or MCP snippets found)\n");
            return out;
        }
        let updated_label = if self.dry_run {
            "would_update"
        } else {
            "updated"
        };
        if self.outdated_external_count > 0 {
            out.push_str(&format!(
                "  summary: {} {updated_label}, {} up_to_date, {} external_outdated\n",
                self.updated_count, self.up_to_date_count, self.outdated_external_count
            ));
        } else {
            out.push_str(&format!(
                "  summary: {} {updated_label}, {} up_to_date\n",
                self.updated_count, self.up_to_date_count
            ));
        }
        out.push_str("  items:\n");
        let mut refreshed_local_bundle = false;
        for item in &self.items {
            if item.agent == AgentTarget::Antigravity.as_str()
                && item.kind == "plugin"
                && item.action == "updated"
                && item.path.ends_with("/plugin.json")
            {
                refreshed_local_bundle = true;
            }
            let reason_suffix = match item.blocked_reason {
                Some(reason) => format!(" (blocked: {reason})"),
                None => String::new(),
            };
            out.push_str(&format!(
                "    - [{}] {} [{}:{}]: {}{}\n",
                item.scope,
                crate::update::sanitize_terminal_text(item.label),
                item.kind,
                item.action,
                crate::update::sanitize_terminal_text(&item.path),
                reason_suffix,
            ));
        }
        let has_unblocked_outdated = self
            .items
            .iter()
            .any(|i| i.action == "external_outdated" && i.blocked_reason.is_none());
        if has_unblocked_outdated {
            out.push_str(
                "  hint: run `rustport setup --refresh --update-local-plugins` to update eligible local unmanaged plugin bundles.\n",
            );
        }
        if refreshed_local_bundle {
            out.push_str(
                "  note: restart/reload Antigravity Desktop if its UI caches the previous plugin manifest version.\n",
            );
        }
        out
    }
}

fn read_existing_file_bounded(path: &Path, label: &str) -> Result<Vec<u8>, SafetyError> {
    let meta = fs::symlink_metadata(path).map_err(|e| {
        SafetyError::runtime(format!("failed to inspect installed file '{label}': {e}"))
    })?;
    if meta.file_type().is_symlink() || meta.is_dir() || is_windows_reparse_point(&meta) {
        return Err(SafetyError::new(format!(
            "safety block: refusing to refresh '{label}': destination is a symlink, reparse point, or directory"
        )));
    }
    if meta.len() > MAX_REFRESH_FILE_BYTES {
        return Err(SafetyError::new(format!(
            "safety block: installed file '{label}' exceeds 1 MiB refresh limit"
        )));
    }
    let mut file = safety::open_file_nofollow(path)?;
    let fmeta = file.metadata().map_err(|e| {
        SafetyError::runtime(format!("failed to stat opened file '{label}': {e}"))
    })?;
    if fmeta.file_type().is_symlink()
        || fmeta.is_dir()
        || is_windows_reparse_point(&fmeta)
        || !fmeta.is_file()
        || fmeta.len() > MAX_REFRESH_FILE_BYTES
    {
        return Err(SafetyError::new(format!(
            "safety block: installed file '{label}' is not a regular file within the 1 MiB refresh limit"
        )));
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(&mut file, MAX_REFRESH_FILE_BYTES + 1),
        &mut bytes,
    )
    .map_err(|e| SafetyError::runtime(format!("failed to read installed file '{label}': {e}")))?;
    if bytes.len() as u64 > MAX_REFRESH_FILE_BYTES {
        return Err(SafetyError::new(format!(
            "safety block: installed file '{label}' exceeds 1 MiB refresh limit"
        )));
    }
    Ok(bytes)
}

enum RefreshCandidate {
    File {
        agent: &'static str,
        label: &'static str,
        kind: &'static str,
        path: PathBuf,
        expected: &'static str,
        needs_update: bool,
    },
    SymlinkOk {
        agent: &'static str,
        label: &'static str,
        path: PathBuf,
    },
    External {
        agent: &'static str,
        label: &'static str,
        kind: &'static str,
        path: PathBuf,
        action: &'static str,
        blocked_reason: Option<&'static str>,
    },
    LocalPluginBundle {
        agent: &'static str,
        label: &'static str,
        manifest_path: PathBuf,
        bundle_dir: PathBuf,
    },
}

/// Normalize a canonicalized path for root-containment checks on Windows:
/// strips the verbatim drive-letter prefix `\\?\` (e.g. `\\?\C:\...`) while
/// STILL rejecting UNC (`\\?\UNC\...`) and device (`\\.\...`) paths.
fn strip_windows_verbatim_drive_prefix(path: &Path) -> Option<String> {
    let raw = path.to_str()?;
    let stripped = if let Some(rest) = raw
        .strip_prefix("\\\\?\\")
        .or_else(|| raw.strip_prefix("//?/"))
    {
        let bytes = rest.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            rest
        } else {
            return None;
        }
    } else if raw.starts_with("\\\\")
        || raw.starts_with("//")
        || raw.starts_with("\\/")
        || raw.starts_with("/\\")
    {
        return None;
    } else {
        raw
    };
    let norm = stripped.replace('\\', "/");
    if norm.starts_with("//") {
        return None;
    }
    if cfg!(windows) {
        Some(norm.to_ascii_lowercase())
    } else {
        Some(norm)
    }
}

/// Read an optional JSON file under `scope_root/<rel_path>` without following
/// symlinks/reparse points and bounded by `MAX_REFRESH_FILE_BYTES`.
/// Returns `Ok(None)` when the file does not exist, `Ok(Some(val))` on valid JSON,
/// or `Err(blocked_reason)` on symlink/reparse point or malformed/oversized JSON.
fn read_optional_json_no_symlink(
    scope_root: &Path,
    rel_path: &str,
) -> Result<Option<json::Value>, &'static str> {
    if !relative_ancestors_no_symlink(scope_root, rel_path) {
        return Err("symlink_or_reparse_point");
    }
    let path = scope_root.join(rel_path);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("malformed_manifest"),
        Ok(meta) => {
            if meta.file_type().is_symlink() || meta.is_dir() || is_windows_reparse_point(&meta) {
                return Err("symlink_or_reparse_point");
            }
            if meta.len() > MAX_REFRESH_FILE_BYTES {
                return Err("malformed_manifest");
            }
        }
    }
    let mut file = match safety::open_file_nofollow(&path) {
        Ok(f) => f,
        Err(_) => return Err("symlink_or_reparse_point"),
    };
    let Ok(fmeta) = file.metadata() else {
        return Err("malformed_manifest");
    };
    if fmeta.file_type().is_symlink()
        || fmeta.is_dir()
        || is_windows_reparse_point(&fmeta)
        || !fmeta.is_file()
        || fmeta.len() > MAX_REFRESH_FILE_BYTES
    {
        return Err("symlink_or_reparse_point");
    }
    let mut bytes = Vec::new();
    if std::io::Read::read_to_end(
        &mut std::io::Read::take(&mut file, MAX_REFRESH_FILE_BYTES + 1),
        &mut bytes,
    )
    .is_err()
        || bytes.len() as u64 > MAX_REFRESH_FILE_BYTES
    {
        return Err("malformed_manifest");
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Err("malformed_manifest");
    };
    match json::parse(text) {
        Ok(val) => Ok(Some(val)),
        Err(_) => Err("malformed_manifest"),
    }
}

fn json_get_nested<'a>(val: &'a json::Value, keys: &[&str]) -> Option<&'a json::Value> {
    let mut cur = val;
    for key in keys {
        match cur {
            json::Value::Object(entries) => {
                cur = entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)?;
            }
            _ => return None,
        }
    }
    Some(cur)
}

/// Inspect a detected external plugin manifest (`plugin.json`) read-only and
/// compare `"version"` against `CARGO_PKG_VERSION` via `SemVer::parse` + `Ord`.
fn inspect_external_plugin_version(
    ext_path: &Path,
) -> (&'static str, Option<&'static str>) {
    if ext_path.file_name().and_then(|n| n.to_str()) != Some("plugin.json") {
        return ("external_plugin", None);
    }
    let bytes = match read_existing_file_bounded(ext_path, "plugin.json") {
        Ok(b) => b,
        Err(_) => return ("external_plugin", Some("malformed_manifest")),
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return ("external_plugin", Some("malformed_manifest"));
    };
    let Ok(parsed) = json::parse(text) else {
        return ("external_plugin", Some("malformed_manifest"));
    };
    let name = match json_get_nested(&parsed, &["name"]) {
        Some(json::Value::String(s)) => s.as_str(),
        _ => return ("external_plugin", Some("malformed_manifest")),
    };
    if name != "rustport" {
        return ("external_plugin", Some("identity_mismatch"));
    }
    let version_str = match json_get_nested(&parsed, &["version"]) {
        Some(json::Value::String(s)) => s.as_str(),
        _ => return ("external_plugin", Some("malformed_manifest")),
    };
    let Ok(installed_ver) = crate::update::SemVer::parse(version_str) else {
        return ("external_plugin", Some("malformed_manifest"));
    };
    let Ok(current_ver) = crate::update::SemVer::parse(env!("CARGO_PKG_VERSION")) else {
        return ("external_plugin", None);
    };
    if installed_ver < current_ver {
        ("external_outdated", None)
    } else {
        ("external_plugin", None)
    }
}

/// Run all fail-closed safety gates before mutating an Antigravity local plugin
/// bundle under `<scope_root>/.gemini/config/plugins/rustport`.
///
/// Note on pure-`std` TOCTOU: `std` does not expose `openat2(RESOLVE_NO_SYMLINKS)`,
/// so a concurrent directory swap between ancestor validation and file open is a
/// documented residual OS race; we mitigate it by validating every ancestor and
/// leaf before open AND using `safety::open_file_nofollow` / `open_staged_write_nofollow`.
fn check_local_plugin_refresh_gates(
    scope_root: &Path,
    bundle_dir: &Path,
) -> Result<(), &'static str> {
    if !is_safe_base_dir(scope_root) || !is_safe_base_dir(bundle_dir) {
        return Err("symlink_or_reparse_point");
    }
    if !relative_ancestors_no_symlink(scope_root, ".gemini/config/plugins/rustport") {
        return Err("symlink_or_reparse_point");
    }
    if validate_config_dir_no_symlink(bundle_dir).is_err() {
        return Err("symlink_or_reparse_point");
    }
    match fs::symlink_metadata(bundle_dir) {
        Ok(meta)
            if !meta.file_type().is_symlink()
                && !is_windows_reparse_point(&meta)
                && meta.is_dir() => {}
        _ => return Err("symlink_or_reparse_point"),
    }
    let expected_root = scope_root.join(".gemini/config/plugins/rustport");
    let Ok(canon_expected) = fs::canonicalize(&expected_root) else {
        return Err("symlink_or_reparse_point");
    };
    let Ok(canon_bundle) = fs::canonicalize(bundle_dir) else {
        return Err("symlink_or_reparse_point");
    };
    let Some(norm_expected) = strip_windows_verbatim_drive_prefix(&canon_expected) else {
        return Err("symlink_or_reparse_point");
    };
    let Some(norm_bundle) = strip_windows_verbatim_drive_prefix(&canon_bundle) else {
        return Err("symlink_or_reparse_point");
    };
    if norm_bundle != norm_expected {
        return Err("symlink_or_reparse_point");
    }

    if let Some(cfg_json) =
        read_optional_json_no_symlink(scope_root, ".gemini/config/config.json")?
    {
        if let Some(installed_from) =
            json_get_nested(&cfg_json, &["plugins", "rustport", "installedFrom"])
        {
            match installed_from {
                json::Value::Null => {}
                json::Value::String(s) if s.trim().is_empty() => {}
                _ => return Err("marketplace_managed"),
            }
        }
    }
    if let Some(sync_json) = read_optional_json_no_symlink(
        scope_root,
        ".gemini/config/remote_plugin_sync_state.json",
    )? {
        if let Some(entry) = json_get_nested(&sync_json, &["plugins", "rustport"]) {
            if !matches!(entry, json::Value::Null) {
                return Err("remote_sync_managed");
            }
        }
    }

    let git_marker = bundle_dir.join(".git");
    match fs::symlink_metadata(&git_marker) {
        Ok(_) => return Err("git_checkout"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err("symlink_or_reparse_point"),
    }
    for (rel_file, _, _) in LOCAL_PLUGIN_REFRESH_FILES {
        if let Some(rel_parent) = Path::new(rel_file).parent() {
            let mut cur = bundle_dir.to_path_buf();
            for comp in rel_parent.components() {
                let Component::Normal(part) = comp else {
                    return Err("symlink_or_reparse_point");
                };
                cur.push(part);
                match fs::symlink_metadata(&cur) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                    Err(_) => return Err("symlink_or_reparse_point"),
                    Ok(meta) => {
                        if meta.file_type().is_symlink()
                            || is_windows_reparse_point(&meta)
                            || !meta.is_dir()
                        {
                            return Err("symlink_or_reparse_point");
                        }
                    }
                }
            }
        }
        let target = bundle_dir.join(rel_file);
        match fs::symlink_metadata(&target) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err("symlink_or_reparse_point"),
            Ok(meta) => {
                if meta.file_type().is_symlink() || meta.is_dir() || is_windows_reparse_point(&meta)
                {
                    return Err("symlink_or_reparse_point");
                }
            }
        }
    }
    Ok(())
}

fn is_file_lock_error(err: &SafetyError) -> bool {
    let msg = err.message.to_ascii_lowercase();
    msg.contains("sharing violation")
        || msg.contains("being used by another process")
        || msg.contains("access is denied")
        || msg.contains("permission denied")
        || msg.contains("os error 32")
        || msg.contains("os error 5")
}

/// Apply atomic staged refresh across `LOCAL_PLUGIN_REFRESH_FILES`, writing
/// `plugin.json` LAST so a partial failure leaves the bundle detectable as
/// `external_outdated` for safe idempotent re-run.
fn apply_local_plugin_bundle_refresh(bundle_dir: &Path) -> Result<(), &'static str> {
    for (rel_file, content, only_if_present) in LOCAL_PLUGIN_REFRESH_FILES {
        let dest = bundle_dir.join(rel_file);
        let exists = match fs::symlink_metadata(&dest) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || meta.is_dir() || is_windows_reparse_point(&meta)
                {
                    return Err("symlink_or_reparse_point");
                }
                true
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e)
                if e.kind() == io::ErrorKind::PermissionDenied
                    || matches!(e.raw_os_error(), Some(5 | 32)) =>
            {
                return Err("write_locked");
            }
            Err(_) => return Err("symlink_or_reparse_point"),
        };
        if *only_if_present && !exists {
            continue;
        }
        if let Some(parent) = dest.parent() {
            if ensure_config_dir_no_symlink(parent).is_err() {
                return Err("symlink_or_reparse_point");
            }
        }
        if let Err(e) = write_or_plan_file(&dest, content, false, true, rel_file) {
            if is_file_lock_error(&e) || e.kind != crate::safety::ErrorKind::Safety {
                return Err("write_locked");
            }
            return Err("symlink_or_reparse_point");
        }
    }
    Ok(())
}

fn inspect_existing_skill_file(
    skill_dir: &Path,
    agent: &'static str,
    label: &'static str,
) -> Result<Option<RefreshCandidate>, SafetyError> {
    validate_config_dir_no_symlink(skill_dir)?;
    let skill_dest = skill_dir.join("SKILL.md");
    match fs::symlink_metadata(&skill_dest) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(SafetyError::runtime(format!(
            "failed to inspect installed skill '{label}': {e}"
        ))),
        Ok(_) => {
            let existing = read_existing_file_bounded(&skill_dest, label)?;
            let needs_update = existing != SKILL_MD_CONTENT.as_bytes();
            Ok(Some(RefreshCandidate::File {
                agent,
                label,
                kind: "plugin",
                path: skill_dest,
                expected: SKILL_MD_CONTENT,
                needs_update,
            }))
        }
    }
}

/// Scan only already-installed `SKILL.md` files (canonical + per-agent copies)
/// and existing standalone MCP snippets in a single `scope`, diffing them
/// against this binary's embedded templates and updating only outdated files.
/// Never creates directories or files for unused harnesses.
pub fn run_setup_refresh_in_scope(
    scope: SetupScope,
    components: SetupComponents,
    dry_run: bool,
    override_config_dir: Option<&Path>,
    override_scope_root: Option<&Path>,
) -> Result<Vec<SetupRefreshItem>, SafetyError> {
    run_setup_refresh_in_scope_with_options(
        scope,
        components,
        dry_run,
        false,
        override_config_dir,
        override_scope_root,
    )
}

pub fn run_setup_refresh_in_scope_with_options(
    scope: SetupScope,
    components: SetupComponents,
    dry_run: bool,
    update_local_plugins: bool,
    override_config_dir: Option<&Path>,
    override_scope_root: Option<&Path>,
) -> Result<Vec<SetupRefreshItem>, SafetyError> {
    let config_dir = match override_config_dir {
        Some(p) => Some(p.to_path_buf()),
        None => resolve_snippet_dir(scope),
    };
    let scope_root = match override_scope_root {
        Some(p) => Some(p.to_path_buf()),
        None => resolve_scope_root(scope),
    };

    if let Some(ref p) = config_dir {
        if !is_safe_base_dir(p) {
            return Err(SafetyError::new(
                "safety block: refresh config directory must be an absolute path without traversal or control chars",
            ));
        }
    }
    if let Some(ref p) = scope_root {
        if !is_safe_base_dir(p) {
            return Err(SafetyError::new(
                "safety block: refresh scope root must be an absolute path without traversal or control chars",
            ));
        }
    }

    // Pass 1: discover and validate all existing targets before writing anything.
    let mut candidates: Vec<RefreshCandidate> = Vec::new();

    if components.plugin {
        if let Some(ref root) = scope_root {
            let canonical_dir = root.join(CANONICAL_SKILL_REL_DIR);
            match fs::symlink_metadata(&canonical_dir) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() || is_windows_reparse_point(&meta) || !meta.is_dir() {
                        return Err(SafetyError::new(
                            "safety block: canonical skill directory must be a real directory, not a symlink",
                        ));
                    }
                    if let Some(cand) = inspect_existing_skill_file(
                        &canonical_dir,
                        AgentTarget::Generic.as_str(),
                        "Canonical skill store",
                    )? {
                        candidates.push(cand);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(SafetyError::runtime(format!(
                        "failed to inspect canonical skill directory: {e}"
                    )));
                }
            }

            let mut scanned_rel_dirs: Vec<&'static str> = vec![CANONICAL_SKILL_REL_DIR];
            for target in AgentTarget::ALL {
                let mut rel_dirs: Vec<&'static str> = Vec::with_capacity(
                    1 + target.extra_skill_rel_dirs(scope).len(),
                );
                rel_dirs.push(target.skill_rel_dir(scope));
                rel_dirs.extend_from_slice(target.extra_skill_rel_dirs(scope));

                for rel_dir in rel_dirs {
                    if scanned_rel_dirs.contains(&rel_dir) {
                        continue;
                    }
                    scanned_rel_dirs.push(rel_dir);
                    let skill_dir = root.join(rel_dir);
                    match fs::symlink_metadata(&skill_dir) {
                        Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                        Err(e) => {
                            return Err(SafetyError::runtime(format!(
                                "failed to inspect skill directory for '{}': {e}",
                                target.as_str()
                            )));
                        }
                        Ok(meta) => {
                            if meta.file_type().is_symlink() {
                                let parent = skill_dir.parent().ok_or_else(|| {
                                    SafetyError::new(
                                        "safety block: skill symlink has no parent directory",
                                    )
                                })?;
                                validate_config_dir_no_symlink(parent)?;
                                let existing = fs::read_link(&skill_dir).map_err(|e| {
                                    SafetyError::runtime(format!(
                                        "failed to read skill symlink '{}': {e}",
                                        target.as_str()
                                    ))
                                })?;
                                let normalized = existing.to_string_lossy().replace('\\', "/");
                                let normalized_trimmed = normalized.trim_end_matches('/');
                                let expected_rel = canonical_relative_target(rel_dir);
                                let matches_canonical = if cfg!(windows) {
                                    normalized_trimmed.eq_ignore_ascii_case(&expected_rel)
                                } else {
                                    normalized_trimmed == expected_rel
                                };
                                if !matches_canonical {
                                    return Err(SafetyError::new(format!(
                                        "safety block: existing symlink for '{}' does not point to canonical rustport skill store",
                                        target.as_str()
                                    )));
                                }
                                candidates.push(RefreshCandidate::SymlinkOk {
                                    agent: target.as_str(),
                                    label: target.label(),
                                    path: skill_dir,
                                });
                                continue;
                            }
                            if is_windows_reparse_point(&meta) {
                                return Err(SafetyError::new(format!(
                                    "safety block: existing reparse point/junction for '{}' is not a canonical rustport symlink",
                                    target.as_str()
                                )));
                            }
                            if !meta.is_dir() {
                                return Err(SafetyError::new(format!(
                                    "safety block: skill path for '{}' is not a directory",
                                    target.as_str()
                                )));
                            }
                            if let Some(cand) = inspect_existing_skill_file(
                                &skill_dir,
                                target.as_str(),
                                target.label(),
                            )? {
                                candidates.push(cand);
                            }
                        }
                    }
                }

                // External harness plugin bundle detection with read-only semver check
                // and opt-in local refresh (`--update-local-plugins`) for eligible
                // Antigravity unmanaged local bundles.
                if let Some(ext_path) = find_existing_external_plugin(*target, scope, root) {
                    let (action, blocked_reason) = inspect_external_plugin_version(&ext_path);
                    if action == "external_outdated"
                        && update_local_plugins
                        && *target == AgentTarget::Antigravity
                        && scope == SetupScope::Global
                    {
                        if let Some(bundle_dir) = ext_path.parent() {
                            match check_local_plugin_refresh_gates(root, bundle_dir) {
                                Ok(()) => {
                                    candidates.push(RefreshCandidate::LocalPluginBundle {
                                        agent: target.as_str(),
                                        label: target.label(),
                                        manifest_path: ext_path.clone(),
                                        bundle_dir: bundle_dir.to_path_buf(),
                                    });
                                    continue;
                                }
                                Err(reason) => {
                                    candidates.push(RefreshCandidate::External {
                                        agent: target.as_str(),
                                        label: target.label(),
                                        kind: "plugin",
                                        path: ext_path,
                                        action: "external_outdated",
                                        blocked_reason: Some(reason),
                                    });
                                    continue;
                                }
                            }
                        }
                    }
                    candidates.push(RefreshCandidate::External {
                        agent: target.as_str(),
                        label: target.label(),
                        kind: "plugin",
                        path: ext_path,
                        action,
                        blocked_reason,
                    });
                }
            }
        }
    }

    if components.mcp {
        if let Some(ref cfg_dir) = config_dir {
            match fs::symlink_metadata(cfg_dir) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(SafetyError::runtime(format!(
                        "failed to inspect MCP snippet directory: {e}"
                    )));
                }
                Ok(meta) => {
                    if meta.file_type().is_symlink() || is_windows_reparse_point(&meta) || !meta.is_dir() {
                        return Err(SafetyError::new(
                            "safety block: MCP snippet directory must be a real directory, not a symlink",
                        ));
                    }
                    validate_config_dir_no_symlink(cfg_dir)?;
                    for target in AgentTarget::ALL {
                        let fname = target.snippet_file_name();
                        let dest = cfg_dir.join(fname);
                        match fs::symlink_metadata(&dest) {
                            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                            Err(e) => {
                                return Err(SafetyError::runtime(format!(
                                    "failed to inspect MCP snippet '{fname}': {e}"
                                )));
                            }
                            Ok(_) => {
                                let existing = read_existing_file_bounded(&dest, fname)?;
                                let expected = target.snippet();
                                let needs_update = existing != expected.as_bytes();
                                candidates.push(RefreshCandidate::File {
                                    agent: target.as_str(),
                                    label: target.label(),
                                    kind: "mcp",
                                    path: dest,
                                    expected,
                                    needs_update,
                                });
                            }
                        }
                    }
                }
            }
        }
        // Read-only detection of native harness MCP configs mentioning `rustport`.
        if let Some(ref root) = scope_root {
            for target in AgentTarget::ALL {
                if let Some(native_path) = find_existing_native_mcp(*target, scope, root) {
                    candidates.push(RefreshCandidate::External {
                        agent: target.as_str(),
                        label: target.label(),
                        kind: "mcp",
                        path: native_path,
                        action: "native_mcp_ok",
                        blocked_reason: None,
                    });
                }
            }
        }
    }

    // Pass 2: apply updates atomically (or report dry-run).
    let mut items = Vec::with_capacity(candidates.len());
    for cand in candidates {
        match cand {
            RefreshCandidate::SymlinkOk { agent, label, path } => {
                items.push(SetupRefreshItem {
                    scope: scope.as_str(),
                    agent,
                    label,
                    kind: "plugin",
                    path: path.to_string_lossy().replace('\\', "/"),
                    action: "symlink_ok",
                    blocked_reason: None,
                });
            }
            RefreshCandidate::External {
                agent,
                label,
                kind,
                path,
                action,
                blocked_reason,
            } => {
                items.push(SetupRefreshItem {
                    scope: scope.as_str(),
                    agent,
                    label,
                    kind,
                    path: path.to_string_lossy().replace('\\', "/"),
                    action,
                    blocked_reason,
                });
            }
            RefreshCandidate::LocalPluginBundle {
                agent,
                label,
                manifest_path,
                bundle_dir,
            } => {
                let (action, blocked_reason) = if dry_run {
                    ("would_update", None)
                } else {
                    match apply_local_plugin_bundle_refresh(&bundle_dir) {
                        Ok(()) => ("updated", None),
                        Err(reason) => ("external_outdated", Some(reason)),
                    }
                };
                items.push(SetupRefreshItem {
                    scope: scope.as_str(),
                    agent,
                    label,
                    kind: "plugin",
                    path: manifest_path.to_string_lossy().replace('\\', "/"),
                    action,
                    blocked_reason,
                });
            }
            RefreshCandidate::File {
                agent,
                label,
                kind,
                path,
                expected,
                needs_update,
            } => {
                let action = if !needs_update {
                    "up_to_date"
                } else if dry_run {
                    "would_update"
                } else {
                    write_or_plan_file(&path, expected, false, true, label)?;
                    "updated"
                };
                items.push(SetupRefreshItem {
                    scope: scope.as_str(),
                    agent,
                    label,
                    kind,
                    path: path.to_string_lossy().replace('\\', "/"),
                    action,
                    blocked_reason: None,
                });
            }
        }
    }

    Ok(items)
}

/// Refresh already-installed plugins (`SKILL.md`) and standalone MCP snippets
/// across the requested `scopes`, deduplicating by exact normalized destination
/// path so global-only locations (e.g. Antigravity & OpenCode) are still
/// refreshed even when `cwd == HOME`.
pub fn run_setup_refresh(
    scopes: &[SetupScope],
    components: SetupComponents,
    dry_run: bool,
) -> Result<SetupRefreshReport, SafetyError> {
    run_setup_refresh_with_options(scopes, components, dry_run, false)
}

pub fn run_setup_refresh_with_options(
    scopes: &[SetupScope],
    components: SetupComponents,
    dry_run: bool,
    update_local_plugins: bool,
) -> Result<SetupRefreshReport, SafetyError> {
    let mut seen_scopes: Vec<&'static str> = Vec::new();
    let mut seen_paths: Vec<String> = Vec::new();
    let mut all_items: Vec<SetupRefreshItem> = Vec::new();

    for &scope in scopes {
        let root = resolve_scope_root(scope);
        let cfg = resolve_snippet_dir(scope);
        if root.is_none() && cfg.is_none() {
            continue;
        }
        if !seen_scopes.contains(&scope.as_str()) {
            seen_scopes.push(scope.as_str());
        }
        let items = run_setup_refresh_in_scope_with_options(
            scope,
            components,
            dry_run,
            update_local_plugins,
            cfg.as_deref(),
            root.as_deref(),
        )?;
        for item in items {
            let dedup_key = if cfg!(windows) {
                item.path.to_ascii_lowercase()
            } else {
                item.path.clone()
            };
            if !seen_paths.contains(&dedup_key) {
                seen_paths.push(dedup_key);
                all_items.push(item);
            }
        }
    }

    if seen_scopes.is_empty() {
        return Err(SafetyError::runtime(
            "could not resolve any safe scope root or config directory for --refresh",
        ));
    }

    let updated_count = all_items
        .iter()
        .filter(|i| matches!(i.action, "updated" | "would_update"))
        .count();
    let up_to_date_count = all_items
        .iter()
        .filter(|i| {
            i.blocked_reason.is_none()
                && matches!(
                    i.action,
                    "up_to_date" | "symlink_ok" | "external_plugin" | "native_mcp_ok"
                )
        })
        .count();
    let outdated_external_count = all_items
        .iter()
        .filter(|i| i.action == "external_outdated")
        .count();

    Ok(SetupRefreshReport {
        scopes: seen_scopes,
        dry_run,
        mcp: components.mcp,
        plugin: components.plugin,
        updated_count,
        up_to_date_count,
        outdated_external_count,
        items: all_items,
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
        assert!(tmp.join(".agents/skills/rustport/SKILL.md").is_file());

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
        assert_eq!(AgentTarget::parse("all").unwrap().len(), 8);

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

    #[test]
    fn setup_refresh_updates_only_outdated_installed_plugins_and_mcp_snippets() {
        let base = env::temp_dir().join(format!(
            "rustport_setup_refresh_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let cfg_dir = base.join(".rustport");
        let claude_skill_dir = base.join(".claude").join("skills").join("rustport");
        let canonical_dir = base.join(".agents").join("skills").join("rustport");
        fs::create_dir_all(&cfg_dir).unwrap();
        fs::create_dir_all(&claude_skill_dir).unwrap();
        fs::create_dir_all(&canonical_dir).unwrap();

        // Outdated Claude SKILL.md + up-to-date canonical SKILL.md
        fs::write(claude_skill_dir.join("SKILL.md"), "# stale v0.2.4 skill\n").unwrap();
        fs::write(canonical_dir.join("SKILL.md"), SKILL_MD_CONTENT).unwrap();
        // Outdated Claude MCP snippet + up-to-date Codex MCP snippet
        fs::write(cfg_dir.join("mcp.claude.json"), "{\"old\": true}\n").unwrap();
        fs::write(cfg_dir.join("mcp.codex.toml"), CODEX_SNIPPET_TOML).unwrap();

        // Dry-run reports would_update without modifying files
        let dry_items = run_setup_refresh_in_scope(
            SetupScope::Project,
            SetupComponents::default(),
            true,
            Some(&cfg_dir),
            Some(&base),
        )
        .unwrap();
        assert_eq!(dry_items.len(), 4);
        assert!(dry_items.iter().any(|i| i.agent == "claude" && i.kind == "plugin" && i.action == "would_update"));
        assert!(dry_items.iter().any(|i| i.agent == "generic" && i.kind == "plugin" && i.action == "up_to_date"));
        assert!(dry_items.iter().any(|i| i.agent == "claude" && i.kind == "mcp" && i.action == "would_update"));
        assert!(dry_items.iter().any(|i| i.agent == "codex" && i.kind == "mcp" && i.action == "up_to_date"));
        assert_eq!(
            fs::read_to_string(claude_skill_dir.join("SKILL.md")).unwrap(),
            "# stale v0.2.4 skill\n"
        );

        // Apply refresh updates only outdated files and never creates unused harness dirs
        let applied = run_setup_refresh_in_scope(
            SetupScope::Project,
            SetupComponents::default(),
            false,
            Some(&cfg_dir),
            Some(&base),
        )
        .unwrap();
        assert!(applied.iter().any(|i| i.agent == "claude" && i.kind == "plugin" && i.action == "updated"));
        assert!(applied.iter().any(|i| i.agent == "claude" && i.kind == "mcp" && i.action == "updated"));
        assert_eq!(
            fs::read_to_string(claude_skill_dir.join("SKILL.md")).unwrap(),
            SKILL_MD_CONTENT
        );
        assert_eq!(
            fs::read_to_string(cfg_dir.join("mcp.claude.json")).unwrap(),
            MCP_SNIPPET_JSON
        );
        // Unused harnesses must NOT be created
        assert!(!base.join(".cursor").exists());
        assert!(!base.join(".gemini").exists());
        assert!(!cfg_dir.join("mcp.cursor.json").exists());

        // Second run is 100% up_to_date
        let second = run_setup_refresh_in_scope(
            SetupScope::Project,
            SetupComponents::default(),
            false,
            Some(&cfg_dir),
            Some(&base),
        )
        .unwrap();
        assert!(second.iter().all(|i| i.action == "up_to_date"));

        let _ = fs::remove_dir_all(&base);
    }


    #[test]
    fn setup_refresh_global_antigravity_and_opencode_and_report_rendering() {
        let base = env::temp_dir().join(format!(
            "rustport_setup_refresh_global_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let ag_global = base.join(".gemini").join("antigravity").join("global_skills").join("rustport");
        let oc_global = base.join(".config").join("opencode").join("skills").join("rustport");
        fs::create_dir_all(&ag_global).unwrap();
        fs::create_dir_all(&oc_global).unwrap();
        fs::write(ag_global.join("SKILL.md"), "# old global ag\n").unwrap();
        fs::write(oc_global.join("SKILL.md"), "# old global oc\n").unwrap();

        let items = run_setup_refresh_in_scope(
            SetupScope::Global,
            SetupComponents { mcp: false, plugin: true },
            false,
            Some(&base.join(".config").join("rustport")),
            Some(&base),
        )
        .unwrap();
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|i| i.action == "updated"));
        assert_eq!(fs::read_to_string(ag_global.join("SKILL.md")).unwrap(), SKILL_MD_CONTENT);
        assert_eq!(fs::read_to_string(oc_global.join("SKILL.md")).unwrap(), SKILL_MD_CONTENT);

        let report = SetupRefreshReport {
            scopes: vec!["global"],
            dry_run: false,
            mcp: false,
            plugin: true,
            updated_count: 2,
            up_to_date_count: 0,
            outdated_external_count: 0,
            items,
        };
        assert!(report.to_human().contains("2 updated, 0 up_to_date"));
        assert!(report.to_json().contains("\"mode\": \"refresh\""));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn setup_refresh_to_human_strips_terminal_escapes() {
        let report = SetupRefreshReport {
            scopes: vec!["project"],
            dry_run: true,
            mcp: false,
            plugin: true,
            updated_count: 1,
            up_to_date_count: 0,
            outdated_external_count: 0,
            items: vec![SetupRefreshItem {
                scope: "project",
                agent: "canonical",
                label: "Canonical skill store",
                kind: "plugin",
                path: "/tmp/evil\x1b[31m\x1b]52;c;ZGF0YQ==\x07\u{202E}/SKILL.md".to_string(),
                action: "would_update",
                blocked_reason: None,
            }],
        };
        let human = report.to_human();
        assert!(!human.contains('\x1b'));
        assert!(!human.contains('\x07'));
        assert!(!human.contains('\u{202E}'));
        assert!(human.contains("/tmp/evil/SKILL.md"));
    }

    fn unique_temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rustport_setup_{}_{}_{}",
            label,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn hermes_target_parse_snippet_skill_and_native_yaml_detection() {
        let parsed = AgentTarget::parse("hermes,hermes-agent").unwrap();
        assert_eq!(parsed, vec![AgentTarget::Hermes]);
        assert_eq!(AgentTarget::Hermes.snippet_file_name(), "mcp.hermes.yaml");
        assert!(AgentTarget::Hermes.snippet().contains("mcp_servers:"));
        assert!(AgentTarget::Hermes.snippet().contains("rustport:"));

        let tmp = unique_temp_dir("hermes_native");
        let hermes_dir = tmp.join(".hermes");
        fs::create_dir_all(&hermes_dir).unwrap();
        let cfg_yaml = hermes_dir.join("config.yaml");
        let original_yaml = "mcp_servers:\n  rustport:\n    command: rustport\n    args: [\"mcp\"]\n";
        fs::write(&cfg_yaml, original_yaml).unwrap();

        let detected = detect_installed_agents(SetupScope::Global, &tmp);
        assert!(detected.contains(&AgentTarget::Hermes));

        let status = detect_existing_rustport(AgentTarget::Hermes, SetupScope::Global, &tmp, None);
        assert!(status.mcp_installed);
        assert!(!status.plugin_installed);

        let list_json = format_agent_list(SetupScope::Global, &tmp, true);
        assert!(list_json.contains("\"agent\": \"hermes\""));
        assert!(list_json.contains("\"mcp_installed\": true"));

        let snippet_dir = tmp.join("cfg");
        let rep = run_setup_with_options(
            &[AgentTarget::Hermes],
            SetupScope::Global,
            SetupComponents::default(),
            false,
            false,
            Some(&snippet_dir),
            Some(&tmp),
        )
        .unwrap();
        assert!(rep
            .items
            .iter()
            .any(|i| i.agent == "hermes" && i.kind == "mcp" && i.action == "already_configured"));
        assert!(rep
            .items
            .iter()
            .any(|i| i.agent == "hermes" && i.kind == "plugin" && i.action == "written"));
        assert!(tmp.join(".hermes/skills/rustport/SKILL.md").is_file());
        // Native Hermes config must never be modified.
        assert_eq!(fs::read_to_string(&cfg_yaml).unwrap(), original_yaml);

        let refreshed = run_setup_refresh_in_scope(
            SetupScope::Global,
            SetupComponents::default(),
            false,
            Some(&snippet_dir),
            Some(&tmp),
        )
        .unwrap();
        assert!(refreshed
            .iter()
            .any(|i| i.agent == "hermes" && i.kind == "mcp" && i.action == "native_mcp_ok"));
        assert!(refreshed
            .iter()
            .any(|i| i.agent == "hermes" && i.kind == "plugin" && i.action == "up_to_date"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn antigravity_modern_plugin_bundle_and_multi_path_refresh() {
        let tmp = unique_temp_dir("antigravity_modern");
        let plugin_dir = tmp.join(".gemini/config/plugins/rustport");
        fs::create_dir_all(&plugin_dir).unwrap();
        let plugin_json = plugin_dir.join("plugin.json");
        let mcp_json = plugin_dir.join("mcp_config.json");
        let orig_plugin = "{\"name\": \"rustport\", \"version\": \"0.3.1\"}\n";
        let orig_mcp = "{\"mcpServers\": {\"rustport\": {\"command\": \"rustport\", \"args\": [\"mcp\"]}}}\n";
        fs::write(&plugin_json, orig_plugin).unwrap();
        fs::write(&mcp_json, orig_mcp).unwrap();

        // Also seed an outdated skill in modern `.gemini/config/skills/rustport`
        // and legacy `.gemini/antigravity/skills/rustport`.
        let modern_skill = tmp.join(".gemini/config/skills/rustport");
        let legacy_skill = tmp.join(".gemini/antigravity/skills/rustport");
        fs::create_dir_all(&modern_skill).unwrap();
        fs::create_dir_all(&legacy_skill).unwrap();
        fs::write(modern_skill.join("SKILL.md"), "outdated modern\n").unwrap();
        fs::write(legacy_skill.join("SKILL.md"), "outdated legacy\n").unwrap();

        let detected = detect_installed_agents(SetupScope::Global, &tmp);
        assert!(detected.contains(&AgentTarget::Antigravity));

        let snippet_dir = tmp.join("cfg");
        // Fresh setup without --force detects existing native MCP & external plugin bundle.
        let fresh = run_setup_with_options(
            &[AgentTarget::Antigravity],
            SetupScope::Global,
            SetupComponents::default(),
            false,
            false,
            Some(&snippet_dir),
            Some(&tmp),
        )
        .unwrap();
        assert!(fresh
            .items
            .iter()
            .any(|i| i.agent == "antigravity" && i.kind == "mcp" && i.action == "already_configured"));

        // Refresh updates both outdated SKILL.md copies and reports external plugin + native MCP.
        let refreshed = run_setup_refresh_in_scope(
            SetupScope::Global,
            SetupComponents::default(),
            false,
            Some(&snippet_dir),
            Some(&tmp),
        )
        .unwrap();
        assert!(refreshed
            .iter()
            .any(|i| i.agent == "antigravity" && i.kind == "plugin" && i.action == "external_outdated"));
        assert!(refreshed
            .iter()
            .any(|i| i.agent == "antigravity" && i.kind == "mcp" && i.action == "native_mcp_ok"));
        assert_eq!(
            fs::read_to_string(modern_skill.join("SKILL.md")).unwrap(),
            SKILL_MD_CONTENT
        );
        assert_eq!(
            fs::read_to_string(legacy_skill.join("SKILL.md")).unwrap(),
            SKILL_MD_CONTENT
        );
        // External plugin bundle files must remain completely untouched.
        assert_eq!(fs::read_to_string(&plugin_json).unwrap(), orig_plugin);
        assert_eq!(fs::read_to_string(&mcp_json).unwrap(), orig_mcp);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn native_mcp_detection_across_claude_codex_cursor_opencode() {
        let tmp = unique_temp_dir("native_mcp_matrix");
        fs::create_dir_all(tmp.join(".claude")).unwrap();
        fs::write(
            tmp.join(".claude/settings.json"),
            "{\"mcpServers\": {\"rustport\": {\"command\": \"rustport\"}}}",
        )
        .unwrap();
        fs::create_dir_all(tmp.join(".codex")).unwrap();
        fs::write(
            tmp.join(".codex/config.toml"),
            "[mcp_servers.rustport]\ncommand = \"rustport\"\n",
        )
        .unwrap();
        fs::create_dir_all(tmp.join(".cursor")).unwrap();
        fs::write(
            tmp.join(".cursor/mcp.json"),
            "{\"mcpServers\": {\"rustport\": {\"command\": \"rustport\"}}}",
        )
        .unwrap();
        fs::create_dir_all(tmp.join(".config/opencode")).unwrap();
        fs::write(
            tmp.join(".config/opencode/opencode.json"),
            "{\"mcp\": {\"rustport\": {\"command\": [\"rustport\", \"mcp\"]}}}",
        )
        .unwrap();

        for target in [
            AgentTarget::Claude,
            AgentTarget::Codex,
            AgentTarget::Cursor,
            AgentTarget::OpenCode,
        ] {
            let st = detect_existing_rustport(target, SetupScope::Global, &tmp, None);
            assert!(st.mcp_installed, "expected native MCP detected for {}", target.as_str());
        }

        let refreshed = run_setup_refresh_in_scope(
            SetupScope::Global,
            SetupComponents {
                mcp: true,
                plugin: false,
            },
            true,
            Some(&tmp.join("cfg")),
            Some(&tmp),
        )
        .unwrap();
        for agent in ["claude", "codex", "cursor", "opencode"] {
            assert!(
                refreshed
                    .iter()
                    .any(|i| i.agent == agent && i.kind == "mcp" && i.action == "native_mcp_ok"),
                "expected native_mcp_ok for {agent}"
            );
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn native_mcp_and_external_plugin_ignore_symlinks() {
        let tmp = unique_temp_dir("native_symlink_guard");
        let outside = tmp.join("outside.json");
        fs::write(
            &outside,
            "{\"mcpServers\": {\"rustport\": {\"command\": \"rustport\"}}}",
        )
        .unwrap();
        fs::create_dir_all(tmp.join(".cursor")).unwrap();
        std::os::unix::fs::symlink(&outside, tmp.join(".cursor/mcp.json")).unwrap();

        let st = detect_existing_rustport(AgentTarget::Cursor, SetupScope::Global, &tmp, None);
        assert!(!st.mcp_installed);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn setup_all_skipped_creates_zero_directories_or_files() {
        let tmp = unique_temp_dir("setup_all_skipped_zero_touch");
        let cfg_dir = tmp.join("never_created_cfg");
        let home = tmp.join("home");
        fs::create_dir_all(home.join(".gemini/config/plugins/rustport")).unwrap();
        fs::write(
            home.join(".gemini/config/plugins/rustport/plugin.json"),
            r#"{"name": "rustport", "version": "0.3.2"}"#,
        )
        .unwrap();
        fs::write(
            home.join(".gemini/config/plugins/rustport/mcp_config.json"),
            r#"{"mcpServers": {"rustport": {"command": "rustport", "args": ["mcp"]}}}"#,
        )
        .unwrap();

        for mode in [SkillInstallMode::Copy, SkillInstallMode::Symlink] {
            let report = run_setup_with_mode(
                &[AgentTarget::Antigravity],
                SetupScope::Global,
                SetupComponents {
                    mcp: true,
                    plugin: true,
                },
                mode,
                false,
                false,
                Some(&cfg_dir),
                Some(&home),
            )
            .unwrap();
            assert!(!cfg_dir.exists(), "config_dir must not be created when all MCP targets are already_configured");
            assert!(
                !home.join(CANONICAL_SKILL_REL_DIR).exists(),
                "canonical skill store must not be created when all plugin targets are already_installed"
            );
            assert!(
                !report.items.iter().any(|i| i.agent == "canonical"),
                "canonical item must not be emitted when no plugin writes occur"
            );
            assert!(report
                .items
                .iter()
                .any(|i| i.agent == "antigravity" && i.kind == "mcp" && i.action == "already_configured"));
            assert!(report
                .items
                .iter()
                .any(|i| i.agent == "antigravity" && i.kind == "plugin" && i.action == "already_installed"));
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn project_antigravity_and_generic_canonical_overlap_is_clean() {
        let tmp_copy = unique_temp_dir("proj_ag_generic_copy");
        let cfg_copy = tmp_copy.join(".rustport");
        let report_copy = run_setup_with_mode(
            &[AgentTarget::Antigravity, AgentTarget::Generic],
            SetupScope::Project,
            SetupComponents {
                mcp: false,
                plugin: true,
            },
            SkillInstallMode::Copy,
            false,
            false,
            Some(&cfg_copy),
            Some(&tmp_copy),
        )
        .unwrap();
        assert_eq!(report_copy.items.len(), 2);
        assert!(report_copy.items.iter().all(|i| i.action == "written"));
        let _ = fs::remove_dir_all(&tmp_copy);

        let tmp_sym = unique_temp_dir("proj_ag_only_symlink");
        let cfg_sym = tmp_sym.join(".rustport");
        let report_sym = run_setup_with_mode(
            &[AgentTarget::Antigravity],
            SetupScope::Project,
            SetupComponents {
                mcp: false,
                plugin: true,
            },
            SkillInstallMode::Symlink,
            false,
            false,
            Some(&cfg_sym),
            Some(&tmp_sym),
        )
        .unwrap();
        assert_eq!(report_sym.items.len(), 1);
        assert_eq!(report_sym.items[0].agent, "antigravity");
        assert_eq!(report_sym.items[0].action, "written");
        let _ = fs::remove_dir_all(&tmp_sym);
    }

    #[test]
    fn setup_recognizes_extra_skill_rel_dir_as_already_installed() {
        let tmp = unique_temp_dir("setup_extra_skill_dir");
        let cfg = tmp.join("cfg");
        let extra = tmp.join(".gemini/antigravity/skills/rustport");
        fs::create_dir_all(&extra).unwrap();
        fs::write(extra.join("SKILL.md"), "# rustport skill\n").unwrap();

        let report = run_setup_with_mode(
            &[AgentTarget::Antigravity],
            SetupScope::Global,
            SetupComponents {
                mcp: false,
                plugin: true,
            },
            SkillInstallMode::Copy,
            false,
            false,
            Some(&cfg),
            Some(&tmp),
        )
        .unwrap();
        assert_eq!(report.items.len(), 1);
        assert_eq!(report.items[0].action, "already_installed");
        assert!(!tmp.join(".gemini/config/skills/rustport/SKILL.md").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn config_mentions_rustport_handles_disabled_comments_quotes_and_paths() {
        let json_p = Path::new("mcp_config.json");
        assert!(config_mentions_rustport(
            json_p,
            r#"{"mcpServers": {"rustport": {"command": "rustport", "args": ["mcp"]}}}"#
        ));
        assert!(config_mentions_rustport(
            json_p,
            r#"{"mcpServers": {"my-port": {"command": "C:\\Users\\a\\.cargo\\bin\\rustport.exe"}}}"#
        ));
        assert!(!config_mentions_rustport(
            json_p,
            r#"{"mcpServers": {"rustport": {"command": "rustport", "disabled": true}}}"#
        ));
        assert!(!config_mentions_rustport(
            json_p,
            r#"{"disabledMcpServers": ["rustport"]}"#
        ));

        let toml_p = Path::new("config.toml");
        assert!(config_mentions_rustport(
            toml_p,
            "[mcp_servers.\"rustport\"]\ncommand=\"/usr/local/bin/rustport\"\n"
        ));
        assert!(!config_mentions_rustport(
            toml_p,
            "# [mcp_servers.rustport]\n# command = \"rustport\"\n"
        ));
        assert!(!config_mentions_rustport(
            toml_p,
            "[mcp_servers.rustport]\nenabled = false\ncommand = \"rustport\"\n"
        ));

        let yaml_p = Path::new("config.yaml");
        assert!(config_mentions_rustport(
            yaml_p,
            "mcp_servers:\n  \"rustport\":\n    command: /usr/local/bin/rustport # mcp\n    enabled: true\n"
        ));
        assert!(!config_mentions_rustport(
            yaml_p,
            "mcp_servers:\n  rustport:\n    enabled: false\n"
        ));
        assert!(!config_mentions_rustport(yaml_p, "rustport: false\n"));
    }

    #[cfg(unix)]
    #[test]
    fn readonly_detection_rejects_symlinked_parent_dir_and_validates_skill_symlinks() {
        use std::os::unix::fs::symlink;
        let tmp = unique_temp_dir("symlink_parent_readonly");
        let outside = tmp.join("outside");
        let home = tmp.join("home");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(
            outside.join("mcp.json"),
            r#"{"mcpServers": {"rustport": {"command": "rustport"}}}"#,
        )
        .unwrap();
        symlink(&outside, home.join(".cursor")).unwrap();
        assert!(find_existing_native_mcp(AgentTarget::Cursor, SetupScope::Global, &home).is_none());

        let canonical = home.join(CANONICAL_SKILL_REL_DIR);
        fs::create_dir_all(&canonical).unwrap();
        fs::write(canonical.join("SKILL.md"), "# rustport\n").unwrap();
        fs::create_dir_all(home.join(".claude/skills")).unwrap();
        symlink(
            canonical_relative_target(".claude/skills/rustport"),
            home.join(".claude/skills/rustport"),
        )
        .unwrap();
        assert!(find_existing_skill_file(AgentTarget::Claude, SetupScope::Global, &home).is_some());

        fs::write(outside.join("SKILL.md"), "# evil\n").unwrap();
        fs::create_dir_all(home.join(".codex/skills")).unwrap();
        symlink(&outside, home.join(".codex/skills/rustport")).unwrap();
        assert!(find_existing_skill_file(AgentTarget::Codex, SetupScope::Global, &home).is_none());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn pass2_utf8_boundary_and_disabled_order_edge_cases() {
        // 1. Multi-byte UTF-8 char straddling byte 4096 in .md must never panic.
        let mut md = "a".repeat(4095);
        md.push('—'); // 3-byte UTF-8 em-dash crossing byte 4096
        md.push_str(" rustport");
        let _ = config_mentions_rustport(Path::new("SKILL.md"), &md);

        // 2. TOML: `command = "rustport"` BEFORE `enabled = false` must return false.
        assert!(!config_mentions_rustport(
            Path::new("config.toml"),
            "[mcp_servers.rustport]\ncommand = \"rustport\"\nenabled = false\n"
        ));
        assert!(!config_mentions_rustport(
            Path::new("config.toml"),
            "[mcp_servers.custom]\ncommand = \"rustport\"\ndisabled = true\n"
        ));

        // 3. YAML: `command: rustport` BEFORE `enabled: false` must return false,
        //    and a subsequent enabled sibling block must still return true.
        assert!(!config_mentions_rustport(
            Path::new("config.yaml"),
            "mcp_servers:\n  rustport:\n    command: rustport\n    enabled: false\n"
        ));
        assert!(config_mentions_rustport(
            Path::new("config.yaml"),
            "mcp_servers:\n  rustport:\n    enabled: false\n  custom:\n    command: rustport\n    enabled: true\n"
        ));

        // 4. JSON: root-level unrelated `enabled: false` must not hide `mcpServers.rustport`,
        //    and JSONC comments must be stripped cleanly.
        assert!(config_mentions_rustport(
            Path::new("settings.json"),
            r#"{"enabled": false, "mcpServers": {"rustport": {"command": "rustport"}}}"#
        ));
        assert!(config_mentions_rustport(
            Path::new("settings.jsonc"),
            "// comment\n{\n  /* block */\n  \"mcpServers\": { \"rustport\": { \"command\": \"rustport\" } }\n}"
        ));

        // 5. YAML: sibling mapping or sequence item with `enabled: false` must NOT bleed
        //    onto a preceding enabled `rustport` entry, while nested `args:`/`env:` inside
        //    a disabled entry must NOT prematurely flush it.
        assert!(config_mentions_rustport(
            Path::new("config.yaml"),
            "mcp_servers:\n  custom_a:\n    command: rustport\n  custom_b:\n    enabled: false\n"
        ));
        assert!(config_mentions_rustport(
            Path::new("config.yaml"),
            "mcp_servers:\n  - name: rustport\n    command: rustport\n  - name: other\n    enabled: false\n"
        ));
        assert!(!config_mentions_rustport(
            Path::new("config.yaml"),
            "mcp_servers:\n  rustport:\n    command: rustport\n    args:\n      - mcp\n    env:\n      RUST_LOG: info\n    enabled: false\n"
        ));
        assert!(config_mentions_rustport(
            Path::new("config.yaml"),
            "mcp_servers:\n  custom_a:\n    env:\n      FOO: bar\n    command: rustport\n  custom_b:\n    enabled: false\n"
        ));
        assert!(!config_mentions_rustport(
            Path::new("config.yaml"),
            "disabled_mcp_servers:\n  rustport:\n    command: rustport\n"
        ));
    }


    #[test]
    fn external_plugin_version_detection_matrix() {
        let tmp = unique_temp_dir("ext_ver_matrix");
        let p_outdated = tmp.join("outdated/plugin.json");
        let p_current = tmp.join("current/plugin.json");
        let p_newer = tmp.join("newer/plugin.json");
        let p_malformed = tmp.join("malformed/plugin.json");
        let p_mismatch = tmp.join("mismatch/plugin.json");
        for p in [&p_outdated, &p_current, &p_newer, &p_malformed, &p_mismatch] {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
        }
        fs::write(&p_outdated, r#"{"name": "rustport", "version": "0.1.0"}"#).unwrap();
        fs::write(
            &p_current,
            format!(r#"{{"name": "rustport", "version": "{}"}}"#, env!("CARGO_PKG_VERSION")),
        )
        .unwrap();
        fs::write(&p_newer, r#"{"name": "rustport", "version": "9.9.9"}"#).unwrap();
        fs::write(&p_malformed, "{not valid json").unwrap();
        fs::write(&p_mismatch, r#"{"name": "other-plugin", "version": "0.1.0"}"#).unwrap();

        assert_eq!(inspect_external_plugin_version(&p_outdated), ("external_outdated", None));
        assert_eq!(inspect_external_plugin_version(&p_current), ("external_plugin", None));
        assert_eq!(inspect_external_plugin_version(&p_newer), ("external_plugin", None));
        assert_eq!(
            inspect_external_plugin_version(&p_malformed),
            ("external_plugin", Some("malformed_manifest"))
        );
        assert_eq!(
            inspect_external_plugin_version(&p_mismatch),
            ("external_plugin", Some("identity_mismatch"))
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn strip_windows_verbatim_drive_prefix_handles_drive_unc_and_device() {
        let drv = strip_windows_verbatim_drive_prefix(Path::new(r"\\?\C:\Users\test\rustport"));
        assert!(drv.is_some());
        assert!(drv.unwrap().contains("users/test/rustport") || drv_check());
        assert!(strip_windows_verbatim_drive_prefix(Path::new(r"\\?\UNC\server\share")).is_none());
        assert!(strip_windows_verbatim_drive_prefix(Path::new(r"\\.\pipe\rustport")).is_none());
        assert!(strip_windows_verbatim_drive_prefix(Path::new(r"\\server\share\rustport")).is_none());
        assert!(strip_windows_verbatim_drive_prefix(Path::new("//server/share/rustport")).is_none());
    }

    fn drv_check() -> bool {
        !cfg!(windows)
    }

    #[test]
    fn opt_in_local_plugin_refresh_updates_unmanaged_bundle_and_keeps_mcp_readonly() {
        let tmp = unique_temp_dir("optin_local_refresh");
        let bundle = tmp.join(".gemini/config/plugins/rustport");
        fs::create_dir_all(bundle.join("skills/rustport")).unwrap();
        fs::create_dir_all(bundle.join("commands")).unwrap();
        fs::write(bundle.join("plugin.json"), r#"{"name": "rustport", "version": "0.3.1"}"#).unwrap();
        fs::write(bundle.join("skills/rustport/SKILL.md"), "# old skill\n").unwrap();
        fs::write(bundle.join("AGENTS.md"), "# old agents\n").unwrap();
        fs::write(bundle.join("commands/update.toml"), "# old cmd\n").unwrap();
        let orig_mcp = r#"{"mcpServers": {"rustport": {"command": "rustport", "args": ["mcp"]}}}"#;
        fs::write(bundle.join("mcp_config.json"), orig_mcp).unwrap();

        let cfg = tmp.join("cfg");

        // 1) Dry-run with --update-local-plugins plans would_update without writing.
        let dry = run_setup_refresh_in_scope_with_options(
            SetupScope::Global,
            SetupComponents::default(),
            true,
            true,
            Some(&cfg),
            Some(&tmp),
        )
        .unwrap();
        assert!(dry.iter().any(|i| i.agent == "antigravity" && i.kind == "plugin" && i.action == "would_update" && i.blocked_reason.is_none()));
        assert!(fs::read_to_string(bundle.join("plugin.json")).unwrap().contains("0.3.1"));

        // 2) Live run updates plugin.json, SKILL.md, present AGENTS.md & commands/update.toml;
        //    does NOT create absent README.md or commands/update.md; never touches mcp_config.json.
        let live = run_setup_refresh_in_scope_with_options(
            SetupScope::Global,
            SetupComponents::default(),
            false,
            true,
            Some(&cfg),
            Some(&tmp),
        )
        .unwrap();
        assert!(live.iter().any(|i| i.agent == "antigravity" && i.kind == "plugin" && i.action == "updated" && i.blocked_reason.is_none()));
        assert_eq!(fs::read_to_string(bundle.join("plugin.json")).unwrap(), PLUGIN_JSON_CONTENT);
        assert_eq!(fs::read_to_string(bundle.join("skills/rustport/SKILL.md")).unwrap(), SKILL_MD_CONTENT);
        assert_eq!(fs::read_to_string(bundle.join("AGENTS.md")).unwrap(), AGENTS_MD_CONTENT);
        assert_eq!(fs::read_to_string(bundle.join("commands/update.toml")).unwrap(), COMMAND_UPDATE_TOML_CONTENT);
        assert!(!bundle.join("README.md").exists());
        assert!(!bundle.join("commands/update.md").exists());
        assert_eq!(fs::read_to_string(bundle.join("mcp_config.json")).unwrap(), orig_mcp);

        // 3) Re-run now reports external_plugin (up to date).
        let second = run_setup_refresh_in_scope_with_options(
            SetupScope::Global,
            SetupComponents::default(),
            false,
            true,
            Some(&cfg),
            Some(&tmp),
        )
        .unwrap();
        assert!(second.iter().any(|i| i.agent == "antigravity" && i.kind == "plugin" && i.action == "external_plugin"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn opt_in_local_plugin_refresh_blocks_marketplace_remote_sync_git_and_malformed_cfg() {
        // Case A: marketplace_managed via config.json installedFrom
        let tmp_mkt = unique_temp_dir("block_marketplace");
        let bundle_mkt = tmp_mkt.join(".gemini/config/plugins/rustport");
        fs::create_dir_all(&bundle_mkt).unwrap();
        let old_manifest = r#"{"name": "rustport", "version": "0.3.1"}"#;
        fs::write(bundle_mkt.join("plugin.json"), old_manifest).unwrap();
        fs::write(
            tmp_mkt.join(".gemini/config/config.json"),
            r#"{"plugins": {"rustport": {"installedFrom": "https://marketplace.example/rustport"}}}"#,
        )
        .unwrap();
        let res_mkt = run_setup_refresh_in_scope_with_options(
            SetupScope::Global,
            SetupComponents { mcp: false, plugin: true },
            false,
            true,
            Some(&tmp_mkt.join("cfg")),
            Some(&tmp_mkt),
        )
        .unwrap();
        assert!(res_mkt.iter().any(|i| i.action == "external_outdated" && i.blocked_reason == Some("marketplace_managed")));
        assert_eq!(fs::read_to_string(bundle_mkt.join("plugin.json")).unwrap(), old_manifest);
        let _ = fs::remove_dir_all(&tmp_mkt);

        // Case B: remote_sync_managed via remote_plugin_sync_state.json
        let tmp_sync = unique_temp_dir("block_remote_sync");
        let bundle_sync = tmp_sync.join(".gemini/config/plugins/rustport");
        fs::create_dir_all(&bundle_sync).unwrap();
        fs::write(bundle_sync.join("plugin.json"), old_manifest).unwrap();
        fs::write(
            tmp_sync.join(".gemini/config/remote_plugin_sync_state.json"),
            r#"{"plugins": {"rustport": {"syncedAt": "2026-12-26T00:00:00Z"}}}"#,
        )
        .unwrap();
        let res_sync = run_setup_refresh_in_scope_with_options(
            SetupScope::Global,
            SetupComponents { mcp: false, plugin: true },
            false,
            true,
            Some(&tmp_sync.join("cfg")),
            Some(&tmp_sync),
        )
        .unwrap();
        assert!(res_sync.iter().any(|i| i.action == "external_outdated" && i.blocked_reason == Some("remote_sync_managed")));
        assert_eq!(fs::read_to_string(bundle_sync.join("plugin.json")).unwrap(), old_manifest);
        let _ = fs::remove_dir_all(&tmp_sync);

        // Case C: git_checkout via .git directory inside bundle
        let tmp_git = unique_temp_dir("block_git");
        let bundle_git = tmp_git.join(".gemini/config/plugins/rustport");
        fs::create_dir_all(bundle_git.join(".git")).unwrap();
        fs::write(bundle_git.join("plugin.json"), old_manifest).unwrap();
        let res_git = run_setup_refresh_in_scope_with_options(
            SetupScope::Global,
            SetupComponents { mcp: false, plugin: true },
            false,
            true,
            Some(&tmp_git.join("cfg")),
            Some(&tmp_git),
        )
        .unwrap();
        assert!(res_git.iter().any(|i| i.action == "external_outdated" && i.blocked_reason == Some("git_checkout")));
        assert_eq!(fs::read_to_string(bundle_git.join("plugin.json")).unwrap(), old_manifest);
        let _ = fs::remove_dir_all(&tmp_git);

        // Case D: malformed config.json fails closed
        let tmp_bad = unique_temp_dir("block_malformed_cfg");
        let bundle_bad = tmp_bad.join(".gemini/config/plugins/rustport");
        fs::create_dir_all(&bundle_bad).unwrap();
        fs::write(bundle_bad.join("plugin.json"), old_manifest).unwrap();
        fs::write(tmp_bad.join(".gemini/config/config.json"), "{corrupted").unwrap();
        let res_bad = run_setup_refresh_in_scope_with_options(
            SetupScope::Global,
            SetupComponents { mcp: false, plugin: true },
            false,
            true,
            Some(&tmp_bad.join("cfg")),
            Some(&tmp_bad),
        )
        .unwrap();
        assert!(res_bad.iter().any(|i| i.action == "external_outdated" && i.blocked_reason == Some("malformed_manifest")));
        assert_eq!(fs::read_to_string(bundle_bad.join("plugin.json")).unwrap(), old_manifest);
        let _ = fs::remove_dir_all(&tmp_bad);
    }

#[cfg(unix)]
    #[test]
    fn local_plugin_refresh_blocks_symlinked_bundle_dir_and_detects_lock_errors() {
        let dir = std::env::temp_dir().join(format!("rustport_setup_symlink_gate_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let outside = dir.join("outside_bundle");
        fs::create_dir_all(&outside).unwrap();
        fs::write(
            outside.join("plugin.json"),
            r#"{"name":"rustport","version":"0.1.0"}"#,
        )
        .unwrap();
        let plugins_dir = dir.join(".gemini/config/plugins");
        fs::create_dir_all(&plugins_dir).unwrap();
        let linked = plugins_dir.join("rustport");
        std::os::unix::fs::symlink(&outside, &linked).unwrap();
        assert_eq!(
            check_local_plugin_refresh_gates(&dir, &linked),
            Err("symlink_or_reparse_point")
        );
        let lock_err = SafetyError::runtime("The process cannot access the file because it is being used by another process (os error 32)");
        assert!(is_file_lock_error(&lock_err));
        let _ = fs::remove_dir_all(&dir);
    }
}
