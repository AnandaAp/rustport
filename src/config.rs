//! Optional `rustport.toml` configuration (v1 and v2).
//!
//! Hand-rolled parser with zero dependencies. Supports v1 flat keys
//! (`framework`, `copy_assets`, `max_files`, `exclude`) with zero warnings,
//! plus additive v2 keys (`config_version`, `edition`), `[workspace]`
//! (`mode`, `shared_crate`), and `[workspace.members."<rel_path>"]`
//! (`framework`, `crate_name`).
//!
//! The file is looked up in the source root first, then the current directory.
//! Precedence: CLI flags > member config > `[workspace]` > root v2 > root v1 > defaults.
//! Unknown keys/sections produce warnings (reported in scan/port output / stderr),
//! malformed files or invalid values are usage errors (exit 2), and `--no-config`
//! disables lookup entirely. Size, line, and entry counts are bounded so a hostile
//! config in an untrusted source tree cannot exhaust memory; a symlinked config
//! file is refused.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::safety::{self, SafetyError};

pub const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_CONFIG_LINES: usize = 2_000;
const MAX_EXCLUDE_ENTRIES: usize = 256;
const MAX_WORKSPACE_MEMBER_CONFIGS: usize = 128;
const MAX_PATTERN_CHARS: usize = 512;
pub const MAX_MAX_FILES: usize = 1_000_000;
pub const MAX_MAPPING_ENTRIES: usize = 256;
pub const MAX_MAPPING_KEY_CHARS: usize = 128;
pub const MAX_MAPPING_VALUE_CHARS: usize = 128;
pub const MAX_UNMAPPED_TRACKED: usize = 1_024;
pub const MAX_UNMAPPED_REPORTED: usize = 15;
const MAX_LEVENSHTEIN_LEN: usize = 64;
const MAX_LEVENSHTEIN_DIST: usize = 2;

/// Closed 26-tag ASCII-lowercase allowlist for `[mappings.gui_tags]` targets:
/// 15 leaf tags + 11 container/landmark tags.
pub const GUI_TAG_ALLOWLIST: &[&str] = &[
    "h1", "h2", "h3", "h4", "h5", "h6", "p", "span", "label", "a", "button", "input",
    "textarea", "img", "svg", "div", "section", "main", "header", "footer", "nav",
    "article", "aside", "ul", "ol", "li",
];

const FORBIDDEN_MAPPING_TAGS: &[&str] = &["html", "body", "head", "script", "style"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceMode {
    Single,
    Multi,
}

impl WorkspaceMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Multi => "multi",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkspaceConfig {
    pub mode: Option<WorkspaceMode>,
    pub shared_crate: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemberConfig {
    pub framework: Option<String>,
    pub crate_name: Option<String>,
}

/// Custom mapping rules declared in `rustport.toml` v2 (`[mappings.*]`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MappingRules {
    /// Exact-case source component tag -> target web tag.
    pub components: BTreeMap<String, String>,
    /// `(exact Component, ascii-lowercase attr)` -> target attr name or `""` (drop).
    pub attributes_scoped: BTreeMap<(String, String), String>,
    /// `ascii-lowercase attr` -> target attr name or `""` (drop).
    pub attributes_global: BTreeMap<String, String>,
    /// `ascii-lowercase source tag` -> closed 26-tag GUI allowlist target.
    pub gui_tags: BTreeMap<String, String>,
}

impl MappingRules {
    pub fn is_empty(&self) -> bool {
        self.components.is_empty()
            && self.attributes_scoped.is_empty()
            && self.attributes_global.is_empty()
            && self.gui_tags.is_empty()
    }

    pub fn total_entries(&self) -> usize {
        self.components.len()
            + self.attributes_scoped.len()
            + self.attributes_global.len()
            + self.gui_tags.len()
    }

    /// Deterministic pure-`std` FNV-1a 64-bit hex digest of sorted mapping rules,
    /// or `None` when no mapping rules are configured.
    pub fn fingerprint(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let mut h: u64 = 0xcbf29ce484222325;
        let mix = |hash: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *hash ^= u64::from(b);
                *hash = hash.wrapping_mul(0x100000001b3);
            }
        };
        for (k, v) in &self.components {
            mix(&mut h, b"C\x1f");
            mix(&mut h, k.as_bytes());
            mix(&mut h, b"\x1e");
            mix(&mut h, v.as_bytes());
            mix(&mut h, b"\n");
        }
        for ((comp, attr), v) in &self.attributes_scoped {
            mix(&mut h, b"AS\x1f");
            mix(&mut h, comp.as_bytes());
            mix(&mut h, b".");
            mix(&mut h, attr.as_bytes());
            mix(&mut h, b"\x1e");
            mix(&mut h, v.as_bytes());
            mix(&mut h, b"\n");
        }
        for (k, v) in &self.attributes_global {
            mix(&mut h, b"AG\x1f");
            mix(&mut h, k.as_bytes());
            mix(&mut h, b"\x1e");
            mix(&mut h, v.as_bytes());
            mix(&mut h, b"\n");
        }
        for (k, v) in &self.gui_tags {
            mix(&mut h, b"G\x1f");
            mix(&mut h, k.as_bytes());
            mix(&mut h, b"\x1e");
            mix(&mut h, v.as_bytes());
            mix(&mut h, b"\n");
        }
        Some(format!("{h:016x}"))
    }
}

/// Flat aggregate counts of custom mapping rule applications during a `port` run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CustomMappingsApplied {
    pub components: usize,
    pub attributes: usize,
    pub gui_tags: usize,
}

impl CustomMappingsApplied {
    pub fn total(&self) -> usize {
        self.components + self.attributes + self.gui_tags
    }

    pub fn is_empty(&self) -> bool {
        self.total() == 0
    }
}

/// One unrecognized PascalCase component tag observed during a `port` run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmappedComponentCount {
    pub tag: String,
    pub count: usize,
}

/// Local hit-count and unmapped-component summary collected during `rustport port`
/// (never inside `rustport scan` or stateless `convert-*` commands).
#[derive(Debug, Clone, Default)]
pub struct MappingStats {
    pub applied: CustomMappingsApplied,
    pub component_hits: BTreeMap<String, usize>,
    pub attribute_scoped_hits: BTreeMap<(String, String), usize>,
    pub attribute_global_hits: BTreeMap<String, usize>,
    pub gui_tag_hits: BTreeMap<String, usize>,
    pub unmapped_counts: BTreeMap<String, usize>,
}

impl MappingStats {
    /// Record an unrecognized PascalCase component tag up to `MAX_UNMAPPED_TRACKED`
    /// distinct entries (continuing to increment already-tracked tags when full).
    pub fn record_unmapped_if_pascal_case(&mut self, tag: &str) {
        if !tag.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            return;
        }
        if let Some(count) = self.unmapped_counts.get_mut(tag) {
            *count = count.saturating_add(1);
        } else if self.unmapped_counts.len() < MAX_UNMAPPED_TRACKED {
            self.unmapped_counts.insert(tag.to_string(), 1);
        }
    }

    /// Top-15 unrecognized PascalCase tags sorted by `(count desc, tag asc)`.
    pub fn top_unmapped(&self) -> Vec<UnmappedComponentCount> {
        let mut items: Vec<UnmappedComponentCount> = self
            .unmapped_counts
            .iter()
            .map(|(tag, &count)| UnmappedComponentCount {
                tag: tag.clone(),
                count,
            })
            .collect();
        items.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.tag.cmp(&b.tag)));
        items.truncate(MAX_UNMAPPED_REPORTED);
        items
    }

    /// Emit deterministic non-fatal warnings for any configured rule with zero hits,
    /// appending a bounded Levenshtein (`<= 2`, `len <= 64`) typo suggestion when applicable.
    pub fn zero_hit_warnings(&self, rules: &MappingRules) -> Vec<String> {
        let mut warnings = Vec::new();
        for key in rules.components.keys() {
            if self.component_hits.get(key).copied().unwrap_or(0) == 0 {
                let mut msg = format!("unused mapping in this port run: mappings.components.{key}");
                if let Some(hint) = nearest_unmapped_tag(key, &self.unmapped_counts, false) {
                    msg.push_str(&format!(" (did you mean '{hint}'?)"));
                }
                warnings.push(msg);
            }
        }
        for (comp, attr) in rules.attributes_scoped.keys() {
            if self
                .attribute_scoped_hits
                .get(&(comp.clone(), attr.clone()))
                .copied()
                .unwrap_or(0)
                == 0
            {
                let mut msg = format!(
                    "unused mapping in this port run: mappings.attributes.{comp}.{attr}"
                );
                if let Some(hint) = nearest_unmapped_tag(comp, &self.unmapped_counts, false) {
                    msg.push_str(&format!(" (did you mean '{hint}'?)"));
                }
                warnings.push(msg);
            }
        }
        for key in rules.attributes_global.keys() {
            if self.attribute_global_hits.get(key).copied().unwrap_or(0) == 0 {
                warnings.push(format!(
                    "unused mapping in this port run: mappings.attributes.{key}"
                ));
            }
        }
        for key in rules.gui_tags.keys() {
            if self.gui_tag_hits.get(key).copied().unwrap_or(0) == 0 {
                let mut msg = format!("unused mapping in this port run: mappings.gui_tags.{key}");
                if let Some(hint) = nearest_unmapped_tag(key, &self.unmapped_counts, true) {
                    msg.push_str(&format!(" (did you mean '{hint}'?)"));
                }
                warnings.push(msg);
            }
        }
        warnings
    }
}

