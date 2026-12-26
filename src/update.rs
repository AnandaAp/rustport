//! Std-only version check and SemVer comparator for `rustport update`.
//!
//! Preserves rustport's zero-dependency and zero-shell-out invariants:
//! `std::process::Command` is strictly isolated to this module (enforced by CI /
//! `sync_check.py`) and is only invoked on interactive human TTYs after
//! explicit user confirmation — never via a shell (`sh -c`/`cmd /C`), never in
//! `--json`/`--no-prompt`/non-TTY modes, and never from the MCP server (which
//! remains strictly offline/read-only).

use std::cmp::Ordering;
use std::env;
use std::fs;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::json;
use crate::safety::{self, SafetyError};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = env!("CARGO_PKG_REPOSITORY");
pub const RELEASES_PAGE_URL: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases");
/// Hard cap for `--release-json` input (file, stdin, or MCP argument).
pub const MAX_RELEASE_JSON_BYTES: u64 = 1024 * 1024;
/// Hard cap for live HTTPS release metadata fetched via `curl` (256 KiB).
pub const MAX_LIVE_FETCH_BYTES: usize = 262_144;
/// Hard cap for post-upgrade `rustport setup --refresh` output capture (64 KiB).
pub const MAX_REFRESH_OUTPUT_BYTES: usize = 65_536;

/// Derive the GitHub Releases API latest endpoint from `CARGO_PKG_REPOSITORY`.
pub fn releases_api_url() -> String {
    if let Some(slug) = REPO_URL.strip_prefix("https://github.com/") {
        format!("https://api.github.com/repos/{slug}/releases/latest")
    } else {
        format!("{REPO_URL}/releases/latest")
    }
}

/// Derive the crates.io metadata API endpoint for this package.
pub fn crates_io_api_url() -> String {
    let pkg = env!("CARGO_PKG_NAME");
    format!("https://crates.io/api/v1/crates/{pkg}")
}