/// Pure-`std` bounded Levenshtein distance returning `Some(d)` when `d <= max_dist`.
pub fn bounded_levenshtein(a: &str, b: &str, max_dist: usize) -> Option<usize> {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    if a_chars.len() > MAX_LEVENSHTEIN_LEN || b_chars.len() > MAX_LEVENSHTEIN_LEN {
        return None;
    }
    if a_chars.len().abs_diff(b_chars.len()) > max_dist {
        return None;
    }
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0usize; b_chars.len() + 1];
    for (i, &ac) in a_chars.iter().enumerate() {
        curr[0] = i + 1;
        let mut row_min = curr[0];
        for (j, &bc) in b_chars.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + cost);
            if curr[j + 1] < row_min {
                row_min = curr[j + 1];
            }
        }
        if row_min > max_dist {
            return None;
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    let dist = prev[b_chars.len()];
    if dist <= max_dist {
        Some(dist)
    } else {
        None
    }
}

fn nearest_unmapped_tag(
    needle: &str,
    unmapped: &BTreeMap<String, usize>,
    case_insensitive: bool,
) -> Option<String> {
    let needle_cmp = if case_insensitive {
        needle.to_ascii_lowercase()
    } else {
        needle.to_string()
    };
    let mut best: Option<(usize, String)> = None;
    for cand in unmapped.keys() {
        let cand_cmp = if case_insensitive {
            cand.to_ascii_lowercase()
        } else {
            cand.clone()
        };
        if let Some(d) = bounded_levenshtein(&needle_cmp, &cand_cmp, MAX_LEVENSHTEIN_DIST) {
            if d == 0 {
                continue;
            }
            let replace = match &best {
                None => true,
                Some((best_d, best_tag)) => d < *best_d || (d == *best_d && cand < best_tag),
            };
            if replace {
                best = Some((d, cand.clone()));
            }
        }
    }
    best.map(|(_, tag)| tag)
}

/// Shared conversion seam passed into web and native GUI converters during `rustport port`.
pub struct ConversionContext<'a> {
    pub rules: &'a MappingRules,
    pub stats: Option<&'a mut MappingStats>,
}

impl<'a> ConversionContext<'a> {
    pub fn resolve_web_component(&mut self, original_tag: &str) -> Option<String> {
        if let Some(target) = self.rules.components.get(original_tag) {
            if let Some(stats) = self.stats.as_deref_mut() {
                stats.applied.components = stats.applied.components.saturating_add(1);
                *stats
                    .component_hits
                    .entry(original_tag.to_string())
                    .or_insert(0) += 1;
            }
            return Some(target.clone());
        }
        if let Some(stats) = self.stats.as_deref_mut() {
            stats.record_unmapped_if_pascal_case(original_tag);
        }
        None
    }

    /// Two-tier `[mappings.attributes]` lookup: scoped `(original_tag, attr_lower)` first,
    /// then global `attr_lower`. Returns `Some("")` to drop, `Some(new_name)` to rename,
    /// or `None` to keep unchanged.
    pub fn resolve_web_attr(&mut self, original_tag: &str, raw_attr: &str) -> Option<String> {
        let attr_lower = raw_attr.to_ascii_lowercase();
        let scoped_key = (original_tag.to_string(), attr_lower.clone());
        if let Some(target) = self.rules.attributes_scoped.get(&scoped_key) {
            if let Some(stats) = self.stats.as_deref_mut() {
                stats.applied.attributes = stats.applied.attributes.saturating_add(1);
                *stats.attribute_scoped_hits.entry(scoped_key).or_insert(0) += 1;
            }
            return Some(target.clone());
        }
        if let Some(target) = self.rules.attributes_global.get(&attr_lower) {
            if let Some(stats) = self.stats.as_deref_mut() {
                stats.applied.attributes = stats.applied.attributes.saturating_add(1);
                *stats.attribute_global_hits.entry(attr_lower).or_insert(0) += 1;
            }
            return Some(target.clone());
        }
        None
    }

    /// Single-hop ASCII-case-insensitive `[mappings.gui_tags]` lookup.
    pub fn resolve_gui_tag(&mut self, original_tag: &str) -> Option<String> {
        let tag_lower = original_tag.to_ascii_lowercase();
        if let Some(target) = self.rules.gui_tags.get(&tag_lower) {
            if let Some(stats) = self.stats.as_deref_mut() {
                stats.applied.gui_tags = stats.applied.gui_tags.saturating_add(1);
                *stats.gui_tag_hits.entry(tag_lower).or_insert(0) += 1;
            }
            return Some(target.clone());
        }
        if let Some(stats) = self.stats.as_deref_mut() {
            stats.record_unmapped_if_pascal_case(original_tag);
        }
        None
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub config_version: u8,
    /// Target-crate Rust edition (`"2021"` or `"2024"`). Applies strictly to
    /// generated scaffold `Cargo.toml` files, never `rustport` itself.
    pub edition: String,
    pub framework: Option<String>,
    pub copy_assets: Option<bool>,
    pub max_files: Option<usize>,
    pub exclude: Vec<String>,
    pub workspace: Option<WorkspaceConfig>,
    pub workspace_members: BTreeMap<String, MemberConfig>,
    pub mappings: MappingRules,
    pub warnings: Vec<String>,
    /// File the config was loaded from, if any.
    pub path: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            config_version: 1,
            edition: "2021".to_string(),
            framework: None,
            copy_assets: None,
            max_files: None,
            exclude: Vec::new(),
            workspace: None,
            workspace_members: BTreeMap::new(),
            mappings: MappingRules::default(),
            warnings: Vec::new(),
            path: None,
        }
    }
}

impl Config {
    /// Resolve framework under precedence: CLI > member > root > None.
    pub fn effective_framework<'a>(
        &'a self,
        cli_framework: Option<&'a str>,
        member_rel: Option<&str>,
    ) -> Option<&'a str> {
        if let Some(fw) = cli_framework {
            return Some(fw);
        }
        if let Some(rel) = member_rel {
            if let Some(fw) = self
                .workspace_members
                .get(rel)
                .and_then(|m| m.framework.as_deref())
            {
                return Some(fw);
            }
        }
        self.framework.as_deref()
    }

    /// Resolve workspace mode under precedence: CLI > `[workspace].mode` > `Single`.
    pub fn effective_workspace_mode(&self, cli_workspace: Option<bool>) -> WorkspaceMode {
        match cli_workspace {
            Some(true) => WorkspaceMode::Multi,
            Some(false) => WorkspaceMode::Single,
            None => self
                .workspace
                .as_ref()
                .and_then(|w| w.mode)
                .unwrap_or(WorkspaceMode::Single),
        }
    }

    /// Resolve optional explicit crate name override for a workspace member.
    pub fn effective_crate_name(&self, member_rel: &str) -> Option<&str> {
        self.workspace_members
            .get(member_rel)
            .and_then(|m| m.crate_name.as_deref())
    }

    /// Target-crate Rust edition (`"2021"` or `"2024"`).
    pub fn effective_edition(&self) -> &str {
        self.edition.as_str()
    }
}

/// Load config for a source tree. `source_root` should be the canonical
/// source directory. Missing files are fine (empty config).
pub fn load_config(source_root: &Path, no_config: bool) -> Result<Config, SafetyError> {
    if no_config {
        return Ok(Config::default());
    }
    let mut candidates = vec![source_root.join("rustport.toml")];
    if let Ok(cwd) = std::env::current_dir() {
        let cwd_candidate = cwd.join("rustport.toml");
        let same = fs::canonicalize(&cwd_candidate)
            .ok()
            .zip(fs::canonicalize(&candidates[0]).ok())
            .map(|(a, b)| a == b)
            .unwrap_or(false);
        if !same {
            candidates.push(cwd_candidate);
        }
    }
    for candidate in candidates {
        match fs::symlink_metadata(&candidate) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return Err(SafetyError::new(format!(
                        "safety block: rustport.toml must be a regular file, not a symlink ({})",
                        candidate.display()
                    )));
                }
                if meta.len() > MAX_CONFIG_BYTES {
                    return Err(SafetyError::new(format!(
                        "config error: {} exceeds the {MAX_CONFIG_BYTES} byte limit",
                        candidate.display()
                    )));
                }
                let mut file = safety::open_file_nofollow(&candidate)?;
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(
                    &mut std::io::Read::take(&mut file, MAX_CONFIG_BYTES + 1),
                    &mut bytes,
                )
                .map_err(|e| {
                    SafetyError::runtime(format!(
                        "cannot read config ({}): {e}",
                        candidate.display()
                    ))
                })?;
                if bytes.len() as u64 > MAX_CONFIG_BYTES {
                    return Err(SafetyError::new(format!(
                        "config error: {} exceeds the {MAX_CONFIG_BYTES} byte limit",
                        candidate.display()
                    )));
                }
                let text = String::from_utf8(bytes).map_err(|_| {
                    SafetyError::new(format!(
                        "config error: {} is not valid UTF-8",
                        candidate.display()
                    ))
                })?;
                let mut config = parse_config(&text).map_err(|msg| {
                    SafetyError::new(format!("config error: {}: {msg}", candidate.display()))
                })?;
                config.path = Some(candidate);
                return Ok(config);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(SafetyError::runtime(format!(
                    "cannot inspect config ({}): {e}",
                    candidate.display()
                )));
            }
        }
    }
    Ok(Config::default())
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut in_literal = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if in_str {
            if escaped {
                escaped = false;
                continue;
            }
            if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if in_literal {
            if c == '\'' {
                in_literal = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '\'' => in_literal = true,
            '#' => return &line[..i],
            _ => {}
        }
    }
    line
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActiveSection {
    Root,
    Workspace,
    WorkspaceMember(String),
    MappingsComponents,
    MappingsAttributes,
    MappingsGuiTags,
    Unknown(String),
}

impl ActiveSection {
    fn key_prefix(&self) -> String {
        match self {
            Self::Root => String::new(),
            Self::Workspace => "workspace".to_string(),
            Self::WorkspaceMember(rel) => format!("workspace.members.{rel}"),
            Self::MappingsComponents => "mappings.components".to_string(),
            Self::MappingsAttributes => "mappings.attributes".to_string(),
            Self::MappingsGuiTags => "mappings.gui_tags".to_string(),
            Self::Unknown(raw) => raw.clone(),
        }
    }

    fn is_mappings(&self) -> bool {
        matches!(
            self,
            Self::MappingsComponents | Self::MappingsAttributes | Self::MappingsGuiTags
        )
    }
}

/// Normalize a `[workspace.members."<rel_path>"]` key to a canonical POSIX `/`
/// relative path. Rejects traversal (`..`), backslashes, absolute paths,
/// Windows drive letters, trailing slashes, empty segments, and Windows
/// reserved device names.
pub fn normalize_member_key(raw: &str) -> Result<String, String> {
    if raw.is_empty() || raw.len() > 256 {
        return Err(format!("invalid workspace member path '{raw}'"));
    }
    if raw.chars().any(|c| c.is_control()) {
        return Err("workspace member path contains control characters".to_string());
    }
    if raw.contains('\\') {
        return Err(format!(
            "workspace member path must use POSIX '/' separators, not '\\': '{raw}'"
        ));
    }
    if raw.starts_with('/') || raw.ends_with('/') {
        return Err(format!(
            "workspace member path must be a relative path without leading/trailing '/': '{raw}'"
        ));
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Err(format!(
            "workspace member path must not contain a drive letter: '{raw}'"
        ));
    }
    let mut trimmed = raw;
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.ends_with('/') {
        return Err(format!("invalid workspace member path '{raw}'"));
    }
    let mut segs = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.ends_with(' ') || seg.ends_with('.') {
            return Err(format!(
                "workspace member path contains invalid segment '{seg}': '{raw}'"
            ));
        }
        if is_windows_reserved_name(seg) {
            return Err(format!(
                "workspace member path contains reserved segment '{seg}': '{raw}'"
            ));
        }
        segs.push(seg);
    }
    Ok(segs.join("/"))
}