/// One-line shell pipeline for live checking with `curl`.
pub fn check_command() -> String {
    format!(
        "curl --proto '=https' --tlsv1.2 -fsSL {} | rustport update --release-json - --json",
        releases_api_url()
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreIdent {
    Numeric(u64),
    AlphaNum(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (PreIdent::Numeric(a), PreIdent::Numeric(b)) => a.cmp(b),
            (PreIdent::Numeric(_), PreIdent::AlphaNum(_)) => Ordering::Less,
            (PreIdent::AlphaNum(_), PreIdent::Numeric(_)) => Ordering::Greater,
            (PreIdent::AlphaNum(a), PreIdent::AlphaNum(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Strict SemVer 2.0.0 version (optional leading `v` stripped on parse).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    prerelease: Vec<PreIdent>,
    raw: String,
}

impl SemVer {
    pub fn parse(input: &str) -> Result<Self, SafetyError> {
        if input.chars().any(|c| c.is_control()) {
            return Err(SafetyError::new("invalid version: control characters are not allowed"));
        }
        let trimmed = input.trim();
        let stripped = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        if stripped.is_empty()
            || stripped.len() > 128
            || stripped.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err(SafetyError::new(format!(
                "invalid version '{}': must be a non-empty SemVer string <= 128 chars",
                trimmed.chars().take(64).collect::<String>()
            )));
        }
        // Strip optional +build metadata (ignored for precedence per SemVer 2.0.0).
        let (without_build, _build) = match stripped.split_once('+') {
            Some((before, build)) => {
                if build.is_empty()
                    || !build
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
                {
                    return Err(SafetyError::new(format!(
                        "invalid SemVer build metadata in '{stripped}'"
                    )));
                }
                (before, Some(build))
            }
            None => (stripped, None),
        };
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (without_build, None),
        };
        let mut core_parts = core.split('.');
        let major = parse_core_num(core_parts.next(), stripped)?;
        let minor = parse_core_num(core_parts.next(), stripped)?;
        let patch = parse_core_num(core_parts.next(), stripped)?;
        if core_parts.next().is_some() {
            return Err(SafetyError::new(format!(
                "invalid SemVer '{stripped}': expected MAJOR.MINOR.PATCH"
            )));
        }
        let mut prerelease = Vec::new();
        if let Some(pre) = pre_str {
            if pre.is_empty() {
                return Err(SafetyError::new(format!(
                    "invalid SemVer '{stripped}': empty prerelease identifier"
                )));
            }
            for seg in pre.split('.') {
                if seg.is_empty()
                    || !seg
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-')
                {
                    return Err(SafetyError::new(format!(
                        "invalid SemVer prerelease segment in '{stripped}'"
                    )));
                }
                if seg.chars().all(|c| c.is_ascii_digit()) {
                    if seg.len() > 1 && seg.starts_with('0') {
                        return Err(SafetyError::new(format!(
                            "invalid SemVer numeric prerelease with leading zero in '{stripped}'"
                        )));
                    }
                    let n = seg.parse::<u64>().map_err(|_| {
                        SafetyError::new(format!(
                            "SemVer prerelease number overflow in '{stripped}'"
                        ))
                    })?;
                    prerelease.push(PreIdent::Numeric(n));
                } else {
                    prerelease.push(PreIdent::AlphaNum(seg.to_string()));
                }
            }
        }
        Ok(SemVer {
            major,
            minor,
            patch,
            prerelease,
            raw: stripped.to_string(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.raw
    }
}

fn parse_core_num(part: Option<&str>, full: &str) -> Result<u64, SafetyError> {
    let Some(s) = part else {
        return Err(SafetyError::new(format!(
            "invalid SemVer '{full}': expected MAJOR.MINOR.PATCH"
        )));
    };
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit()) {
        return Err(SafetyError::new(format!(
            "invalid SemVer '{full}': core version numbers must be digits"
        )));
    }
    if s.len() > 1 && s.starts_with('0') {
        return Err(SafetyError::new(format!(
            "invalid SemVer '{full}': leading zeros are not allowed"
        )));
    }
    s.parse::<u64>()
        .map_err(|_| SafetyError::new(format!("SemVer number overflow in '{full}'")))
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.prerelease.cmp(&other.prerelease),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateStatus {
    UpToDate,
    UpdateAvailable,
    AheadOfLatest,
    CheckRequired,
}

impl UpdateStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            UpdateStatus::UpToDate => "up_to_date",
            UpdateStatus::UpdateAvailable => "update_available",
            UpdateStatus::AheadOfLatest => "ahead_of_latest",
            UpdateStatus::CheckRequired => "check_required",
        }
    }
}

#[derive(Debug, Clone)]
pub struct UpdateReport {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub status: UpdateStatus,
    pub update_available: bool,
    pub release_url: String,
    pub releases_api_url: String,
    pub crates_io_api_url: String,
    pub check_command: String,
    pub upgrade_commands: Vec<String>,
}

/// Extract `(latest_version, optional_safe_release_url)` from a GitHub Releases
/// API JSON payload (`tag_name`, `html_url`) or a crates.io API payload
/// (`crate.max_stable_version` / `crate.max_version`).
pub fn extract_latest_from_release_json(
    text: &str,
) -> Result<(String, Option<String>), SafetyError> {
    if text.len() as u64 > MAX_RELEASE_JSON_BYTES {
        return Err(SafetyError::new(
            "safety block: release JSON input exceeds 1 MiB limit",
        ));
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let val = json::parse(text).map_err(|e| SafetyError::new(format!("invalid release JSON: {e}")))?;
    // GitHub Releases API shape: {"tag_name": "v0.2.2", "html_url": "..."}
    if let Some(tag) = val.get("tag_name").and_then(|v| v.as_str()) {
        if val.get("draft").and_then(|v| v.as_bool()) == Some(true) {
            return Err(SafetyError::new(
                "release JSON represents a draft release; refusing to treat draft as latest",
            ));
        }
        let ver = SemVer::parse(tag)?;
        let safe_url = val
            .get("html_url")
            .and_then(|v| v.as_str())
            .filter(|u| is_safe_release_url(u))
            .map(|u| u.to_string());
        return Ok((ver.as_str().to_string(), safe_url));
    }
    // crates.io API shape: {"crate": {"max_stable_version": "0.2.2", "max_version": "0.2.2"}}
    if let Some(crate_obj) = val.get("crate") {
        let raw = crate_obj
            .get("max_stable_version")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| crate_obj.get("max_version").and_then(|v| v.as_str()));
        if let Some(v) = raw {
            let ver = SemVer::parse(v)?;
            return Ok((
                ver.as_str().to_string(),
                Some(format!("{RELEASES_PAGE_URL}/tag/v{}", ver.as_str())),
            ));
        }
    }
    Err(SafetyError::new(
        "release JSON must contain GitHub 'tag_name' or crates.io 'crate.max_stable_version'",
    ))
}

fn is_safe_release_url(url: &str) -> bool {
    let prefix = format!("{RELEASES_PAGE_URL}/tag/");
    let Some(tag) = url.strip_prefix(&prefix) else {
        return false;
    };
    !tag.is_empty()
        && tag.len() <= 128
        && !tag.contains("..")
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Safely read a `--release-json <FILE>` without following symlinks.
pub fn read_release_json_file(path: &Path) -> Result<String, SafetyError> {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty()
        || raw.len() > 4096
        || raw.chars().any(|c| c.is_control())
        || raw.split(['/', '\\']).any(|seg| seg == "..")
    {
        return Err(SafetyError::new(
            "safety block: --release-json path must be non-empty, <=4096 chars, and free of '..' traversal or control characters",
        ));
    }
    if raw.starts_with("\\\\") || raw.starts_with("//") {
        return Err(SafetyError::new(
            "safety block: refusing UNC or device path for --release-json",
        ));
    }
    let lowered = raw.replace('\\', "/").to_ascii_lowercase();
    let blocked_prefixes = [
        "/etc/", "/proc/", "/sys/", "/root/", "/dev/", "/boot/", "/sbin/", "/bin/", "/usr/",
        "/lib/", "/lib64/", "/run/", "/system/", "/library/", "/private/etc/",
    ];
    if blocked_prefixes.iter().any(|p| lowered.starts_with(p))
        || lowered.contains(":/windows/")
        || lowered.contains(":/program files")
        || lowered.contains(":/programdata/")
    {
        return Err(SafetyError::new(
            "safety block: refusing to read --release-json from a protected system directory",
        ));
    }
    let meta = fs::symlink_metadata(path).map_err(|e| {
        SafetyError::runtime(format!(
            "cannot inspect release JSON file '{}': {e}",
            path.display()
        ))
    })?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(SafetyError::new(
            "safety block: --release-json file must be a regular file, not a symlink",
        ));
    }
    if meta.len() > MAX_RELEASE_JSON_BYTES {
        return Err(SafetyError::new(
            "safety block: --release-json file exceeds 1 MiB limit",
        ));
    }
    let mut file = safety::open_file_nofollow(path)?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(&mut file, MAX_RELEASE_JSON_BYTES + 1),
        &mut bytes,
    )
    .map_err(|e| SafetyError::runtime(format!("cannot read release JSON file: {e}")))?;
    if bytes.len() as u64 > MAX_RELEASE_JSON_BYTES {
        return Err(SafetyError::new(
            "safety block: --release-json file exceeds 1 MiB limit",
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| SafetyError::new("safety block: --release-json file must be valid UTF-8"))
}

/// Build an `UpdateReport` comparing `CURRENT_VERSION` against an optional
/// latest version string (and optional verified release URL).
pub fn build_update_report(
    latest_version: Option<&str>,
    release_url: Option<String>,
) -> Result<UpdateReport, SafetyError> {
    let current = SemVer::parse(CURRENT_VERSION)?;
    let upgrade_commands = vec![
        "cargo install rustport --locked".to_string(),
        format!("Download prebuilt binaries from {RELEASES_PAGE_URL}"),
    ];
    let api_url = releases_api_url();
    let crates_url = crates_io_api_url();
    let check_cmd = check_command();
    let Some(raw_latest) = latest_version else {
        return Ok(UpdateReport {
            current_version: current.as_str().to_string(),
            latest_version: None,
            status: UpdateStatus::CheckRequired,
            update_available: false,
            release_url: RELEASES_PAGE_URL.to_string(),
            releases_api_url: api_url,
            crates_io_api_url: crates_url,
            check_command: check_cmd,
            upgrade_commands,
        });
    };
    let latest = SemVer::parse(raw_latest)?;
    let status = match current.cmp(&latest) {
        Ordering::Less => UpdateStatus::UpdateAvailable,
        Ordering::Equal => UpdateStatus::UpToDate,
        Ordering::Greater => UpdateStatus::AheadOfLatest,
    };
    let resolved_url = release_url
        .filter(|u| is_safe_release_url(u))
        .unwrap_or_else(|| format!("{RELEASES_PAGE_URL}/tag/v{}", latest.as_str()));
    Ok(UpdateReport {
        current_version: current.as_str().to_string(),
        latest_version: Some(latest.as_str().to_string()),
        status,
        update_available: status == UpdateStatus::UpdateAvailable,
        release_url: resolved_url,
        releases_api_url: api_url,
        crates_io_api_url: crates_url,
        check_command: check_cmd,
        upgrade_commands,
    })
}

impl UpdateReport {
    pub fn to_json(&self) -> String {
        let latest_json = match &self.latest_version {
            Some(v) => json::escape(v),
            None => "null".to_string(),
        };
        format!(
            concat!(
                "{{\n",
                "  \"schema_version\": 1,\n",
                "  \"tool\": \"rustport\",\n",
                "  \"current_version\": {},\n",
                "  \"latest_version\": {},\n",
                "  \"status\": {},\n",
                "  \"update_available\": {},\n",
                "  \"release_url\": {},\n",
                "  \"releases_api_url\": {},\n",
                "  \"crates_io_api_url\": {},\n",
                "  \"check_command\": {},\n",
                "  \"upgrade_commands\": {}\n",
                "}}\n"
            ),
            json::escape(&self.current_version),
            latest_json,
            json::escape(self.status.as_str()),
            self.update_available,
            json::escape(&self.release_url),
            json::escape(&self.releases_api_url),
            json::escape(&self.crates_io_api_url),
            json::escape(&self.check_command),
            json::string_array(&self.upgrade_commands),
        )
    }

    pub fn to_human(&self) -> String {
        let mut out = String::new();
        match (&self.status, &self.latest_version) {
            (UpdateStatus::UpdateAvailable, Some(latest)) => {
                out.push_str(&format!(
                    "rustport update -> update available: v{} -> v{}\n",
                    self.current_version, latest
                ));
                out.push_str(&format!("  release: {}\n", self.release_url));
                out.push_str("  upgrade:\n");
                for cmd in &self.upgrade_commands {
                    out.push_str(&format!("    - {cmd}\n"));
                }
            }
            (UpdateStatus::UpToDate, Some(latest)) => {
                out.push_str(&format!(
                    "rustport update -> up to date (v{} == latest v{})\n",
                    self.current_version, latest
                ));
                out.push_str(&format!("  release: {}\n", self.release_url));
            }
            (UpdateStatus::AheadOfLatest, Some(latest)) => {
                out.push_str(&format!(
                    "rustport update -> local version v{} is ahead of latest release v{}\n",
                    self.current_version, latest
                ));
            }
            _ => {
                out.push_str(&format!(
                    "rustport update -> installed version: v{} (offline std-only binary)\n",
                    self.current_version
                ));
                out.push_str(&format!("  github api: {}\n", self.releases_api_url));
                out.push_str(&format!("  crates.io:  {}\n", self.crates_io_api_url));
                out.push_str(&format!("  check live: {}\n", self.check_command));
                out.push_str("  upgrade:\n");
                for cmd in &self.upgrade_commands {
                    out.push_str(&format!("    - {cmd}\n"));
                }
            }
        }
        out
    }

    /// Compact pre-confirmation header printed before prompting on an interactive TTY.
    pub fn to_human_header(&self) -> String {
        match &self.latest_version {
            Some(latest) => format!(
                "rustport update -> update available: v{} -> v{}\n  release: {}\n",
                self.current_version, latest, self.release_url
            ),
            None => self.to_human(),
        }
    }

    /// Ready-to-run upgrade steps printed after the user confirms updating on a TTY.
    /// Preserves rustport's zero-subprocess (`std`-only) safety invariant.
    pub fn format_upgrade_instructions(&self) -> String {
        let mut out = String::new();
        out.push_str("Confirmed. Run one of these commands in your shell to upgrade:\n");
        out.push_str("  - cargo install rustport --locked --force\n");
        out.push_str(&format!(
            "  - Download prebuilt binary + SHA256SUMS.txt from {}\n",
            self.release_url
        ));
        out.push_str("  - Refresh local plugin files if installed (`rustport setup --refresh`)\n");
        out.push_str("  - Verify installed version with: rustport --version\n");
        out.push_str(
            "  (rustport is std-only and never spawns subprocesses without explicit user confirmation.)\n",
        );
        out
    }
}

const MAX_UPDATE_PROMPT_BYTES: usize = 1024;
const MAX_UPDATE_ECHO_CHARS: usize = 64;

pub fn sanitize_terminal_echo(raw: &str) -> String {
    sanitize_terminal_with_limit(raw, Some(MAX_UPDATE_ECHO_CHARS))
}

pub(crate) fn sanitize_terminal_text(raw: &str) -> String {
    sanitize_terminal_with_limit(raw, None)
}

fn sanitize_terminal_with_limit(raw: &str, max_chars: Option<usize>) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for ch in chars.by_ref() {
                        if ('@'..='~').contains(&ch) {
                            break;
                        }
                    }
                    continue;
                }
                Some(']') => {
                    chars.next();
                    while let Some(ch) = chars.next() {
                        if ch == '\x07' {
                            break;
                        }
                        if ch == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                    continue;
                }
                Some('P' | '_' | '^' | 'X') => {
                    chars.next();
                    while let Some(ch) = chars.next() {
                        if ch == '\u{009C}' {
                            break;
                        }
                        if ch == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                    continue;
                }
                Some('(' | ')' | '*' | '+' | '-' | '.' | '/') => {
                    chars.next();
                    let _ = chars.next();
                    continue;
                }
                _ => continue,
            }
        }
        if c.is_control()
            || matches!(
                c,
                '\u{061C}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{FEFF}'
            )
        {
            continue;
        }
        if let Some(limit) = max_chars {
            if count >= limit {
                truncated = true;
                break;
            }
        }
        out.push(c);
        count += 1;
    }
    if truncated {
        out.push_str("...");
    }
    out
}

fn run_confirm_update_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    current: &str,
    latest: &str,
) -> Result<bool, SafetyError> {
    let safe_current = sanitize_terminal_echo(current);
    let safe_latest = sanitize_terminal_echo(latest);
    write!(
        writer,
        "Update rustport from v{safe_current} to v{safe_latest}? [y/N]: "
    )
    .map_err(|e| SafetyError::runtime(format!("failed to write confirmation prompt: {e}")))?;
    writer
        .flush()
        .map_err(|e| SafetyError::runtime(format!("failed to flush confirmation prompt: {e}")))?;
    let mut buf = Vec::new();
    let n = io::Read::take(reader, MAX_UPDATE_PROMPT_BYTES as u64 + 1)
        .read_until(b'\n', &mut buf)
        .map_err(|e| SafetyError::runtime(format!("failed to read confirmation: {e}")))?;
    if n == 0 {
        let _ = writeln!(writer);
        return Err(SafetyError::new("unexpected EOF on stdin"));
    }
    if buf.len() > MAX_UPDATE_PROMPT_BYTES {
        return Err(SafetyError::new(format!(
            "input line exceeds {MAX_UPDATE_PROMPT_BYTES}-byte limit"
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

/// Prompt the user on an interactive TTY to confirm whether to upgrade `rustport`.
/// Prompts are written to `stderr`; defaults to `false` on empty Enter.
/// Strictly fails fast when stdin, stdout, or stderr is not a TTY (agent-safety: never hangs).
pub fn prompt_confirm_update(current: &str, latest: &str) -> Result<bool, SafetyError> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() || !io::stderr().is_terminal() {
        return Err(SafetyError::new(
            "non-interactive terminal detected: cannot prompt for update confirmation",
        ));
    }
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stderr = io::stderr().lock();
    run_confirm_update_io(&mut reader, &mut stderr, current, latest)
}

fn run_confirm_local_plugin_refresh_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
) -> Result<bool, SafetyError> {
    write!(
        writer,
        "Outdated local plugin bundle detected. Update eligible local unmanaged plugin files now? [y/N]: "
    )
    .map_err(|e| SafetyError::runtime(format!("failed to write confirmation prompt: {e}")))?;
    writer
        .flush()
        .map_err(|e| SafetyError::runtime(format!("failed to flush confirmation prompt: {e}")))?;
    let mut buf = Vec::new();
    let n = io::Read::take(reader, MAX_UPDATE_PROMPT_BYTES as u64 + 1)
        .read_until(b'\n', &mut buf)
        .map_err(|e| SafetyError::runtime(format!("failed to read confirmation: {e}")))?;
    if n == 0 {
        let _ = writeln!(writer);
        return Ok(false);
    }
    if buf.len() > MAX_UPDATE_PROMPT_BYTES {
        return Err(SafetyError::new(format!(
            "input line exceeds {MAX_UPDATE_PROMPT_BYTES}-byte limit"
        )));
    }
    let raw_str = String::from_utf8_lossy(&buf);
    let trimmed = raw_str.trim();
    match trimmed.to_ascii_lowercase().as_str() {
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

/// Prompt the user on an interactive TTY (`stderr`) to opt into refreshing
/// eligible local unmanaged plugin bundles after `rustport update`.
/// Returns `Ok(false)` safely on non-TTY or EOF (never hangs, stays read-only).
pub fn prompt_confirm_local_plugin_refresh() -> Result<bool, SafetyError> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Ok(false);
    }
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stderr = io::stderr().lock();
    run_confirm_local_plugin_refresh_io(&mut reader, &mut stderr)
}

/// Invoke the newly upgraded binary by its verified absolute path with
/// Inspect structured JSON from `setup --refresh --update-local-plugins --dry-run --json`
/// and return true only when at least one unblocked plugin bundle is eligible (`would_update`).
pub(crate) fn json_has_actionable_local_plugin_refresh(json_text: &str) -> bool {
    let Ok(val) = crate::json::parse(json_text) else {
        return false;
    };
    let Some(crate::json::Value::Array(items)) = val.get("items") else {
        return false;
    };
    items.iter().any(|item| {
        item.get("kind").and_then(|v| v.as_str()) == Some("plugin")
            && item.get("action").and_then(|v| v.as_str()) == Some("would_update")
            && item.get("blocked_reason").is_none()
    })
}

/// Probe the newly installed binary with `--dry-run --json` to verify whether any
/// unblocked `external_outdated` local plugin bundle can be refreshed before prompting.
pub fn has_actionable_external_outdated(new_exe: &Path) -> bool {
    let valid = fs::symlink_metadata(new_exe)
        .map(|m| is_plain_regular_file(&m))
        .unwrap_or(false);
    if !valid {
        return false;
    }
    let Ok(mut child) = Command::new(new_exe)
        .args(["setup", "--refresh", "--update-local-plugins", "--dry-run", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let mut out_bytes = Vec::new();
    let read_ok = if let Some(stdout) = child.stdout.take() {
        stdout
            .take(MAX_REFRESH_OUTPUT_BYTES as u64 + 1)
            .read_to_end(&mut out_bytes)
            .is_ok()
    } else {
        true
    };
    if !read_ok || out_bytes.len() > MAX_REFRESH_OUTPUT_BYTES {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }
    match child.wait() {
        Ok(status) if status.success() => {
            json_has_actionable_local_plugin_refresh(&String::from_utf8_lossy(&out_bytes))
        }
        _ => false,
    }
}

/// `setup --refresh --update-local-plugins` (bounded 64 KiB output).
pub fn run_post_upgrade_local_plugin_refresh(new_exe: &Path) -> (bool, bool, String) {
    let valid = fs::symlink_metadata(new_exe)
        .map(|m| is_plain_regular_file(&m))
        .unwrap_or(false);
    if !valid {
        return (
            false,
            false,
            format!(
                "newly installed binary not found as a plain file at '{}'; run `rustport setup --refresh --update-local-plugins` manually",
                new_exe.display()
            ),
        );
    }
    match Command::new(new_exe)
        .args(["setup", "--refresh", "--update-local-plugins"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            let mut out_bytes = Vec::new();
            let read_ok = if let Some(stdout) = child.stdout.take() {
                stdout
                    .take(MAX_REFRESH_OUTPUT_BYTES as u64 + 1)
                    .read_to_end(&mut out_bytes)
                    .is_ok()
            } else {
                true
            };
            if !read_ok || out_bytes.len() > MAX_REFRESH_OUTPUT_BYTES {
                let _ = child.kill();
                let _ = child.wait();
                (
                    true,
                    false,
                    "post-upgrade `rustport setup --refresh --update-local-plugins` output exceeded 64 KiB cap"
                        .to_string(),
                )
            } else {
                match child.wait() {
                    Ok(status) => (
                        true,
                        status.success(),
                        String::from_utf8_lossy(&out_bytes).into_owned(),
                    ),
                    Err(e) => (
                        true,
                        false,
                        format!("failed waiting for `rustport setup --refresh --update-local-plugins`: {e}"),
                    ),
                }
            }
        }
        Err(e) => (
            false,
            false,
            format!("failed to invoke `rustport setup --refresh --update-local-plugins`: {e}"),
        ),
    }
}


/// Outcome of an interactive safe auto-upgrade (`cargo install` + automatic
/// post-upgrade `rustport setup --refresh`).
#[derive(Debug, Clone)]
pub struct AutoUpgradeOutcome {
    pub upgraded_to: String,
    pub installed_exe: PathBuf,
    pub refresh_ran: bool,
    pub refresh_succeeded: bool,
    pub refresh_output: String,
    pub backup_note: Option<String>,
}

#[cfg(windows)]
fn is_windows_reparse_point_meta(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_windows_reparse_point_meta(_meta: &fs::Metadata) -> bool {
    false
}

fn is_plain_regular_file(meta: &fs::Metadata) -> bool {
    !meta.file_type().is_symlink() && !is_windows_reparse_point_meta(meta) && meta.is_file()
}

/// Resolve the expected Cargo bin directory (`$CARGO_HOME/bin` or `~/.cargo/bin`).
pub fn resolve_cargo_bin_dir() -> Option<PathBuf> {
    if let Some(cargo_home) = env::var_os("CARGO_HOME") {
        let p = PathBuf::from(cargo_home);
        if p.is_absolute() {
            return Some(p.join("bin"));
        }
    }
    let home = env::var_os("HOME")
        .or_else(|| if cfg!(windows) { env::var_os("USERPROFILE") } else { None })
        .map(PathBuf::from)?;
    if home.is_absolute() {
        Some(home.join(".cargo").join("bin"))
    } else {
        None
    }
}

/// Return `true` only when `exe_path` resides directly inside `cargo_bin_dir`
/// (case-insensitive on Windows). Prevents auto-upgrade from renaming or
/// shadowing non-Cargo installs (Scoop, winget, Homebrew, manual `/usr/local/bin`).
pub fn is_cargo_managed_exe(exe_path: &Path, cargo_bin_dir: &Path) -> bool {
    let Some(parent) = exe_path.parent() else {
        return false;
    };
    let a = fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
    let b = fs::canonicalize(cargo_bin_dir).unwrap_or_else(|_| cargo_bin_dir.to_path_buf());
    if cfg!(windows) {
        a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
    } else {
        a == b
    }
}

/// Best-effort cleanup of a leftover Windows `rustport.exe.old` backup created
/// during a previous self-upgrade (never follows symlinks or reparse points).
pub fn cleanup_stale_backup_exe() {
    #[cfg(windows)]
    {
        if let Ok(exe) = env::current_exe() {
            let backup = exe.with_file_name("rustport.exe.old");
            if let Ok(meta) = fs::symlink_metadata(&backup) {
                if is_plain_regular_file(&meta) {
                    let _ = fs::remove_file(&backup);
                }
            }
        }
    }
}

/// Phase 1 (interactive TTY only): fetch the latest GitHub Release JSON using
/// `curl` with hardcoded `-q` (ignore `.curlrc`), TLS 1.2+, HTTPS-only
/// (including redirects), timeout, and response size cap.
/// Never invokes a shell and never touches MCP paths.
pub fn fetch_latest_release_live() -> Result<(String, Option<String>), SafetyError> {
    let url = releases_api_url();
    if !url.starts_with("https://api.github.com/repos/")
        || url.contains("..")
        || url.contains('%')
        || url.contains('\\')
        || url.contains('?')
        || url.contains('#')
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(SafetyError::new(
            "safety block: refusing live check against unsafe or non-GitHub API URL",
        ));
    }
    let mut child = Command::new("curl")
        .args([
            "-q",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--tlsv1.2",
            "-fsSL",
            "--max-time",
            "10",
            "--max-redirs",
            "5",
            "--max-filesize",
            "262144",
            "--",
            &url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| SafetyError::runtime(format!("could not run curl for live check: {e}")))?;

    let mut stdout_bytes = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        if let Err(e) = stdout
            .take(MAX_LIVE_FETCH_BYTES as u64 + 1)
            .read_to_end(&mut stdout_bytes)
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(SafetyError::runtime(format!(
                "failed to read curl output: {e}"
            )));
        }
    }
    if stdout_bytes.len() > MAX_LIVE_FETCH_BYTES {
        let _ = child.kill();
        let _ = child.wait();
        return Err(SafetyError::new(
            "safety block: live release metadata exceeded 256 KiB limit",
        ));
    }
    let status = child
        .wait()
        .map_err(|e| SafetyError::runtime(format!("failed waiting for curl: {e}")))?;

    if !status.success() {
        return Err(SafetyError::runtime(format!(
            "curl exited with status {status} while checking latest release"
        )));
    }
    let body = String::from_utf8(stdout_bytes)
        .map_err(|_| SafetyError::new("safety block: live release metadata is not valid UTF-8"))?;
    extract_latest_from_release_json(&body)
}

/// Phase 2 (interactive TTY after explicit `[y/N]` confirmation):
/// 1. Strictly validates `target_version` as SemVer 2.0.0.
/// 2. Verifies the running binary is a Cargo-managed install under Cargo's bin
///    directory so non-Cargo installs (Scoop/winget/Homebrew/manual) are never
///    renamed or shadowed.
/// 3. On Windows, renames the running executable to `rustport.exe.old` before
///    installing (rolling back automatically if `cargo install` fails, and
///    surfacing any rollback error explicitly).
/// 4. Runs `cargo install rustport --version <semver> --locked --force` without
///    any shell wrapper.
/// 5. Automatically invokes `<new_rustport> setup --refresh` (bounded output,
///    zero bare-PATH fallback) so already-installed agent plugins (`SKILL.md`)
///    and standalone MCP snippets stay in sync.
pub fn execute_safe_auto_upgrade(target_version: &str) -> Result<AutoUpgradeOutcome, SafetyError> {
    let ver = SemVer::parse(target_version)?;
    let ver_str = ver.as_str().to_string();
    if ver_str.starts_with('-') || ver_str.is_empty() {
        return Err(SafetyError::new(
            "safety block: invalid target version for cargo install",
        ));
    }

    cleanup_stale_backup_exe();

    let current_exe = env::current_exe().map_err(|e| {
        SafetyError::runtime(format!(
            "cannot determine current executable path ({e}); upgrade manually via `cargo install rustport --version {ver_str} --locked --force` or {RELEASES_PAGE_URL}"
        ))
    })?;
    let cargo_bin = resolve_cargo_bin_dir().ok_or_else(|| {
        SafetyError::runtime(format!(
            "cannot resolve Cargo bin directory; upgrade manually via `cargo install rustport --version {ver_str} --locked --force` or {RELEASES_PAGE_URL}"
        ))
    })?;
    if !is_cargo_managed_exe(&current_exe, &cargo_bin) {
        return Err(SafetyError::runtime(format!(
            "current binary '{}' is not a Cargo-managed install (expected under '{}'); upgrade manually from {RELEASES_PAGE_URL} and then run `rustport setup --refresh`",
            current_exe.display(),
            cargo_bin.display()
        )));
    }

    #[allow(unused_mut)]
    let mut renamed_backup: Option<(PathBuf, PathBuf)> = None;

    #[cfg(windows)]
    {
        if let Ok(meta) = fs::symlink_metadata(&current_exe) {
            if is_plain_regular_file(&meta) {
                let backup = current_exe.with_file_name("rustport.exe.old");
                let backup_safe = match fs::symlink_metadata(&backup) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => true,
                    Ok(bmeta) if is_plain_regular_file(&bmeta) => fs::remove_file(&backup).is_ok(),
                    _ => false,
                };
                if backup_safe && fs::rename(&current_exe, &backup).is_ok() {
                    renamed_backup = Some((current_exe.clone(), backup));
                }
            }
        }
    }

    let cargo_candidate = cargo_bin.join(if cfg!(windows) { "cargo.exe" } else { "cargo" });
    let cargo_exe = if fs::symlink_metadata(&cargo_candidate)
        .map(|m| is_plain_regular_file(&m))
        .unwrap_or(false)
    {
        cargo_candidate
    } else {
        PathBuf::from("cargo")
    };

    let install_status = Command::new(cargo_exe)
        .args([
            "install",
            "rustport",
            "--version",
            &ver_str,
            "--locked",
            "--force",
        ])
        .stdin(Stdio::null())
        .status();

    let succeeded = matches!(&install_status, Ok(s) if s.success());
    if !succeeded {
        let mut rollback_note = "original binary preserved".to_string();
        if let Some((ref orig, ref backup)) = renamed_backup {
            if let Err(re) = fs::rename(backup, orig) {
                rollback_note = format!(
                    "WARNING: rollback failed ({re}); manually rename '{}' back to '{}'",
                    backup.display(),
                    orig.display()
                );
            }
        }
        return match install_status {
            Ok(status) => Err(SafetyError::runtime(format!(
                "cargo install exited with status {status}; {rollback_note}"
            ))),
            Err(e) => Err(SafetyError::runtime(format!(
                "failed to run cargo install ({e}); {rollback_note}. Install manually via `cargo install rustport --version {ver_str} --locked --force` or {RELEASES_PAGE_URL}"
            ))),
        };
    }

    // Invoke the NEWLY installed binary directly by its verified absolute path
    // (never falling back to bare `"rustport"` on PATH) with bounded stdout.
    let new_exe_valid = fs::symlink_metadata(&current_exe)
        .map(|m| is_plain_regular_file(&m))
        .unwrap_or(false);

    let (refresh_ran, refresh_succeeded, refresh_output) = if !new_exe_valid {
        (
            false,
            false,
            format!(
                "newly installed binary not found as a plain file at '{}'; run `rustport setup --refresh` manually",
                current_exe.display()
            ),
        )
    } else {
        let new_exe = &current_exe;
        match Command::new(new_exe)
            .args(["setup", "--refresh"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(mut child) => {
                let mut out_bytes = Vec::new();
                let read_ok = if let Some(stdout) = child.stdout.take() {
                    stdout
                        .take(MAX_REFRESH_OUTPUT_BYTES as u64 + 1)
                        .read_to_end(&mut out_bytes)
                        .is_ok()
                } else {
                    true
                };
                if !read_ok || out_bytes.len() > MAX_REFRESH_OUTPUT_BYTES {
                    let _ = child.kill();
                    let _ = child.wait();
                    (
                        true,
                        false,
                        "post-upgrade `rustport setup --refresh` output exceeded 64 KiB cap"
                            .to_string(),
                    )
                } else {
                    match child.wait() {
                        Ok(status) => (
                            true,
                            status.success(),
                            String::from_utf8_lossy(&out_bytes).into_owned(),
                        ),
                        Err(e) => (
                            true,
                            false,
                            format!("failed waiting for `rustport setup --refresh`: {e}"),
                        ),
                    }
                }
            }
            Err(e) => (
                false,
                false,
                format!("failed to invoke newly installed `rustport setup --refresh`: {e}"),
            ),
        }
    };

    let backup_note = renamed_backup.as_ref().map(|(_, b)| {
        format!(
            "previous Windows binary moved to {} (auto-cleaned on next `rustport update`)",
            b.display()
        )
    });

    Ok(AutoUpgradeOutcome {
        upgraded_to: ver_str,
        installed_exe: current_exe,
        refresh_ran,
        refresh_succeeded,
        refresh_output,
        backup_note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering_and_validation() {
        let a = SemVer::parse("v0.2.1-alpha.1").unwrap();
        let b = SemVer::parse("0.2.1-beta.1").unwrap();
        let c = SemVer::parse("0.2.1-rc.2").unwrap();
        let d = SemVer::parse("0.2.1-rc.10").unwrap();
        let e = SemVer::parse("0.2.1").unwrap();
        let f = SemVer::parse("0.2.2+build.9").unwrap();
        assert!(a < b && b < c && c < d && d < e && e < f);
        assert_eq!(SemVer::parse("v0.2.1").unwrap(), e);

        assert!(SemVer::parse("").is_err());
        assert!(SemVer::parse("01.2.3").is_err());
        assert!(SemVer::parse("0.2").is_err());
        assert!(SemVer::parse("0.2.1-").is_err());
        assert!(SemVer::parse("0.2.1\n").is_err());
    }

    #[test]
    fn extracts_github_and_crates_io_release_json_and_blocks_spoofed_url() {
        let spoofed = r#"{"tag_name":"v9.9.9","html_url":"javascript:alert(1)"}"#;
        let (ver, url) = extract_latest_from_release_json(spoofed).unwrap();
        assert_eq!(ver, "9.9.9");
        assert!(url.is_none());

        let report = build_update_report(Some(&ver), url).unwrap();
        assert_eq!(report.status, UpdateStatus::UpdateAvailable);
        assert!(report.update_available);
        assert_eq!(report.release_url, format!("{RELEASES_PAGE_URL}/tag/v9.9.9"));

        let crates = r#"{"crate":{"max_stable_version":"0.2.1","max_version":"0.2.2-alpha.1"}}"#;
        let (cver, _) = extract_latest_from_release_json(crates).unwrap();
        assert_eq!(cver, "0.2.1");

        let offline = build_update_report(None, None).unwrap();
        assert_eq!(offline.status, UpdateStatus::CheckRequired);
        assert!(!offline.update_available);
        assert!(offline.to_json().contains("\"schema_version\": 1"));
    }

    #[test]
    fn hardens_release_url_traversal_draft_bom_and_system_paths() {
        // Traversal, query, fragment, and percent-encoded URLs must be rejected
        for bad in [
            format!("{REPO_URL}/../../other/repo/releases/tag/v9.9.9"),
            format!("{RELEASES_PAGE_URL}/tag/v9.9.9?redirect=1"),
            format!("{RELEASES_PAGE_URL}/tag/v9.9.9#frag"),
            format!("{RELEASES_PAGE_URL}/tag/v9.9.9%2f.."),
        ] {
            let payload = format!(r#"{{"tag_name":"v9.9.9","html_url":"{bad}"}}"#);
            let (_, url) = extract_latest_from_release_json(&payload).unwrap();
            assert!(url.is_none(), "expected unsafe URL to be dropped: {bad}");
        }
        // Valid tag URL is accepted
        let good = format!("{RELEASES_PAGE_URL}/tag/v9.9.9");
        let payload = format!(r#"{{"tag_name":"v9.9.9","html_url":"{good}"}}"#);
        let (_, url) = extract_latest_from_release_json(&payload).unwrap();
        assert_eq!(url.as_deref(), Some(good.as_str()));

        // Draft release is rejected
        let draft = r#"{"tag_name":"v9.9.9","draft":true}"#;
        assert!(extract_latest_from_release_json(draft).is_err());

        // UTF-8 BOM prefix is stripped cleanly
        let with_bom = "\u{feff}{\"tag_name\":\"v9.9.9\"}";
        let (ver, _) = extract_latest_from_release_json(with_bom).unwrap();
        assert_eq!(ver, "9.9.9");

        // Traversal and system dirs blocked before filesystem access
        assert!(read_release_json_file(Path::new("../secret.json")).is_err());
        assert!(read_release_json_file(Path::new("/etc/passwd")).is_err());
        assert!(read_release_json_file(Path::new("C:\\Windows\\System32\\config")).is_err());

        // Recommended curl pipeline enforces HTTPS + TLS 1.2+
        assert!(check_command().contains("--proto '=https' --tlsv1.2"));
    }

    #[test]
    fn confirm_update_prompt_parses_yes_no_defaults_and_sanitizes_hostile_input() {
        let mut out = Vec::new();
        let mut r_yes = io::Cursor::new(&b"yes\n"[..]);
        assert!(run_confirm_update_io(&mut r_yes, &mut out, "0.2.2", "0.2.3").unwrap());
        let prompt_text = String::from_utf8(out.clone()).unwrap();
        assert!(prompt_text.contains("Update rustport from v0.2.2 to v0.2.3? [y/N]: "));

        let mut r_enter = io::Cursor::new(&b"\n"[..]);
        assert!(!run_confirm_update_io(&mut r_enter, &mut out, "0.2.2", "0.2.3").unwrap());

        let mut r_no = io::Cursor::new(&b"n\n"[..]);
        assert!(!run_confirm_update_io(&mut r_no, &mut out, "0.2.2", "0.2.3").unwrap());

        let mut eof_out = Vec::new();
        let mut r_eof = io::Cursor::new(&b""[..]);
        let err_eof = run_confirm_update_io(&mut r_eof, &mut eof_out, "0.2.2", "0.2.3").unwrap_err();
        assert_eq!(err_eof.kind, crate::safety::ErrorKind::Safety);
        assert!(err_eof.to_string().contains("unexpected EOF"), "{err_eof}");
        assert!(eof_out.ends_with(b"\n"));

        // Exactly MAX_UPDATE_PROMPT_BYTES without newline is within the byte limit (invalid yes/no, not oversize).
        let exact = vec![b'x'; MAX_UPDATE_PROMPT_BYTES];
        let mut r_exact = io::Cursor::new(exact);
        let err_exact = run_confirm_update_io(&mut r_exact, &mut out, "0.2.2", "0.2.3").unwrap_err();
        assert_eq!(err_exact.kind, crate::safety::ErrorKind::Safety);
        assert!(err_exact.to_string().contains("invalid yes/no response"), "{err_exact}");

        // MAX_UPDATE_PROMPT_BYTES + 1 triggers the explicit byte-limit error (exit 2).
        let big = vec![b'y'; MAX_UPDATE_PROMPT_BYTES + 1];
        let mut r_big = io::Cursor::new(big);
        let err_big = run_confirm_update_io(&mut r_big, &mut out, "0.2.2", "0.2.3").unwrap_err();
        assert_eq!(err_big.kind, crate::safety::ErrorKind::Safety);
        assert!(err_big.to_string().contains("exceeds"), "{err_big}");

        // Writer I/O failure maps to runtime exit code 1 (not safety/usage exit 2).
        struct FailingWriter;
        impl Write for FailingWriter {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut r_ok = io::Cursor::new(&b"y\n"[..]);
        let err_io = run_confirm_update_io(&mut r_ok, &mut FailingWriter, "0.2.2", "0.2.3").unwrap_err();
        assert_eq!(err_io.kind, crate::safety::ErrorKind::Runtime);
        assert!(err_io.to_string().contains("failed to write confirmation prompt"), "{err_io}");

        // Flush I/O failure maps to runtime exit code 1.
        struct FailingFlushWriter;
        impl Write for FailingFlushWriter {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "flush broken pipe"))
            }
        }
        let mut r_ok2 = io::Cursor::new(&b"y\n"[..]);
        let err_flush = run_confirm_update_io(&mut r_ok2, &mut FailingFlushWriter, "0.2.2", "0.2.3").unwrap_err();
        assert_eq!(err_flush.kind, crate::safety::ErrorKind::Runtime);
        assert!(err_flush.to_string().contains("failed to flush confirmation prompt"), "{err_flush}");

        // Reader I/O failure maps to runtime exit code 1.
        struct FailingReader;
        impl io::Read for FailingReader {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::Other, "read io error"))
            }
        }
        impl BufRead for FailingReader {
            fn fill_buf(&mut self) -> io::Result<&[u8]> {
                Err(io::Error::new(io::ErrorKind::Other, "fill_buf io error"))
            }
            fn consume(&mut self, _amt: usize) {}
        }
        let err_read = run_confirm_update_io(&mut FailingReader, &mut out, "0.2.2", "0.2.3").unwrap_err();
        assert_eq!(err_read.kind, crate::safety::ErrorKind::Runtime);
        assert!(err_read.to_string().contains("failed to read confirmation"), "{err_read}");

        let hostile = b"\x1b[31m\x1bP1$qbad\x1b\\\x1b]52;c;bad\x07\xE2\x80\xAEwat\n";
        let mut r_bad = io::Cursor::new(&hostile[..]);
        let err = run_confirm_update_io(&mut r_bad, &mut out, "0.2.2", "0.2.3").unwrap_err();
        let err_s = err.to_string();
        assert_eq!(err.kind, crate::safety::ErrorKind::Safety);
        assert!(!err_s.contains('\x1b'), "{err_s}");
        assert!(!err_s.contains("[31m"), "{err_s}");
        assert!(!err_s.contains("52;c;bad"), "{err_s}");
        assert!(!err_s.contains('\u{202E}'), "{err_s}");
        assert!(err_s.contains("'wat'"), "{err_s}");

        // DCS, APC, PM, SOS (7-bit ST and C1 ST), and charset designations must be stripped cleanly.
        // Original casing is preserved in error reflection before sanitization.
        let mut r_case = io::Cursor::new(&b"Maybe\n"[..]);
        let err_case = run_confirm_update_io(&mut r_case, &mut out, "0.2.2", "0.2.3").unwrap_err();
        assert!(err_case.to_string().contains("'Maybe'"), "{err_case}");

        let esc_extra = "\x1bP1$qbad\x1b\\\x1b_apc\u{009C}\x1b^pm\x1b\\\x1bXsos\x1b\\\x1b(B\x1b-Aok";
        assert_eq!(sanitize_terminal_echo(esc_extra), "ok");

        // Defense-in-depth: version strings written to the prompt buffer are sanitized.
        let mut s_out = Vec::new();
        let mut r_s = io::Cursor::new(&b"n\n"[..]);
        assert!(!run_confirm_update_io(&mut r_s, &mut s_out, "0.2.3", "\x1b[31m0.2.4\u{202E}").unwrap());
        let s_text = String::from_utf8(s_out).unwrap();
        assert!(!s_text.contains('\x1b'), "{s_text:?}");
        assert!(!s_text.contains('\u{202E}'), "{s_text:?}");
        assert!(s_text.contains("to v0.2.4? [y/N]: "), "{s_text:?}");

        let report = build_update_report(Some("9.9.9"), None).unwrap();
        let instr = report.format_upgrade_instructions();
        assert!(instr.contains("cargo install rustport --locked --force"));
        assert!(instr.contains("SHA256SUMS.txt"));
        assert!(instr.contains("Refresh local plugin files if installed"));
        assert!(instr.contains("rustport --version"));
    }

    #[test]
    fn execute_safe_auto_upgrade_rejects_invalid_or_flag_like_versions_before_spawning() {
        for bad in [
            "",
            "--locked",
            "-v0.3.0",
            "0.3.0; rm -rf /",
            "0.3.0 && echo pwn",
            "v0.3.0\n",
            "not-a-semver",
        ] {
            let err = execute_safe_auto_upgrade(bad).unwrap_err();
            assert_eq!(err.kind, crate::safety::ErrorKind::Safety, "bad={bad}: {err}");
        }
    }


    #[test]
    fn is_cargo_managed_exe_distinguishes_cargo_bin_from_other_installs() {
        let cargo_bin = PathBuf::from(if cfg!(windows) {
            r"C:\Users\dev\.cargo\bin"
        } else {
            "/home/dev/.cargo/bin"
        });
        let inside = cargo_bin.join(if cfg!(windows) { "rustport.exe" } else { "rustport" });
        let outside = PathBuf::from(if cfg!(windows) {
            r"C:\Tools\rustport.exe"
        } else {
            "/usr/local/bin/rustport"
        });
        assert!(is_cargo_managed_exe(&inside, &cargo_bin));
        assert!(!is_cargo_managed_exe(&outside, &cargo_bin));
    }


    #[test]
    fn confirm_local_plugin_refresh_prompt_handles_yes_no_eof_and_sanitization() {
        let mut out = Vec::new();
        let mut r_yes = io::Cursor::new(&b"y\n"[..]);
        assert!(run_confirm_local_plugin_refresh_io(&mut r_yes, &mut out).unwrap());
        let mut r_no = io::Cursor::new(&b"\n"[..]);
        assert!(!run_confirm_local_plugin_refresh_io(&mut r_no, &mut out).unwrap());
        let mut r_eof = io::Cursor::new(&b""[..]);
        assert!(!run_confirm_local_plugin_refresh_io(&mut r_eof, &mut out).unwrap());
        let mut r_bad = io::Cursor::new(&b"maybe\x1b[31m\n"[..]);
        let err = run_confirm_local_plugin_refresh_io(&mut r_bad, &mut out).unwrap_err();
        assert!(err.to_string().contains("invalid yes/no response"));
        assert!(!err.to_string().contains('\x1b'));
    }

#[test]
    fn json_actionable_local_plugin_refresh_ignores_blocked_and_path_substrings() {
        let blocked = r#"{"items":[{"kind":"plugin","path":"/tmp/external_outdated/plugin.json","action":"external_outdated","blocked_reason":"marketplace_managed"}]}"#;
        assert!(!json_has_actionable_local_plugin_refresh(blocked));
        let no_match = r#"{"items":[{"kind":"mcp","path":"/tmp/external_outdated/mcp.json","action":"would_update"}]}"#;
        assert!(!json_has_actionable_local_plugin_refresh(no_match));
        let actionable = r#"{"items":[{"kind":"plugin","path":"/home/u/.gemini/config/plugins/rustport/plugin.json","action":"would_update"}]}"#;
        assert!(json_has_actionable_local_plugin_refresh(actionable));
    }
}