fn is_windows_reserved_name(seg: &str) -> bool {
    let stem = seg
        .split('.')
        .next()
        .unwrap_or(seg)
        .trim_end_matches([' ', '.'])
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Validate a Cargo crate identifier specified in `rustport.toml` (`crate_name`
/// or `shared_crate`).
pub fn validate_crate_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 64 {
        return Err(format!("invalid crate name '{name}'"));
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap_or('\0');
    if !first.is_ascii_alphabetic() {
        return Err(format!(
            "crate name must start with an ASCII letter: '{name}'"
        ));
    }
    if name.ends_with('_') || name.ends_with('-') {
        return Err(format!(
            "crate name must not end with '_' or '-': '{name}'"
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!(
            "crate name may only contain ASCII letters, digits, '_' or '-': '{name}'"
        ));
    }
    if is_windows_reserved_name(name) {
        return Err(format!("crate name '{name}' is a reserved OS name"));
    }
    let normalized = name.replace('-', "_");
    if crate::safety::is_rust_reserved_ident(&normalized)
        || crate::safety::is_rust_reserved_ident(&normalized.to_ascii_lowercase())
    {
        return Err(format!("crate name '{name}' is a reserved Rust keyword"));
    }
    Ok(())
}

/// Parse a TOML section header inner text (without outer `[...]`).
fn parse_section_header(inner: &str) -> Result<ActiveSection, String> {
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return Err("empty section header".to_string());
    }
    if trimmed == "workspace" {
        return Ok(ActiveSection::Workspace);
    }
    if let Some(rest) = trimmed.strip_prefix("workspace.members.") {
        let rest = rest.trim();
        let raw_key = if rest.starts_with('"') || rest.starts_with('\'') {
            parse_string(rest)
                .ok_or_else(|| format!("malformed workspace.members key '{rest}'"))?
        } else {
            if rest.is_empty()
                || !rest
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(format!(
                    "unquoted workspace.members key must be simple ASCII identifier (quote paths containing '/'): '{rest}'"
                ));
            }
            rest.to_string()
        };
        let norm = normalize_member_key(&raw_key)?;
        return Ok(ActiveSection::WorkspaceMember(norm));
    }
    if trimmed == "workspace.members" {
        return Err(
            "table [workspace.members] requires a member path, e.g. [workspace.members.\"apps/web\"]"
                .to_string(),
        );
    }
    if trimmed == "mappings.components" {
        return Ok(ActiveSection::MappingsComponents);
    }
    if trimmed == "mappings.attributes" {
        return Ok(ActiveSection::MappingsAttributes);
    }
    if trimmed == "mappings.gui_tags" {
        return Ok(ActiveSection::MappingsGuiTags);
    }
    Ok(ActiveSection::Unknown(trimmed.to_string()))
}

/// Parse the supported TOML subset (v1 and v2). Errors are plain messages; the
/// caller adds the file path and maps them to exit 2.
pub fn parse_config(text: &str) -> Result<Config, String> {
    if text.len() as u64 > MAX_CONFIG_BYTES {
        return Err(format!("file exceeds the {MAX_CONFIG_BYTES} byte limit"));
    }
    // Join multiline arrays into logical lines first.
    let mut logical: Vec<(usize, String)> = Vec::new();
    let mut pending: Option<(usize, String)> = None;
    for (idx, raw) in text.lines().enumerate() {
        if idx >= MAX_CONFIG_LINES {
            return Err(format!("more than {MAX_CONFIG_LINES} lines"));
        }
        let line = strip_comment(raw).trim().to_string();
        match &mut pending {
            Some((_, buf)) => {
                buf.push(' ');
                buf.push_str(&line);
                if has_unquoted_char(&line, ']') {
                    if let Some(entry) = pending.take() {
                        logical.push(entry);
                    }
                }
            }
            None => {
                if line
                    .split_once('=')
                    .map(|(k, _)| k.trim() == "exclude")
                    .unwrap_or(false)
                    && has_unquoted_char(&line, '[')
                    && !has_unquoted_char(&line, ']')
                {
                    pending = Some((idx + 1, line));
                } else {
                    logical.push((idx + 1, line));
                }
            }
        }
    }
    if pending.is_some() {
        return Err("unterminated exclude array".to_string());
    }

    let mut config = Config::default();
    let mut section = ActiveSection::Root;
    let mut seen_headers: HashSet<String> = HashSet::new();
    let mut seen_keys: HashSet<String> = HashSet::new();

    for (lineno, line) in logical {
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') || line.len() < 3 || line.starts_with("[[") {
                return Err(format!("line {lineno}: malformed section header"));
            }
            let inner = &line[1..line.len() - 1];
            let parsed = parse_section_header(inner)
                .map_err(|msg| format!("line {lineno}: {msg}"))?;
            let canon_hdr = match &parsed {
                ActiveSection::Root => String::new(),
                ActiveSection::Workspace => "workspace".to_string(),
                ActiveSection::WorkspaceMember(rel) => {
                    format!("workspace.members:{}", rel.to_ascii_lowercase())
                }
                ActiveSection::MappingsComponents => "mappings.components".to_string(),
                ActiveSection::MappingsAttributes => "mappings.attributes".to_string(),
                ActiveSection::MappingsGuiTags => "mappings.gui_tags".to_string(),
                ActiveSection::Unknown(raw) => format!("unknown:{raw}"),
            };
            if !seen_headers.insert(canon_hdr) {
                return Err(format!(
                    "line {lineno}: duplicate table header [{}]",
                    inner.trim()
                ));
            }
            match &parsed {
                ActiveSection::Workspace => {
                    if config.workspace.is_none() {
                        config.workspace = Some(WorkspaceConfig::default());
                    }
                }
                ActiveSection::WorkspaceMember(rel) => {
                    if config.workspace_members.len() >= MAX_WORKSPACE_MEMBER_CONFIGS {
                        return Err(format!(
                            "line {lineno}: more than {MAX_WORKSPACE_MEMBER_CONFIGS} [workspace.members.*] tables"
                        ));
                    }
                    config.workspace_members.entry(rel.clone()).or_default();
                }
                ActiveSection::Unknown(raw) => {
                    config
                        .warnings
                        .push(format!("unknown config section [{raw}] ignored"));
                }
                ActiveSection::Root
                | ActiveSection::MappingsComponents
                | ActiveSection::MappingsAttributes
                | ActiveSection::MappingsGuiTags => {}
            }
            section = parsed;
            continue;
        }
        if section.is_mappings() {
            let Some(eq) = find_unquoted_eq(&line) else {
                return Err(format!("line {lineno}: expected key = value"));
            };
            let raw_lhs = line[..eq].trim();
            let raw_rhs = line[eq + 1..].trim();
            let key = parse_mapping_key(raw_lhs)
                .map_err(|msg| format!("line {lineno}: {msg}"))?;
            let val = parse_string(raw_rhs)
                .ok_or_else(|| format!("line {lineno}: mapping value must be a quoted string"))?;
            validate_mapping_entry_bounds(&key, &val)
                .map_err(|msg| format!("line {lineno}: {msg}"))?;
            if config.mappings.total_entries() >= MAX_MAPPING_ENTRIES {
                return Err(format!(
                    "line {lineno}: mappings exceed maximum of {MAX_MAPPING_ENTRIES} entries across [mappings.*]"
                ));
            }
            match &section {
                ActiveSection::MappingsComponents => {
                    validate_component_source_tag(&key)
                        .map_err(|msg| format!("line {lineno}: {msg}"))?;
                    if is_forbidden_mapping_tag(&key) {
                        return Err(format!(
                            "line {lineno}: forbidden source tag '{key}' in [mappings.components]"
                        ));
                    }
                    validate_web_target_tag(&val)
                        .map_err(|msg| format!("line {lineno}: {msg}"))?;
                    if config.mappings.components.contains_key(&key) {
                        return Err(format!(
                            "line {lineno}: duplicate [mappings.components] key '{key}'"
                        ));
                    }
                    config.mappings.components.insert(key, val);
                }
                ActiveSection::MappingsAttributes => {
                    if !val.is_empty() {
                        validate_attr_segment(&val)
                            .map_err(|msg| format!("line {lineno}: invalid target attribute: {msg}"))?;
                    }
                    let dot_count = key.chars().filter(|&c| c == '.').count();
                    match dot_count {
                        0 => {
                            validate_attr_segment(&key)
                                .map_err(|msg| format!("line {lineno}: {msg}"))?;
                            let canon = key.to_ascii_lowercase();
                            if config.mappings.attributes_global.contains_key(&canon) {
                                return Err(format!(
                                    "line {lineno}: duplicate [mappings.attributes] key '{key}' (canonicalizes to '{canon}')"
                                ));
                            }
                            config.mappings.attributes_global.insert(canon, val);
                        }
                        1 => {
                            let (comp, attr) = key.split_once('.').unwrap();
                            validate_scoped_component_prefix(comp)
                                .map_err(|msg| format!("line {lineno}: {msg}"))?;
                            validate_attr_segment(attr)
                                .map_err(|msg| format!("line {lineno}: {msg}"))?;
                            let attr_lower = attr.to_ascii_lowercase();
                            let canon = (comp.to_string(), attr_lower.clone());
                            if config.mappings.attributes_scoped.contains_key(&canon) {
                                return Err(format!(
                                    "line {lineno}: duplicate [mappings.attributes] key '{key}' (canonicalizes to '{comp}.{attr_lower}')"
                                ));
                            }
                            config.mappings.attributes_scoped.insert(canon, val);
                        }
                        _ => {
                            return Err(format!(
                                "line {lineno}: invalid [mappings.attributes] key '{key}': expected exact 'Component.attr' with a single '.' or global 'attr'"
                            ));
                        }
                    }
                }
                ActiveSection::MappingsGuiTags => {
                    validate_component_source_tag(&key)
                        .map_err(|msg| format!("line {lineno}: {msg}"))?;
                    if is_forbidden_mapping_tag(&key) {
                        return Err(format!(
                            "line {lineno}: forbidden [mappings.gui_tags] source tag '{key}'"
                        ));
                    }
                    if !GUI_TAG_ALLOWLIST.contains(&val.as_str()) {
                        return Err(format!(
                            "line {lineno}: invalid [mappings.gui_tags] target '{val}' (must be one of the 26 allowed ASCII-lowercase semantic tags)"
                        ));
                    }
                    let canon = key.to_ascii_lowercase();
                    if config.mappings.gui_tags.contains_key(&canon) {
                        return Err(format!(
                            "line {lineno}: duplicate [mappings.gui_tags] key '{key}' (canonicalizes to '{canon}')"
                        ));
                    }
                    config.mappings.gui_tags.insert(canon, val);
                }
                _ => unreachable!(),
            }
            continue;
        }

        let Some(eq) = line.find('=') else {
            return Err(format!("line {lineno}: expected key = value"));
        };
        let key = line[..eq].trim().trim_matches('"').trim_matches('\'').to_string();
        let value = line[eq + 1..].trim().to_string();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("line {lineno}: invalid key '{key}'"));
        }

        let sec_prefix = section.key_prefix();
        let full_key = if sec_prefix.is_empty() {
            key.clone()
        } else {
            format!("{sec_prefix}.{key}")
        };

        let known = match &section {
            ActiveSection::Root => matches!(
                key.as_str(),
                "config_version" | "edition" | "framework" | "copy_assets" | "max_files" | "exclude"
            ),
            ActiveSection::Workspace => matches!(key.as_str(), "mode" | "shared_crate"),
            ActiveSection::WorkspaceMember(_) => matches!(key.as_str(), "framework" | "crate_name"),
            ActiveSection::MappingsComponents
            | ActiveSection::MappingsAttributes
            | ActiveSection::MappingsGuiTags => unreachable!(),
            ActiveSection::Unknown(_) => false,
        };
        if !known {
            let warning = format!("unknown config key '{full_key}' ignored");
            if !config.warnings.contains(&warning) {
                config.warnings.push(warning);
            }
            continue;
        }
        if !seen_keys.insert(full_key.clone()) {
            return Err(format!("line {lineno}: duplicate key '{full_key}'"));
        }

        match &section {
            ActiveSection::Root => match key.as_str() {
                "config_version" => {
                    let v: u8 = value.parse().map_err(|_| {
                        format!("line {lineno}: config_version must be integer 1 or 2")
                    })?;
                    if v != 1 && v != 2 {
                        return Err(format!(
                            "line {lineno}: unsupported config_version {v} (expected 1 or 2)"
                        ));
                    }
                    config.config_version = v;
                }
                "edition" => {
                    let v = parse_string(&value)
                        .ok_or_else(|| format!("line {lineno}: edition must be a string"))?;
                    if v != "2021" && v != "2024" {
                        return Err(format!(
                            "line {lineno}: unsupported edition '{v}' (expected \"2021\" or \"2024\")"
                        ));
                    }
                    if v == "2024" {
                        let note = "config edition = \"2024\" targets Rust 2024 for generated crates (requires rustc >= 1.85)".to_string();
                        if !config.warnings.contains(&note) {
                            config.warnings.push(note);
                        }
                    }
                    config.edition = v;
                }
                "framework" => {
                    let v = parse_string(&value)
                        .ok_or_else(|| format!("line {lineno}: framework must be a string"))?;
                    if v.is_empty() || v.len() > 64 || v.chars().any(|c| c.is_control()) {
                        return Err(format!("line {lineno}: invalid framework value"));
                    }
                    config.framework = Some(v);
                }
                "copy_assets" => {
                    config.copy_assets = Some(match value.as_str() {
                        "true" => true,
                        "false" => false,
                        _ => {
                            return Err(format!("line {lineno}: copy_assets must be true or false"))
                        }
                    });
                }
                "max_files" => {
                    let cleaned: String = value.chars().filter(|c| *c != '_').collect();
                    let n: usize = cleaned.parse().map_err(|_| {
                        format!("line {lineno}: max_files must be a positive integer")
                    })?;
                    if n == 0 || n > MAX_MAX_FILES {
                        return Err(format!(
                            "line {lineno}: max_files must be between 1 and {MAX_MAX_FILES}"
                        ));
                    }
                    config.max_files = Some(n);
                }
                "exclude" => {
                    config.exclude = parse_string_array(&value).ok_or_else(|| {
                        format!("line {lineno}: exclude must be an array of strings")
                    })?;
                    if config.exclude.len() > MAX_EXCLUDE_ENTRIES {
                        return Err(format!(
                            "line {lineno}: exclude has more than {MAX_EXCLUDE_ENTRIES} entries"
                        ));
                    }
                    for pattern in &config.exclude {
                        validate_exclude_pattern(pattern)
                            .map_err(|msg| format!("line {lineno}: {msg}"))?;
                    }
                }
                _ => unreachable!(),
            },
            ActiveSection::Workspace => {
                let ws = config.workspace.get_or_insert_with(WorkspaceConfig::default);
                match key.as_str() {
                    "mode" => {
                        let v = parse_string(&value)
                            .ok_or_else(|| format!("line {lineno}: workspace.mode must be a string"))?;
                        ws.mode = Some(match v.as_str() {
                            "single" => WorkspaceMode::Single,
                            "multi" => WorkspaceMode::Multi,
                            _ => {
                                return Err(format!(
                                    "line {lineno}: invalid workspace.mode '{v}' (expected \"single\" or \"multi\")"
                                ))
                            }
                        });
                    }
                    "shared_crate" => {
                        let v = parse_string(&value).ok_or_else(|| {
                            format!("line {lineno}: workspace.shared_crate must be a string")
                        })?;
                        validate_crate_name(&v)
                            .map_err(|msg| format!("line {lineno}: {msg}"))?;
                        ws.shared_crate = Some(v);
                    }
                    _ => unreachable!(),
                }
            }
            ActiveSection::WorkspaceMember(rel) => {
                let member = config.workspace_members.entry(rel.clone()).or_default();
                match key.as_str() {
                    "framework" => {
                        let v = parse_string(&value).ok_or_else(|| {
                            format!("line {lineno}: member framework must be a string")
                        })?;
                        if v.is_empty() || v.len() > 64 || v.chars().any(|c| c.is_control()) {
                            return Err(format!("line {lineno}: invalid framework value"));
                        }
                        member.framework = Some(v);
                    }
                    "crate_name" => {
                        let v = parse_string(&value).ok_or_else(|| {
                            format!("line {lineno}: member crate_name must be a string")
                        })?;
                        validate_crate_name(&v)
                            .map_err(|msg| format!("line {lineno}: {msg}"))?;
                        member.crate_name = Some(v);
                    }
                    _ => unreachable!(),
                }
            }
            ActiveSection::MappingsComponents
            | ActiveSection::MappingsAttributes
            | ActiveSection::MappingsGuiTags
            | ActiveSection::Unknown(_) => unreachable!(),
        }
    }
    if !config.mappings.is_empty() && config.config_version < 2 {
        config.warnings.push(
            "custom [mappings.*] tables require config_version = 2; set config_version = 2 in rustport.toml"
                .to_string(),
        );
    }
    Ok(config)
}

fn find_unquoted_eq(s: &str) -> Option<usize> {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        if ch == '"' {
            in_double = true;
        } else if ch == '\'' {
            in_single = true;
        } else if ch == '=' {
            return Some(idx);
        }
    }
    None
}

fn contains_disallowed_mapping_char(s: &str) -> bool {
    s.chars()
        .any(|c| crate::safety::is_control_or_bidi(c) || c == '\u{2060}')
}

fn parse_mapping_key(raw_lhs: &str) -> Result<String, String> {
    if raw_lhs.is_empty() {
        return Err("empty mapping key".to_string());
    }
    if raw_lhs.starts_with('"') || raw_lhs.starts_with('\'') {
        parse_string(raw_lhs).ok_or_else(|| format!("malformed quoted mapping key '{raw_lhs}'"))
    } else if raw_lhs
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        Ok(raw_lhs.to_string())
    } else {
        Err(format!(
            "unquoted mapping key '{raw_lhs}' may only contain ASCII letters, digits, '_' or '-' (quote keys containing '.', ':', or '=')"
        ))
    }
}

fn validate_mapping_entry_bounds(key: &str, val: &str) -> Result<(), String> {
    if key.is_empty() || key.chars().count() > MAX_MAPPING_KEY_CHARS {
        return Err(format!(
            "mapping key length must be between 1 and {MAX_MAPPING_KEY_CHARS} characters"
        ));
    }
    if val.chars().count() > MAX_MAPPING_VALUE_CHARS {
        return Err(format!(
            "mapping value length must be at most {MAX_MAPPING_VALUE_CHARS} characters"
        ));
    }
    if contains_disallowed_mapping_char(key) || contains_disallowed_mapping_char(val) {
        return Err(
            "mapping key or value contains disallowed control, BiDi, or zero-width characters"
                .to_string(),
        );
    }
    Ok(())
}

fn is_forbidden_mapping_tag(tag: &str) -> bool {
    FORBIDDEN_MAPPING_TAGS.contains(&tag.to_ascii_lowercase().as_str())
}

fn validate_component_source_tag(tag: &str) -> Result<(), String> {
    let mut chars = tag.chars();
    let Some(first) = chars.next() else {
        return Err("empty component tag".to_string());
    };
    if !first.is_ascii_alphabetic() {
        return Err(format!("component tag must start with an ASCII letter: '{tag}'"));
    }
    if !tag
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
    {
        return Err(format!("invalid component tag '{tag}'"));
    }
    Ok(())
}

fn validate_scoped_component_prefix(comp: &str) -> Result<(), String> {
    let mut chars = comp.chars();
    let Some(first) = chars.next() else {
        return Err("empty scoped component prefix in [mappings.attributes]".to_string());
    };
    if !first.is_ascii_alphabetic() {
        return Err(format!(
            "scoped component prefix must start with an ASCII letter: '{comp}'"
        ));
    }
    if !comp
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':'))
    {
        return Err(format!("invalid scoped component prefix '{comp}'"));
    }
    Ok(())
}

fn validate_web_target_tag(tag: &str) -> Result<(), String> {
    let mut chars = tag.chars();
    let Some(first) = chars.next() else {
        return Err("target web tag cannot be empty".to_string());
    };
    if !first.is_ascii_alphabetic() {
        return Err(format!("target web tag must start with an ASCII letter: '{tag}'"));
    }
    if !tag
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!("invalid target web tag '{tag}'"));
    }
    if is_forbidden_mapping_tag(tag) {
        return Err(format!("forbidden target web tag '{tag}'"));
    }
    Ok(())
}

fn validate_attr_segment(attr: &str) -> Result<(), String> {
    let mut chars = attr.chars();
    let Some(first) = chars.next() else {
        return Err("attribute name cannot be empty".to_string());
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(format!(
            "attribute name must start with an ASCII letter or '_': '{attr}'"
        ));
    }
    if !attr
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_'))
    {
        return Err(format!("invalid attribute name '{attr}'"));
    }
    Ok(())
}

fn parse_string(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(rest) = value.strip_prefix('\'') {
        let end = rest.find('\'')?;
        if !rest[end + 1..].trim().is_empty() {
            return None;
        }
        return Some(rest[..end].to_string());
    }
    let rest = value.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars().peekable();
    loop {
        match chars.next()? {
            '"' => {
                if chars.collect::<String>().trim().is_empty() {
                    return Some(out);
                }
                return None;
            }
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if hex.len() != 4 {
                        return None;
                    }
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                _ => return None,
            },
            c if (c as u32) < 0x20 => return None,
            c => out.push(c),
        }
    }
}

fn parse_string_array(value: &str) -> Option<Vec<String>> {
    let inner = value.trim().strip_prefix('[')?.strip_suffix(']')?.trim();
    if inner.is_empty() {
        return Some(Vec::new());
    }
    // Split on commas outside strings.
    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_str = false;
    let mut in_literal = false;
    let mut escaped = false;
    for c in inner.chars() {
        if in_str {
            current.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if in_literal {
            current.push(c);
            if c == '\'' {
                in_literal = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                current.push(c);
            }
            '\'' => {
                in_literal = true;
                current.push(c);
            }
            ',' => {
                items.push(current.trim().to_string());
                current = String::new();
            }
            _ => current.push(c),
        }
    }
    if in_str || in_literal {
        return None;
    }
    let last = current.trim().to_string();
    if !last.is_empty() {
        items.push(last);
    }
    items.iter().map(|item| parse_string(item)).collect()
}

/// Exclude patterns are relative globs. Absolute paths, drive letters,
/// UNC prefixes, and `..` segments are rejected so a config cannot point
/// exclusion (or confusion) outside the source tree.
pub fn validate_exclude_pattern(pattern: &str) -> Result<(), String> {
    if pattern.is_empty() || pattern.chars().count() > MAX_PATTERN_CHARS {
        return Err(format!("invalid exclude pattern '{pattern}'"));
    }
    if pattern.chars().any(|c| c.is_control()) {
        return Err("exclude pattern contains control characters".to_string());
    }
    let normalized = pattern.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("exclude pattern must be relative: '{pattern}'"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Err(format!("exclude pattern must be relative: '{pattern}'"));
    }
    if normalized.split('/').any(|seg| seg == "..") {
        return Err(format!("exclude pattern must not contain '..': '{pattern}'"));
    }
    if normalized.matches("**").count() > 4 {
        return Err(format!("exclude pattern has too many '**': '{pattern}'"));
    }
    Ok(())
}

/// True when source-relative `rel` (forward slashes) matches any exclude
/// pattern. Patterns without a slash match the basename at any depth;
/// a pattern also matches everything under a matched directory prefix.
pub fn is_excluded(rel: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pattern| {
        let pat = pattern.replace('\\', "/");
        let pat = pat.strip_prefix("./").unwrap_or(&pat);
        let pat = pat.trim_end_matches('/');
        if pat.is_empty() {
            return false;
        }
        if !pat.contains('/') {
            let base = rel.rsplit('/').next().unwrap_or(rel);
            return glob_match(pat, base) || glob_match(pat, rel);
        }
        if glob_match(pat, rel) {
            return true;
        }
        // Directory prefix: pattern "src/gen" excludes "src/gen/a.ts".
        let mut prefix = String::new();
        for (i, seg) in rel.split('/').enumerate() {
            if i > 0 {
                prefix.push('/');
            }
            prefix.push_str(seg);
            if glob_match(pat, &prefix) {
                return true;
            }
        }
        false
    })
}

/// Glob match: `*` within a segment, `?` one non-slash character,
/// `**` across segments. Dynamic programming, so hostile patterns
/// cannot cause exponential backtracking.
fn has_unquoted_char(s: &str, target: char) -> bool {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for ch in s.chars() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
            continue;
        }
        if in_single {
            if ch == '\'' {
                in_single = false;
            }
            continue;
        }
        if ch == '"' {
            in_double = true;
        } else if ch == '\'' {
            in_single = true;
        } else if ch == target {
            return true;
        }
    }
    false
}

pub fn glob_match(pattern: &str, text: &str) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum Tok {
        Char(char),
        AnyOne,
        Star,
        DoubleStar,
        DoubleStarSlash,
    }
    let pchars: Vec<char> = pattern.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < pchars.len() {
        match pchars[i] {
            '*' if pchars.get(i + 1) == Some(&'*') => {
                i += 2;
                if pchars.get(i) == Some(&'/') {
                    i += 1;
                    toks.push(Tok::DoubleStarSlash);
                } else {
                    toks.push(Tok::DoubleStar);
                }
            }
            '*' => {
                toks.push(Tok::Star);
                i += 1;
            }
            '?' => {
                toks.push(Tok::AnyOne);
                i += 1;
            }
            c => {
                toks.push(Tok::Char(c));
                i += 1;
            }
        }
    }
    let t: Vec<char> = text.chars().collect();
    // dp[ti][pi]
    let mut dp = vec![vec![false; toks.len() + 1]; t.len() + 1];
    dp[t.len()][toks.len()] = true;
    for ti in (0..=t.len()).rev() {
        for pi in (0..toks.len()).rev() {
            dp[ti][pi] = match toks[pi] {
                Tok::Char(c) => ti < t.len() && t[ti] == c && dp[ti + 1][pi + 1],
                Tok::AnyOne => ti < t.len() && t[ti] != '/' && dp[ti + 1][pi + 1],
                Tok::Star => {
                    dp[ti][pi + 1] || (ti < t.len() && t[ti] != '/' && dp[ti + 1][pi])
                }
                Tok::DoubleStar => dp[ti][pi + 1] || (ti < t.len() && dp[ti + 1][pi]),
                Tok::DoubleStarSlash => {
                    // "**/" matches zero or more complete directory segments:
                    // it may finish only at start-of-string or right after '/'.
                    let at_boundary = ti == 0 || t[ti - 1] == '/';
                    (at_boundary && dp[ti][pi + 1]) || (ti < t.len() && dp[ti + 1][pi])
                }
            };
        }
    }
    dp[0][0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_keys_and_warns_unknown() {
        let cfg = parse_config(
            "# comment\nframework = \"leptos\"\ncopy_assets = true\nmax_files = 1234\nexclude = [\"dist/**\", '*.log', \"src/gen\"]\nunknown_key = 1\n[extra]\nfoo = \"bar\"\n",
        )
        .unwrap();
        assert_eq!(cfg.framework.as_deref(), Some("leptos"));
        assert_eq!(cfg.copy_assets, Some(true));
        assert_eq!(cfg.max_files, Some(1234));
        assert_eq!(cfg.exclude.len(), 3);
        assert_eq!(cfg.config_version, 1);
        assert_eq!(cfg.edition, "2021");
        assert!(cfg.warnings.iter().any(|w| w.contains("unknown_key")), "{:?}", cfg.warnings);
        assert!(cfg.warnings.iter().any(|w| w.contains("extra")), "{:?}", cfg.warnings);
    }

    #[test]
    fn v1_config_produces_zero_warnings() {
        let cfg = parse_config(
            "framework = \"dioxus\"\ncopy_assets = false\nmax_files = 500\nexclude = [\"dist/**\"]\n",
        )
        .unwrap();
        assert_eq!(cfg.config_version, 1);
        assert_eq!(cfg.edition, "2021");
        assert_eq!(cfg.effective_workspace_mode(None), WorkspaceMode::Single);
        assert!(cfg.warnings.is_empty(), "v1 must produce zero warnings: {:?}", cfg.warnings);
    }

    #[test]
    fn v2_config_workspace_members_edition_and_precedence() {
        let cfg = parse_config(
            r#"
config_version = 2
edition = "2024" # target crate edition
framework = "dioxus"
exclude = ["foo#bar/**"] # hash inside quotes must survive

[workspace]
mode = "multi"
shared_crate = "core_shared"

[workspace.members."./apps/web"]
framework = "leptos"
crate_name = "web_ui"

[workspace.members.'apps/api']
framework = "axum"
unknown_member_opt = true
"#,
        )
        .unwrap();
        assert_eq!(cfg.config_version, 2);
        assert_eq!(cfg.edition, "2024");
        assert_eq!(cfg.exclude, vec!["foo#bar/**"]);
        assert_eq!(
            cfg.workspace,
            Some(WorkspaceConfig {
                mode: Some(WorkspaceMode::Multi),
                shared_crate: Some("core_shared".to_string()),
            })
        );
        assert_eq!(cfg.workspace_members.len(), 2);
        assert_eq!(
            cfg.workspace_members.get("apps/web"),
            Some(&MemberConfig {
                framework: Some("leptos".to_string()),
                crate_name: Some("web_ui".to_string()),
            })
        );
        assert_eq!(cfg.effective_crate_name("apps/web"), Some("web_ui"));
        assert_eq!(cfg.effective_framework(Some("yew"), Some("apps/web")), Some("yew"));
        assert_eq!(cfg.effective_framework(None, Some("apps/web")), Some("leptos"));
        assert_eq!(cfg.effective_framework(None, Some("packages/shared")), Some("dioxus"));
        assert_eq!(cfg.effective_workspace_mode(None), WorkspaceMode::Multi);
        assert_eq!(cfg.effective_workspace_mode(Some(false)), WorkspaceMode::Single);
        assert!(cfg.warnings.iter().any(|w| w.contains("2024") && w.contains("1.85")));
        assert!(cfg.warnings.iter().any(|w| w.contains("unknown_member_opt")));
    }

    #[test]
    fn v2_rejects_invalid_headers_traversal_duplicates_and_bad_values() {
        for bad in [
            "config_version = 3",
            "config_version = \"2\"",
            "edition = \"2018\"",
            "edition = 2024",
            "[workspace]\nmode = \"auto\"",
            "[workspace]\nshared_crate = \"123bad\"",
            "[workspace]\nshared_crate = \"fn\"",
            "[workspace]\nmode = \"multi\"\n[workspace]\nshared_crate = \"a\"",
            "[workspace.members.\"../escape\"]\nframework = \"axum\"",
            "[workspace.members.\"apps\\\\web\"]\nframework = \"dioxus\"",
            "[workspace.members.\"/abs/web\"]\nframework = \"dioxus\"",
            "[workspace.members.\"C:/web\"]\nframework = \"dioxus\"",
            "[workspace.members.\"apps/web/\"]\nframework = \"dioxus\"",
            "[workspace.members.\"apps/CON\"]\nframework = \"dioxus\"",
            "[workspace.members.\"apps/web\"]\nframework = \"dioxus\"\n[workspace.members.\"./apps/web\"]\nframework = \"leptos\"",
            "[workspace.members.\"apps/web\"]\ncrate_name = \"bad/name\"",
            "[workspace.members]\nframework = \"dioxus\"",
        ] {
            assert!(parse_config(bad).is_err(), "expected error for:\n{bad}");
        }
    }

    #[test]
    fn multiline_exclude_array() {
        let cfg = parse_config("exclude = [\n  \"a/**\",\n  \"b.log\",\n]\n").unwrap();
        assert_eq!(cfg.exclude, vec!["a/**", "b.log"]);
    }

    #[test]
    fn malformed_and_hostile_configs_rejected() {
        for bad in [
            "framework = leptos",
            "framework = \"a\"\nframework = \"b\"",
            "copy_assets = yes",
            "max_files = 0",
            "max_files = -5",
            "max_files = 99999999999999999999",
            "exclude = \"dist\"",
            "exclude = [\"../outside\"]",
            "exclude = [\"/etc/**\"]",
            "exclude = [\"C:\\\\Windows\"]",
            "exclude = [\"\\\\\\\\server\\\\share\"]",
            "not a config line",
            "framework = \"unterminated",
            "exclude = [\"a\", 42]",
        ] {
            assert!(parse_config(bad).is_err(), "{bad}");
        }
        let huge = format!("framework = \"{}\"\n", "x".repeat(70 * 1024));
        assert!(parse_config(&huge).is_err());
        let many: Vec<String> = (0..300).map(|i| format!("\"f{i}.log\"")).collect();
        assert!(parse_config(&format!("exclude = [{}]", many.join(","))).is_err());
    }

    #[test]
    fn exclude_glob_semantics() {
        let pats = vec![
            "*.log".to_string(),
            "src/gen".to_string(),
            "docs/**/*.tmp".to_string(),
            "build/**".to_string(),
        ];
        assert!(is_excluded("a/b/c.log", &pats));
        assert!(is_excluded("src/gen/page.tsx", &pats));
        assert!(is_excluded("docs/x.tmp", &pats));
        assert!(is_excluded("docs/a/b/x.tmp", &pats));
        assert!(is_excluded("build/out.js", &pats));
        assert!(!is_excluded("src/app.tsx", &pats));
        assert!(!is_excluded("docs/x.md", &pats));
        assert!(glob_match("src/*.tsx", "src/App.tsx"));
        assert!(!glob_match("src/*.tsx", "src/deep/App.tsx"));
        assert!(glob_match("**/*.png", "logo.png"));
        // Hostile pattern cannot hang the matcher.
        assert!(!glob_match("**/**/**/**/x", &"a/".repeat(200)));
    }

    #[test]
    fn mutated_glob_match_never_panics_and_resists_redos_seeded_lcg() {
        let alphabet: &[char] = &['a', 'b', '/', '\\', '*', '?', '.', '-', '_', '\0', '🦀'];
        let mut seed: u64 = 0x5EED_C0DE_0242;
        let next = |s: &mut u64| -> usize {
            *s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (*s >> 33) as usize
        };

        assert!(glob_match("", ""));
        assert!(!glob_match("", "a"));

        for _ in 0..512 {
            let plen = next(&mut seed) % 36;
            let tlen = next(&mut seed) % 48;
            let pat: String = (0..plen)
                .map(|_| alphabet[next(&mut seed) % alphabet.len()])
                .collect();
            let txt: String = (0..tlen)
                .map(|_| alphabet[next(&mut seed) % alphabet.len()])
                .collect();
            let _ = glob_match(&pat, &txt);
            let _ = is_excluded(&txt, std::slice::from_ref(&pat));
            if !pat.contains('*') && !pat.contains('?') {
                assert!(glob_match(&pat, &pat), "literal self-match failed for {pat:?}");
            }
        }

        // Classic ReDoS wildcard-flood and nested `**/a/**` patterns must finish without panic.
        let redos_pat = format!("{}b", "*a".repeat(24));
        let redos_txt = format!("{}c", "a".repeat(64));
        assert!(!glob_match(&redos_pat, &redos_txt));
        let redos_nested = format!("{}b", "**/a/".repeat(16));
        assert!(!glob_match(&redos_nested, &"a/".repeat(64)));
    }

    #[test]
    fn glob_double_star_slash_respects_segment_boundaries() {
        assert!(glob_match("packages/**/api", "packages/api"));
        assert!(glob_match("packages/**/api", "packages/a/b/api"));
        assert!(!glob_match("packages/**/api", "packages/my_api"));
        assert!(!glob_match("packages/**/api", "packages/fake-api"));
        assert!(glob_match("**/b", "b"));
        assert!(glob_match("**/b", "a/b"));
        assert!(!glob_match("**/b", "xb"));
    }

    #[test]
    fn validate_crate_name_rejects_full_rust_reserved_set_and_case_insensitive_dup_headers() {
        for kw in ["gen", "try", "box", "override", "abstract", "final", "yield", "_", "_fn", "foo_", "foo-"] {
            assert!(
                validate_crate_name(kw).is_err(),
                "expected reserved keyword '{kw}' to be rejected"
            );
        }
        let dup = r#"
config_version = 2
[workspace.members."Apps/Web"]
framework = "dioxus"
[workspace.members."apps/web"]
framework = "leptos"
"#;
        assert!(parse_config(dup).is_err());

        let multiline = r#"
exclude = [
  "dir_with_]bracket/**",
  "dist/**"
]
"#;
        let cfg = parse_config(multiline).unwrap();
        assert_eq!(cfg.exclude.len(), 2);
        assert_eq!(cfg.exclude[0], "dir_with_]bracket/**");
    }

#[test]
    fn rejects_trailing_space_windows_reserved_and_ignores_exclude_prefix_unknown() {
        for bad in [
            "[workspace.members.\"apps/CON \"]\nframework = \"dioxus\"",
            "[workspace.members.\"apps/nul .\"]\nframework = \"dioxus\"",
        ] {
            assert!(parse_config(bad).is_err(), "expected error for: {bad}");
        }
        let cfg = parse_config("exclude_foo = [\"a\"]\n").unwrap();
        assert!(cfg.exclude.is_empty());
        assert!(cfg.warnings.iter().any(|w| w.contains("exclude_foo")));
        let cfg2 = parse_config("exclude_foo = [\n").unwrap();
        assert!(cfg2.warnings.iter().any(|w| w.contains("exclude_foo")));
    }

    #[test]
    fn mappings_parse_quoted_keys_scoped_attrs_gui_tags_and_fingerprint() {
        let cfg = parse_config(
            r#"
config_version = 2
framework = "leptos"

[mappings.components]
UiButton = "button"
"UiLink" = "a"
'Custom.Card' = "section"

[mappings.attributes]
"UiButton.variant" = ""
"UiLink.goTo" = "href"
"xlink:href" = "href"
'v-bind:class' = "class"

[mappings.gui_tags]
UiButton = "button"
CardShell = "section"
"#,
        )
        .unwrap();
        assert!(cfg.warnings.is_empty(), "unexpected warnings: {:?}", cfg.warnings);
        assert_eq!(cfg.mappings.components.get("UiButton").map(String::as_str), Some("button"));
        assert_eq!(cfg.mappings.components.get("UiLink").map(String::as_str), Some("a"));
        assert_eq!(cfg.mappings.components.get("Custom.Card").map(String::as_str), Some("section"));
        assert_eq!(
            cfg.mappings
                .attributes_scoped
                .get(&("UiButton".to_string(), "variant".to_string()))
                .map(String::as_str),
            Some("")
        );
        assert_eq!(
            cfg.mappings
                .attributes_scoped
                .get(&("UiLink".to_string(), "goto".to_string()))
                .map(String::as_str),
            Some("href")
        );
        assert_eq!(
            cfg.mappings.attributes_global.get("xlink:href").map(String::as_str),
            Some("href")
        );
        assert_eq!(
            cfg.mappings.attributes_global.get("v-bind:class").map(String::as_str),
            Some("class")
        );
        assert_eq!(cfg.mappings.gui_tags.get("uibutton").map(String::as_str), Some("button"));
        assert_eq!(cfg.mappings.gui_tags.get("cardshell").map(String::as_str), Some("section"));
        assert_eq!(cfg.mappings.total_entries(), 9);
        assert!(cfg.mappings.fingerprint().is_some());
    }

    #[test]
    fn mappings_quote_aware_eq_split_handles_equals_inside_quoted_lhs() {
        // Quoted LHS containing '=' splits at the unquoted '=' rather than prematurely,
        // then fails cleanly at tag validation (confirming quote-aware split ran first).
        let err = parse_config(
            r#"
config_version = 2
[mappings.components]
"Bad=Key" = "div"
"#,
        )
        .unwrap_err();
        assert!(err.contains("invalid component tag 'Bad=Key'"), "got: {err}");
        assert_eq!(find_unquoted_eq("\"a=b\" = \"c\""), Some(6));
        assert_eq!(find_unquoted_eq("'a=b' = 'c'"), Some(6));
        assert_eq!(find_unquoted_eq("\"a=b\""), None);
    }

    #[test]
    fn mappings_reject_caps_forbidden_tags_bidi_and_canonical_duplicates() {
        // Global 256-entry cap across tables.
        let mut lines = vec!["config_version = 2".to_string(), "[mappings.components]".to_string()];
        for i in 0..=MAX_MAPPING_ENTRIES {
            lines.push(format!("Comp{i} = \"div\""));
        }
        let err = parse_config(&lines.join("\n")).unwrap_err();
        assert!(err.contains("256") && err.contains("line 259"), "got: {err}");

        // 128-char key/value limits.
        let long_key = format!("A{}", "x".repeat(MAX_MAPPING_KEY_CHARS));
        let err = parse_config(&format!(
            "config_version = 2\n[mappings.components]\n{long_key} = \"div\"\n"
        ))
        .unwrap_err();
        assert!(err.contains("128"), "got: {err}");
        let long_val = format!("a{}", "x".repeat(MAX_MAPPING_VALUE_CHARS));
        let err = parse_config(&format!(
            "config_version = 2\n[mappings.components]\nBtn = \"{long_val}\"\n"
        ))
        .unwrap_err();
        assert!(err.contains("128"), "got: {err}");

        // Canonicalized duplicates with line numbers.
        let dup_scoped = "config_version = 2\n[mappings.attributes]\n\"UiButton.rawBody\" = \"data-a\"\n\"UiButton.rawbody\" = \"data-b\"\n";
        let err = parse_config(dup_scoped).unwrap_err();
        assert!(err.contains("line 4") && err.contains("duplicate"), "got: {err}");

        let dup_gui = "config_version = 2\n[mappings.gui_tags]\nUiButton = \"button\"\nuibutton = \"span\"\n";
        let err = parse_config(dup_gui).unwrap_err();
        assert!(err.contains("line 4") && err.contains("duplicate"), "got: {err}");

        // Forbidden tags, invalid allowlist, multi-dot attrs, BiDi/zero-width/control chars.
        for bad in [
            "config_version = 2\n[mappings.components]\nBad = \"script\"\n",
            "config_version = 2\n[mappings.components]\nBad = \"style\"\n",
            "config_version = 2\n[mappings.components]\nBad = \"html\"\n",
            "config_version = 2\n[mappings.gui_tags]\nscript = \"div\"\n",
            "config_version = 2\n[mappings.gui_tags]\nBtn = \"custom-widget\"\n",
            "config_version = 2\n[mappings.attributes]\n\"A.B.c\" = \"d\"\n",
            "config_version = 2\n[mappings.attributes]\n\"*.variant\" = \"\"\n",
            "config_version = 2\n[mappings.components]\n\"Btn\\u202E\" = \"button\"\n",
            "config_version = 2\n[mappings.components]\nBtn = \"but\\u200Bton\"\n",
            "config_version = 2\n[mappings.components]\nBtn = \"button\\n\"\n",
            "config_version = 2\n[mappings.components]\n[mappings.components]\n",
            "config_version = 2\n[mappings.components]\nscript = \"div\"\n",
            "config_version = 2\n[mappings.components]\n\"Btn\u{061C}\" = \"button\"\n",
        ] {
            assert!(parse_config(bad).is_err(), "expected error for:\n{bad}");
        }
    }

    #[test]
    fn mappings_warn_when_config_version_below_2_but_empty_tables_stay_silent() {
        let cfg_v1_with_rules = parse_config(
            r#"
framework = "dioxus"
[mappings.components]
UiButton = "button"
"#,
        )
        .unwrap();
        assert_eq!(cfg_v1_with_rules.config_version, 1);
        assert!(
            cfg_v1_with_rules
                .warnings
                .iter()
                .any(|w| w.contains("config_version = 2")),
            "expected config_version warning, got: {:?}",
            cfg_v1_with_rules.warnings
        );

        let cfg_v1_empty = parse_config(
            r#"
framework = "dioxus"
[mappings.components]
[mappings.attributes]
[mappings.gui_tags]
"#,
        )
        .unwrap();
        assert!(
            cfg_v1_empty.warnings.is_empty(),
            "empty [mappings.*] headers must not warn: {:?}",
            cfg_v1_empty.warnings
        );
    }

    #[test]
    fn readme_mapping_starter_snippets_parse_cleanly() {
        let readme = include_str!("../README.md");
        let mut checked = 0usize;
        let mut rest = readme;
        while let Some(start) = rest.find("```toml") {
            let after_fence = &rest[start + "```toml".len()..];
            let Some(nl) = after_fence.find('\n') else {
                break;
            };
            let body_start = &after_fence[nl + 1..];
            let Some(end) = body_start.find("```") else {
                break;
            };
            let snippet = &body_start[..end];
            if snippet.contains("[mappings.") {
                let cfg = parse_config(snippet).unwrap_or_else(|e| {
                    panic!("README.md [mappings.*] snippet failed to parse: {e}\n---\n{snippet}")
                });
                assert!(
                    cfg.warnings.is_empty(),
                    "README.md [mappings.*] snippet emitted warnings: {:?}\n---\n{snippet}",
                    cfg.warnings
                );
                checked += 1;
            }
            rest = &body_start[end + 3..];
        }
        assert!(checked >= 1, "expected at least one [mappings.*] TOML snippet in README.md");
    }
}
