//! Pure-`std` Tailwind CSS v3/v4 detector, bounded custom token extractor, and
//! Native GUI (`egui` / `iced`) utility compiler.
//!
//! Zero external dependencies, zero `unsafe`, bounded `O(n)` single-pass scans
//! using shared caps from [`crate::safety`].

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path};

use crate::json;
use crate::safety::{
    self, LoweringLoss, LoweringLossCategory, OpaqueSpan, OpaqueSpanKind, OpaqueSpanReason,
    MAX_BLOCK_SCAN_BYTES, MAX_EXTRACTED_ITEMS, MAX_NESTING_DEPTH,
};

/// Maximum unique unmapped/overridden token comments emitted per generated file.
pub const MAX_FILE_LOSS_COMMENTS: usize = 12;
/// Maximum unique sample `LoweringLoss` tokens persisted in `PORTING_MANIFEST.json`.
pub const MAX_MANIFEST_LOSS_SAMPLES: usize = 64;
/// Maximum unique token entries retained in-memory per `LoweringLossCollector`.
const MAX_COLLECTOR_UNIQUE_TOKENS: usize = 256;
/// Maximum UTF-8 byte length stored per loss token string.
const MAX_LOSS_TOKEN_BYTES: usize = 128;
/// Maximum class tokens processed per `compile_classes` invocation.
const MAX_CLASS_TOKENS: usize = MAX_EXTRACTED_ITEMS * 4;
/// Maximum colon-separated variant prefixes per single utility token.
const MAX_VARIANT_PREFIXES: usize = 8;

/// Detected Tailwind CSS major version in a source repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TailwindVersion {
    V3,
    V4,
}

impl TailwindVersion {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::V3 => "v3",
            Self::V4 => "v4",
        }
    }
}

/// Canonical Tailwind responsive breakpoints (pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Breakpoint {
    Sm,
    Md,
    Lg,
    Xl,
    Xl2,
}

impl Breakpoint {
    pub fn min_width_px(self) -> f32 {
        match self {
            Self::Sm => 640.0,
            Self::Md => 768.0,
            Self::Lg => 1024.0,
            Self::Xl => 1280.0,
            Self::Xl2 => 1536.0,
        }
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Self::Sm => "sm",
            Self::Md => "md",
            Self::Lg => "lg",
            Self::Xl => "xl",
            Self::Xl2 => "2xl",
        }
    }

    pub fn from_prefix(s: &str) -> Option<Self> {
        match s {
            "sm" => Some(Self::Sm),
            "md" => Some(Self::Md),
            "lg" => Some(Self::Lg),
            "xl" => Some(Self::Xl),
            "2xl" => Some(Self::Xl2),
            _ => None,
        }
    }
}

/// Interactive pseudo-class variants normalized for native GUI controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InteractiveState {
    Hover,
    Active,
    Focus,
    Disabled,
}

impl InteractiveState {
    pub fn from_prefix(s: &str) -> Option<Self> {
        match s {
            "hover" => Some(Self::Hover),
            "active" => Some(Self::Active),
            "focus" | "focus-visible" => Some(Self::Focus),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

/// Normalized variant prefix stack (`dark:` -> responsive -> interactive).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NormalizedVariant {
    pub dark: bool,
    pub breakpoint: Option<Breakpoint>,
    pub interactive: Option<InteractiveState>,
}

/// Exact sRGB + alpha color value resolved from Tailwind palette, custom token, or hex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn from_rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn with_opacity_pct(self, pct: u8) -> Self {
        let clamped = pct.min(100) as u16;
        let alpha = ((clamped * 255 + 50) / 100) as u8;
        Self { a: alpha, ..self }
    }

    pub fn to_egui_expr(self) -> String {
        if self.a == 255 {
            format!("egui::Color32::from_rgb({}, {}, {})", self.r, self.g, self.b)
        } else {
            format!(
                "egui::Color32::from_rgba_unmultiplied({}, {}, {}, {})",
                self.r, self.g, self.b, self.a
            )
        }
    }

    pub fn to_iced_expr(self) -> String {
        let a = (self.a as f32) / 255.0;
        format!(
            "iced::Color::from_rgba8({}, {}, {}, {:.3})",
            self.r, self.g, self.b, a
        )
    }
}

/// Layout axis for flex/stack containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    Column,
}

/// Cross-axis or main-axis alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// Sizing specification for width/height utilities.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SizeValue {
    Px(f32),
    Full,
    Fraction(u8, u8),
}

/// Scroll direction extracted from `overflow-*` utilities.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScrollAxis {
    #[default]
    None,
    Vertical,
    Horizontal,
    Both,
}

/// Font weight level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontWeight {
    Thin,
    Light,
    Normal,
    Medium,
    SemiBold,
    Bold,
    ExtraBold,
    Black,
}

/// Text alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

/// Four-sided edge spacing (pixels).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Edges {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// Runtime layout override triggered at a responsive breakpoint (`min_width_px`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResponsiveLayoutRule {
    pub breakpoint: Breakpoint,
    pub min_width_px: f32,
    pub direction: Option<FlexDirection>,
    pub grid_cols: Option<u8>,
    pub hidden: Option<bool>,
}

/// Cosmetic style properties (shared by base, `dark:`, and interactive states).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StyleFrame {
    pub bg: Option<Rgba>,
    pub text_color: Option<Rgba>,
    pub border_color: Option<Rgba>,
    pub border_width: Option<f32>,
    pub border_radius: Option<f32>,
    pub opacity: Option<f32>,
    pub font_size: Option<f32>,
    pub font_weight: Option<FontWeight>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub text_align: Option<TextAlign>,
    pub width: Option<SizeValue>,
    pub height: Option<SizeValue>,
    pub min_width: Option<SizeValue>,
    pub max_width: Option<SizeValue>,
    pub gap: Option<f32>,
    pub padding: Edges,
    pub margin: Edges,
}

/// Compiled native GUI style + layout + variant + responsive bundle for an element.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CompiledTailwind {
    pub base: StyleFrame,
    pub dark: StyleFrame,
    pub hover: StyleFrame,
    pub active: StyleFrame,
    pub focus: StyleFrame,
    pub disabled: StyleFrame,
    pub dark_hover: StyleFrame,
    pub dark_active: StyleFrame,
    pub dark_focus: StyleFrame,
    pub dark_disabled: StyleFrame,
    pub is_flex: bool,
    pub direction: Option<FlexDirection>,
    pub flex_wrap: bool,
    pub grid_cols: Option<u8>,
    pub align_items: Option<Align>,
    pub justify_content: Option<Align>,
    pub scroll: ScrollAxis,
    pub hidden: bool,
    pub responsive_rules: Vec<ResponsiveLayoutRule>,
    pub losses: Vec<LoweringLoss>,
}

/// Project-level custom Tailwind tokens extracted from `@theme` and static `tailwind.config.*`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CustomTokenMap {
    pub colors: BTreeMap<String, Rgba>,
    pub spacing: BTreeMap<String, f32>,
    pub opaque_spans: Vec<OpaqueSpan>,
}

fn push_opaque_span(out: &mut CustomTokenMap, span: OpaqueSpan) {
    if out.opaque_spans.len() < MAX_EXTRACTED_ITEMS {
        out.opaque_spans.push(span);
    }
}

/// Deduplicated, memory-bounded collector for `LoweringLoss` across a file or entire project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoweringLossCollector {
    counts: BTreeMap<(LoweringLossCategory, String), usize>,
    category_totals: BTreeMap<LoweringLossCategory, usize>,
    overflow_unique: usize,
}

impl LoweringLossCollector {
    pub fn new() -> Self {
        Self::default()
    }

    fn sanitize_loss_token(token: &str) -> String {
        let cleaned = safety::strip_control_and_bidi(token);
        let limit = cleaned.floor_char_boundary_compat(MAX_LOSS_TOKEN_BYTES);
        cleaned[..limit].to_string()
    }

    fn add_entry(&mut self, category: LoweringLossCategory, token: String, occ: usize) {
        let add = occ.max(1);
        let cat_total = self.category_totals.entry(category).or_insert(0);
        *cat_total = cat_total.saturating_add(add);
        let key = (category, token);
        if let Some(existing) = self.counts.get_mut(&key) {
            *existing = existing.saturating_add(add);
        } else if self.counts.len() < MAX_COLLECTOR_UNIQUE_TOKENS {
            self.counts.insert(key, add);
        } else {
            self.overflow_unique = self.overflow_unique.saturating_add(1);
        }
    }

    pub fn record(&mut self, category: LoweringLossCategory, token: &str) {
        let cleaned = Self::sanitize_loss_token(token);
        self.add_entry(category, cleaned, 1);
    }

    pub fn record_loss(&mut self, loss: &LoweringLoss) {
        let cleaned = Self::sanitize_loss_token(&loss.token);
        self.add_entry(loss.category, cleaned, loss.occurrences.max(1));
    }

    pub fn merge(&mut self, other: &Self) {
        for ((cat, tok), &occ) in &other.counts {
            self.add_entry(*cat, tok.clone(), occ);
        }
        if other.overflow_unique > 0 {
            self.overflow_unique = self.overflow_unique.saturating_add(other.overflow_unique);
        }
        // Account for any overflow occurrences recorded in `other.category_totals`
        // beyond what was present in `other.counts`.
        for (&cat, &other_total) in &other.category_totals {
            let other_in_map: usize = other
                .counts
                .iter()
                .filter(|((c, _), _)| *c == cat)
                .map(|(_, &v)| v)
                .fold(0usize, |a, b| a.saturating_add(b));
            let delta = other_total.saturating_sub(other_in_map);
            if delta > 0 {
                let entry = self.category_totals.entry(cat).or_insert(0);
                *entry = entry.saturating_add(delta);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.total_occurrences() == 0
    }

    pub fn total_occurrences(&self) -> usize {
        self.category_totals
            .values()
            .fold(0usize, |acc, &v| acc.saturating_add(v))
    }

    pub fn unique_count(&self) -> usize {
        self.counts.len().saturating_add(self.overflow_unique)
    }

    pub fn entries(&self) -> Vec<LoweringLoss> {
        self.counts
            .iter()
            .map(|((cat, tok), &occ)| LoweringLoss {
                category: *cat,
                token: tok.clone(),
                occurrences: occ,
            })
            .collect()
    }

    /// Format deduplicated single-line `//` comments capped at `MAX_FILE_LOSS_COMMENTS` (12)
    /// unique tokens plus a `+K more` summary line.
    pub fn format_file_comments(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let total_unique = self.unique_count();
        for ((cat, tok), occ) in self.counts.iter().take(MAX_FILE_LOSS_COMMENTS) {
            let label = match cat {
                LoweringLossCategory::UnmappedToken => "unmapped token",
                LoweringLossCategory::CssEffect => "unmapped css_effect",
                LoweringLossCategory::CosmeticBreakpoint => "unmapped cosmetic_breakpoint",
                LoweringLossCategory::InlineStyle => "unmapped inline_style",
            };
            let msg = if *occ > 1 {
                format!("TODO(rustport): {label} `{tok}` (x{occ})")
            } else {
                format!("TODO(rustport): {label} `{tok}`")
            };
            lines.push(safety::format_single_line_comment(&msg));
        }
        if total_unique > MAX_FILE_LOSS_COMMENTS {
            let extra = total_unique - MAX_FILE_LOSS_COMMENTS;
            lines.push(safety::format_single_line_comment(&format!(
                "TODO(rustport): +{extra} more unmapped styling token(s)"
            )));
        }
        lines
    }

    /// Per-category total occurrences for `PORTING_MANIFEST.json`, always including all
    /// four canonical categories (`cosmetic_breakpoint`, `css_effect`, `inline_style`, `unmapped_token`).
    pub fn totals_by_category(&self) -> BTreeMap<&'static str, usize> {
        let mut totals = BTreeMap::new();
        for cat in [
            LoweringLossCategory::CssEffect,
            LoweringLossCategory::CosmeticBreakpoint,
            LoweringLossCategory::InlineStyle,
            LoweringLossCategory::UnmappedToken,
        ] {
            let count = self.category_totals.get(&cat).copied().unwrap_or(0);
            totals.insert(cat.as_str(), count);
        }
        totals
    }

    /// Serialize bounded sample tokens (at most `MAX_MANIFEST_LOSS_SAMPLES = 64`)
    /// as a JSON array for `PORTING_MANIFEST.json`.
    pub fn to_manifest_samples_json(&self) -> String {
        let items: Vec<String> = self
            .counts
            .iter()
            .take(MAX_MANIFEST_LOSS_SAMPLES)
            .map(|((cat, tok), occ)| {
                format!(
                    "{{\"category\": {}, \"token\": {}, \"occurrences\": {}}}",
                    json::escape(cat.as_str()),
                    json::escape(tok),
                    occ
                )
            })
            .collect();
        format!("[{}]", items.join(", "))
    }

    /// Serialize per-category occurrence totals as a JSON object with all four canonical keys.
    pub fn to_manifest_totals_json(&self) -> String {
        let totals = self.totals_by_category();
        let pairs: Vec<String> = totals
            .into_iter()
            .map(|(k, v)| format!("{}: {}", json::escape(k), v))
            .collect();
        format!("{{{}}}", pairs.join(", "))
    }
}

pub(crate) fn is_safe_rel_path(rel: &str) -> bool {
    if rel.is_empty()
        || rel.contains('\0')
        || rel.starts_with('/')
        || rel.starts_with('\\')
        || rel.contains(':')
    {
        return false;
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return false;
    }
    path.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

#[cfg(windows)]
fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_meta: &std::fs::Metadata) -> bool {
    false
}

/// Open a file without following symlinks, verify `is_file()` + non-reparse on the open handle
/// (eliminating pre-open TOCTOU), and read at most `cap` bytes.
pub(crate) fn read_text_capped_nofollow(path: &Path, cap: usize) -> Option<(String, bool)> {
    let mut file = safety::open_file_nofollow(path).ok()?;
    let meta = file.metadata().ok()?;
    if meta.file_type().is_symlink() || is_reparse_point(&meta) || !meta.is_file() {
        return None;
    }
    let mut buf = Vec::new();
    file.by_ref()
        .take((cap as u64).saturating_add(1))
        .read_to_end(&mut buf)
        .ok()?;
    let truncated = buf.len() > cap;
    if truncated {
        buf.truncate(cap);
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    Some((text, truncated))
}

/// Return true if a relative path looks like a Tailwind v3 JS/TS config file.
pub fn is_tailwind_config_file(rel: &str) -> bool {
    let file_name = rel.rsplit(['/', '\\']).next().unwrap_or(rel);
    matches!(
        file_name,
        "tailwind.config.js"
            | "tailwind.config.cjs"
            | "tailwind.config.mjs"
            | "tailwind.config.ts"
    )
}

fn strip_css_comments(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;
    while i < len {
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            out.push(' ');
        } else if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn contains_at_rule(lower: &str, rule: &str, allow_brace: bool) -> bool {
    let bytes = lower.as_bytes();
    let rbytes = rule.as_bytes();
    let rlen = rbytes.len();
    let mut i = 0;
    while i + rlen <= bytes.len() {
        if &bytes[i..i + rlen] == rbytes {
            let after = i + rlen;
            if after < bytes.len() {
                let next = bytes[after];
                if next.is_ascii_whitespace() || (allow_brace && next == b'{') {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// Detect Tailwind CSS v3 or v4 markers in a single CSS string (comment-aware, CRLF-safe).
pub fn detect_tailwind_version_in_css(css: &str) -> Option<TailwindVersion> {
    let scan = &css[..css.floor_char_boundary_compat(MAX_BLOCK_SCAN_BYTES)];
    let stripped = strip_css_comments(scan);
    let lower = stripped.to_ascii_lowercase();
    if lower.contains("@import \"tailwindcss\"")
        || lower.contains("@import 'tailwindcss'")
        || contains_at_rule(&lower, "@theme", true)
        || contains_at_rule(&lower, "@utility", false)
    {
        return Some(TailwindVersion::V4);
    }
    if contains_at_rule(&lower, "@tailwind", false) {
        return Some(TailwindVersion::V3);
    }
    None
}

/// Detect Tailwind CSS v3 or v4 across a scanned source repository.
/// v4 CSS markers (`@import "tailwindcss"`, `@theme`, `@utility`) take precedence over v3.
pub fn detect_tailwind_version(
    root: &Path,
    css_files: &[String],
    code_and_other_files: &[String],
) -> Option<TailwindVersion> {
    let mut found_v3 = code_and_other_files
        .iter()
        .any(|rel| is_safe_rel_path(rel) && is_tailwind_config_file(rel));
    for css_rel in css_files {
        if !is_safe_rel_path(css_rel) {
            continue;
        }
        if let Some((text, _)) = read_text_capped_nofollow(&root.join(css_rel), MAX_BLOCK_SCAN_BYTES)
        {
            match detect_tailwind_version_in_css(&text) {
                Some(TailwindVersion::V4) => return Some(TailwindVersion::V4),
                Some(TailwindVersion::V3) => found_v3 = true,
                None => {}
            }
        }
    }
    if found_v3 {
        Some(TailwindVersion::V3)
    } else {
        None
    }
}

trait FloorCharBoundaryCompat {
    fn floor_char_boundary_compat(&self, max_bytes: usize) -> usize;
}

impl FloorCharBoundaryCompat for str {
    fn floor_char_boundary_compat(&self, max_bytes: usize) -> usize {
        if max_bytes >= self.len() {
            return self.len();
        }
        let mut idx = max_bytes;
        while idx > 0 && !self.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }
}

/// Extract custom `--color-*` and `--spacing-*` tokens from CSS `@theme { ... }` blocks
/// within `MAX_BLOCK_SCAN_BYTES` and `MAX_EXTRACTED_ITEMS`.
pub fn extract_css_theme_tokens(css: &str, out: &mut CustomTokenMap) {
    extract_css_theme_tokens_inner(css, false, out);
}

fn extract_css_theme_tokens_inner(css: &str, already_truncated: bool, out: &mut CustomTokenMap) {
    let limit = css.floor_char_boundary_compat(MAX_BLOCK_SCAN_BYTES);
    if !already_truncated && css.len() > MAX_BLOCK_SCAN_BYTES {
        push_opaque_span(
            out,
            OpaqueSpan {
                kind: OpaqueSpanKind::TailwindConfig,
                byte_offset: limit,
                reason: OpaqueSpanReason::ByteCap,
            },
        );
    }
    let slice = &css[..limit];
    let bytes = slice.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut extracted = 0usize;

    while i < len {
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        if bytes[i] == b'@' && bytes[i..].starts_with(b"@theme") {
            let after = i + 6;
            let next_ok = after >= len
                || bytes[after].is_ascii_whitespace()
                || bytes[after] == b'{';
            if next_ok {
                let mut j = after;
                while j < len && bytes[j] != b'{' {
                    j += 1;
                }
                if j >= len {
                    break;
                }
                j += 1;
                let block_start = j;
                let mut depth: usize = 1;
                while j < len && depth > 0 {
                    if j + 1 < len && bytes[j] == b'/' && bytes[j + 1] == b'*' {
                        j += 2;
                        while j + 1 < len && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                            j += 1;
                        }
                        j = (j + 2).min(len);
                        continue;
                    }
                    match bytes[j] {
                        b'{' => {
                            depth = depth.saturating_add(1);
                            if depth > MAX_NESTING_DEPTH {
                                push_opaque_span(
                                    out,
                                    OpaqueSpan {
                                        kind: OpaqueSpanKind::TailwindConfig,
                                        byte_offset: j,
                                        reason: OpaqueSpanReason::DepthCap,
                                    },
                                );
                                return;
                            }
                        }
                        b'}' => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                let block_end = if depth == 0 { j.saturating_sub(1) } else { j };
                let body = strip_css_comments(&slice[block_start..block_end]);
                for decl in body.split(';') {
                    if extracted >= MAX_EXTRACTED_ITEMS {
                        push_opaque_span(
                            out,
                            OpaqueSpan {
                                kind: OpaqueSpanKind::TailwindConfig,
                                byte_offset: block_start,
                                reason: OpaqueSpanReason::ItemCap,
                            },
                        );
                        return;
                    }
                    let trimmed = decl.trim();
                    let Some((prop, val)) = trimmed.split_once(':') else {
                        continue;
                    };
                    let prop = prop.trim();
                    let val = val.trim();
                    if let Some(name) = prop.strip_prefix("--color-") {
                        let name = name.trim();
                        if !name.is_empty() {
                            if let Some(rgba) = parse_css_color(val) {
                                out.colors.insert(name.to_string(), rgba);
                                extracted += 1;
                            } else {
                                push_opaque_span(
                                    out,
                                    OpaqueSpan {
                                        kind: OpaqueSpanKind::TailwindConfig,
                                        byte_offset: block_start,
                                        reason: OpaqueSpanReason::UnsupportedSyntax,
                                    },
                                );
                            }
                        }
                    } else if let Some(name) = prop.strip_prefix("--spacing-") {
                        let name = name.trim();
                        if !name.is_empty() {
                            if let Some(px) = parse_css_length_px(val) {
                                out.spacing.insert(name.to_string(), px);
                                extracted += 1;
                            } else {
                                push_opaque_span(
                                    out,
                                    OpaqueSpan {
                                        kind: OpaqueSpanKind::TailwindConfig,
                                        byte_offset: block_start,
                                        reason: OpaqueSpanReason::UnsupportedSyntax,
                                    },
                                );
                            }
                        }
                    }
                }
                i = j;
                continue;
            }
        }
        i += 1;
    }
}

/// Extract static string/numeric literal pairs under `theme.extend.colors` and
/// `theme.extend.spacing` from `tailwind.config.{js,cjs,mjs,ts}` in bounded `O(n)` time.
pub fn extract_js_config_tokens(js: &str, out: &mut CustomTokenMap) {
    extract_js_config_tokens_inner(js, false, out);
}

fn extract_js_config_tokens_inner(js: &str, already_truncated: bool, out: &mut CustomTokenMap) {
    let limit = js.floor_char_boundary_compat(MAX_BLOCK_SCAN_BYTES);
    if !already_truncated && js.len() > MAX_BLOCK_SCAN_BYTES {
        push_opaque_span(
            out,
            OpaqueSpan {
                kind: OpaqueSpanKind::TailwindConfig,
                byte_offset: limit,
                reason: OpaqueSpanReason::ByteCap,
            },
        );
    }
    let slice = &js[..limit];
    let mut extracted = 0usize;

    if let Some((theme_body, theme_off)) = find_js_object_field(slice, "theme", 0, out) {
        if let Some((extend_body, extend_off)) =
            find_js_object_field(theme_body, "extend", theme_off, out)
        {
            let base_off = theme_off.saturating_add(extend_off);
            if let Some((colors_body, c_off)) =
                find_js_object_field(extend_body, "colors", base_off, out)
            {
                parse_js_static_object_entries(
                    colors_body,
                    base_off.saturating_add(c_off),
                    "",
                    true,
                    1,
                    &mut extracted,
                    out,
                );
            }
            if let Some((spacing_body, s_off)) =
                find_js_object_field(extend_body, "spacing", base_off, out)
            {
                parse_js_static_object_entries(
                    spacing_body,
                    base_off.saturating_add(s_off),
                    "",
                    false,
                    1,
                    &mut extracted,
                    out,
                );
            }
        }
    }
}

/// Extract custom tokens across a repository's CSS `@theme` blocks and `tailwind.config.*` files.
pub fn extract_project_custom_tokens(
    root: &Path,
    css_files: &[String],
    code_and_other_files: &[String],
) -> CustomTokenMap {
    let mut map = CustomTokenMap::default();
    for rel in code_and_other_files {
        if is_safe_rel_path(rel) && is_tailwind_config_file(rel) {
            if let Some((text, truncated)) =
                read_text_capped_nofollow(&root.join(rel), MAX_BLOCK_SCAN_BYTES)
            {
                if truncated {
                    push_opaque_span(
                        &mut map,
                        OpaqueSpan {
                            kind: OpaqueSpanKind::TailwindConfig,
                            byte_offset: MAX_BLOCK_SCAN_BYTES,
                            reason: OpaqueSpanReason::ByteCap,
                        },
                    );
                }
                extract_js_config_tokens_inner(&text, truncated, &mut map);
            }
        }
    }
    for rel in css_files {
        if !is_safe_rel_path(rel) {
            continue;
        }
        if let Some((text, truncated)) =
            read_text_capped_nofollow(&root.join(rel), MAX_BLOCK_SCAN_BYTES)
        {
            if truncated {
                push_opaque_span(
                    &mut map,
                    OpaqueSpan {
                        kind: OpaqueSpanKind::TailwindConfig,
                        byte_offset: MAX_BLOCK_SCAN_BYTES,
                        reason: OpaqueSpanReason::ByteCap,
                    },
                );
            }
            extract_css_theme_tokens_inner(&text, truncated, &mut map);
        }
    }
    map
}

fn skip_js_ws_and_comments(bytes: &[u8], mut i: usize) -> usize {
    let len = bytes.len();
    while i < len {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
        } else if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
        } else {
            break;
        }
    }
    i
}

fn find_js_object_field<'a>(
    src: &'a str,
    key: &str,
    base_offset: usize,
    out: &mut CustomTokenMap,
) -> Option<(&'a str, usize)> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let kbytes = key.as_bytes();
    let klen = kbytes.len();
    let mut i = 0;

    while i < len {
        i = skip_js_ws_and_comments(bytes, i);
        if i >= len {
            break;
        }
        let matched_end = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            let (s, next) = read_js_quoted_string(src, i);
            if s == key && next > i + 1 && bytes[next - 1] == q {
                Some(next)
            } else {
                i = next;
                continue;
            }
        } else if bytes[i] == b'`' {
            i += 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(len);
                } else if bytes[i] == b'`' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        } else {
            let prev_ok = i == 0
                || !(bytes[i - 1].is_ascii_alphanumeric()
                    || bytes[i - 1] == b'_'
                    || bytes[i - 1] == b'$');
            if prev_ok && i + klen <= len && &bytes[i..i + klen] == kbytes {
                Some(i + klen)
            } else {
                None
            }
        };

        if let Some(key_end) = matched_end {
            let after_key = skip_js_ws_and_comments(bytes, key_end);
            if after_key < len && bytes[after_key] == b':' {
                let after_colon = skip_js_ws_and_comments(bytes, after_key + 1);
                if after_colon < len && bytes[after_colon] == b'{' {
                    let body_start = after_colon + 1;
                    let mut j = body_start;
                    let mut depth: usize = 1;
                    while j < len && depth > 0 {
                        match bytes[j] {
                            b'"' | b'\'' | b'`' => {
                                let q = bytes[j];
                                j += 1;
                                while j < len {
                                    if bytes[j] == b'\\' {
                                        j = (j + 2).min(len);
                                    } else if bytes[j] == q {
                                        j += 1;
                                        break;
                                    } else {
                                        j += 1;
                                    }
                                }
                            }
                            b'/' if j + 1 < len && bytes[j + 1] == b'/' => {
                                j += 2;
                                while j < len && bytes[j] != b'\n' {
                                    j += 1;
                                }
                            }
                            b'/' if j + 1 < len && bytes[j + 1] == b'*' => {
                                j += 2;
                                while j + 1 < len && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                                    j += 1;
                                }
                                j = (j + 2).min(len);
                            }
                            b'{' => {
                                depth = depth.saturating_add(1);
                                if depth > MAX_NESTING_DEPTH {
                                    push_opaque_span(
                                        out,
                                        OpaqueSpan {
                                            kind: OpaqueSpanKind::TailwindConfig,
                                            byte_offset: base_offset.saturating_add(j),
                                            reason: OpaqueSpanReason::DepthCap,
                                        },
                                    );
                                    return None;
                                }
                                j += 1;
                            }
                            b'}' => {
                                depth -= 1;
                                j += 1;
                            }
                            _ => j += 1,
                        }
                    }
                    if depth == 0 {
                        return Some((&src[body_start..j - 1], body_start));
                    }
                }
            }
            i = key_end;
            continue;
        }
        i += 1;
    }
    None
}

fn parse_js_static_object_entries(
    body: &str,
    base_offset: usize,
    prefix: &str,
    is_colors: bool,
    depth: usize,
    extracted: &mut usize,
    out: &mut CustomTokenMap,
) {
    if depth > MAX_NESTING_DEPTH {
        push_opaque_span(
            out,
            OpaqueSpan {
                kind: OpaqueSpanKind::TailwindConfig,
                byte_offset: base_offset,
                reason: OpaqueSpanReason::DepthCap,
            },
        );
        return;
    }
    let bytes = body.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        i = skip_js_ws_and_comments(bytes, i);
        if i >= len {
            break;
        }
        if bytes[i] == b',' {
            i += 1;
            continue;
        }
        if *extracted >= MAX_EXTRACTED_ITEMS {
            push_opaque_span(
                out,
                OpaqueSpan {
                    kind: OpaqueSpanKind::TailwindConfig,
                    byte_offset: base_offset.saturating_add(i),
                    reason: OpaqueSpanReason::ItemCap,
                },
            );
            return;
        }
        if i + 2 < len && bytes[i] == b'.' && bytes[i + 1] == b'.' && bytes[i + 2] == b'.' {
            push_opaque_span(
                out,
                OpaqueSpan {
                    kind: OpaqueSpanKind::TailwindConfig,
                    byte_offset: base_offset.saturating_add(i),
                    reason: OpaqueSpanReason::UnsupportedSyntax,
                },
            );
            i = skip_to_next_js_prop(bytes, i);
            continue;
        }

        let raw_key = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let (s, next) = read_js_quoted_string(body, i);
            i = next;
            s
        } else {
            let start = i;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
            {
                i += 1;
            }
            if i == start {
                push_opaque_span(
                    out,
                    OpaqueSpan {
                        kind: OpaqueSpanKind::TailwindConfig,
                        byte_offset: base_offset.saturating_add(i),
                        reason: OpaqueSpanReason::UnsupportedSyntax,
                    },
                );
                i = skip_to_next_js_prop(bytes, i);
                continue;
            }
            body[start..i].to_string()
        };

        let full_key = if prefix.is_empty() {
            raw_key
        } else if raw_key == "DEFAULT" {
            prefix.to_string()
        } else {
            format!("{prefix}-{raw_key}")
        };

        i = skip_js_ws_and_comments(bytes, i);
        if i >= len || bytes[i] != b':' {
            push_opaque_span(
                out,
                OpaqueSpan {
                    kind: OpaqueSpanKind::TailwindConfig,
                    byte_offset: base_offset.saturating_add(i),
                    reason: OpaqueSpanReason::UnsupportedSyntax,
                },
            );
            i = skip_to_next_js_prop(bytes, i);
            continue;
        }
        i = skip_js_ws_and_comments(bytes, i + 1);
        if i >= len {
            break;
        }

        if is_colors && bytes[i] == b'{' {
            let nested_start = i + 1;
            let mut j = nested_start;
            let mut brace_depth: usize = 1;
            while j < len && brace_depth > 0 {
                match bytes[j] {
                    b'"' | b'\'' | b'`' => {
                        let q = bytes[j];
                        j += 1;
                        while j < len {
                            if bytes[j] == b'\\' {
                                j = (j + 2).min(len);
                            } else if bytes[j] == q {
                                j += 1;
                                break;
                            } else {
                                j += 1;
                            }
                        }
                    }
                    b'/' if j + 1 < len && bytes[j + 1] == b'/' => {
                        j += 2;
                        while j < len && bytes[j] != b'\n' {
                            j += 1;
                        }
                    }
                    b'/' if j + 1 < len && bytes[j + 1] == b'*' => {
                        j += 2;
                        while j + 1 < len && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                            j += 1;
                        }
                        j = (j + 2).min(len);
                    }
                    b'{' => {
                        brace_depth = brace_depth.saturating_add(1);
                        if depth.saturating_add(brace_depth) > MAX_NESTING_DEPTH {
                            push_opaque_span(
                                out,
                                OpaqueSpan {
                                    kind: OpaqueSpanKind::TailwindConfig,
                                    byte_offset: base_offset.saturating_add(j),
                                    reason: OpaqueSpanReason::DepthCap,
                                },
                            );
                            return;
                        }
                        j += 1;
                    }
                    b'}' => {
                        brace_depth -= 1;
                        j += 1;
                    }
                    _ => j += 1,
                }
            }
            if brace_depth == 0 {
                let nested_body = &body[nested_start..j - 1];
                parse_js_static_object_entries(
                    nested_body,
                    base_offset.saturating_add(nested_start),
                    &full_key,
                    true,
                    depth.saturating_add(1),
                    extracted,
                    out,
                );
                i = j;
            } else {
                push_opaque_span(
                    out,
                    OpaqueSpan {
                        kind: OpaqueSpanKind::TailwindConfig,
                        byte_offset: base_offset.saturating_add(i),
                        reason: OpaqueSpanReason::UnsupportedSyntax,
                    },
                );
                break;
            }
        } else if bytes[i] == b'"' || bytes[i] == b'\'' {
            let val_off = i;
            let (val, next) = read_js_quoted_string(body, i);
            let after_val = skip_js_ws_and_comments(bytes, next);
            if after_val < len && bytes[after_val] != b',' && bytes[after_val] != b'}' {
                push_opaque_span(
                    out,
                    OpaqueSpan {
                        kind: OpaqueSpanKind::TailwindConfig,
                        byte_offset: base_offset.saturating_add(val_off),
                        reason: OpaqueSpanReason::UnsupportedSyntax,
                    },
                );
                i = skip_to_next_js_prop(bytes, after_val);
                continue;
            }
            i = after_val;
            if is_colors {
                if let Some(rgba) = parse_css_color(&val) {
                    out.colors.insert(full_key, rgba);
                    *extracted += 1;
                } else {
                    push_opaque_span(
                        out,
                        OpaqueSpan {
                            kind: OpaqueSpanKind::TailwindConfig,
                            byte_offset: base_offset.saturating_add(val_off),
                            reason: OpaqueSpanReason::UnsupportedSyntax,
                        },
                    );
                }
            } else if let Some(px) = parse_css_length_px(&val) {
                out.spacing.insert(full_key, px);
                *extracted += 1;
            } else {
                push_opaque_span(
                    out,
                    OpaqueSpan {
                        kind: OpaqueSpanKind::TailwindConfig,
                        byte_offset: base_offset.saturating_add(val_off),
                        reason: OpaqueSpanReason::UnsupportedSyntax,
                    },
                );
            }
        } else if !is_colors && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
            let start = i;
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let num_str = &body[start..i];
            let after_val = skip_js_ws_and_comments(bytes, i);
            if after_val < len && bytes[after_val] != b',' && bytes[after_val] != b'}' {
                push_opaque_span(
                    out,
                    OpaqueSpan {
                        kind: OpaqueSpanKind::TailwindConfig,
                        byte_offset: base_offset.saturating_add(start),
                        reason: OpaqueSpanReason::UnsupportedSyntax,
                    },
                );
                i = skip_to_next_js_prop(bytes, after_val);
                continue;
            }
            if let Some(px) = num_str
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
            {
                out.spacing.insert(full_key, px);
                *extracted += 1;
            } else {
                push_opaque_span(
                    out,
                    OpaqueSpan {
                        kind: OpaqueSpanKind::TailwindConfig,
                        byte_offset: base_offset.saturating_add(start),
                        reason: OpaqueSpanReason::UnsupportedSyntax,
                    },
                );
            }
            i = after_val;
        } else {
            push_opaque_span(
                out,
                OpaqueSpan {
                    kind: OpaqueSpanKind::TailwindConfig,
                    byte_offset: base_offset.saturating_add(i),
                    reason: OpaqueSpanReason::UnsupportedSyntax,
                },
            );
            i = skip_to_next_js_prop(bytes, i);
        }
    }
}

fn read_js_quoted_string(src: &str, start: usize) -> (String, usize) {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let quote = bytes[start];
    let mut i = start + 1;
    let mut out = String::new();
    while i < len {
        if bytes[i] == b'\\' {
            if let Some(ch) = src[i + 1..].chars().next() {
                out.push(ch);
                i += 1 + ch.len_utf8();
            } else {
                break;
            }
        } else if bytes[i] == quote {
            i += 1;
            break;
        } else if let Some(ch) = src[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    (out, i)
}

fn skip_to_next_js_prop(bytes: &[u8], mut i: usize) -> usize {
    let len = bytes.len();
    let mut depth: usize = 0;
    while i < len {
        match bytes[i] {
            b'/' if i + 1 < len && (bytes[i + 1] == b'/' || bytes[i + 1] == b'*') => {
                i = skip_js_ws_and_comments(bytes, i);
            }
            b'"' | b'\'' | b'`' => {
                let q = bytes[i];
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(len);
                    } else if bytes[i] == q {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
            }
            b'(' | b'{' | b'[' => {
                depth = depth.saturating_add(1);
                if depth > MAX_NESTING_DEPTH {
                    return len;
                }
                i += 1;
            }
            b')' | b'}' | b']' => {
                if depth == 0 {
                    return i;
                }
                depth -= 1;
                i += 1;
            }
            b',' if depth == 0 => {
                return i + 1;
            }
            _ => i += 1,
        }
    }
    len
}

/// Parse hex color (`#rgb`, `#rrggbb`, `#rrggbbaa`) or `transparent`/`white`/`black`.
pub fn parse_css_color(raw: &str) -> Option<Rgba> {
    let s = raw.trim();
    if s.eq_ignore_ascii_case("transparent") {
        return Some(Rgba::from_rgba(0, 0, 0, 0));
    }
    if s.eq_ignore_ascii_case("white") {
        return Some(Rgba::rgb(255, 255, 255));
    }
    if s.eq_ignore_ascii_case("black") {
        return Some(Rgba::rgb(0, 0, 0));
    }
    let hex = s.strip_prefix('#')?;
    if !hex.is_ascii() {
        return None;
    }
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
            Some(Rgba::rgb(r * 17, g * 17, b * 17))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Rgba::rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Rgba::from_rgba(r, g, b, a))
        }
        _ => None,
    }
}

/// Parse a static CSS length (`16px`, `1.5rem`, `0`) into pixels (`1rem = 16px`).
pub fn parse_css_length_px(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if s == "0" {
        return Some(0.0);
    }
    if let Some(num) = s.strip_suffix("px") {
        return num
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0);
    }
    if let Some(num) = s.strip_suffix("rem") {
        return num
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|r| r * 16.0);
    }
    None
}

/// Split a Tailwind token into its normalized variant stack and core utility class.
/// Splits on `:` outside square brackets `[...]` so arbitrary values like `bg-[#1e293b]`
/// stay intact. Duplicate breakpoint/interactive prefixes or >8 prefixes flag unsupported.
pub fn split_variants(token: &str) -> (NormalizedVariant, &str, bool) {
    let mut parts: Vec<&str> = Vec::new();
    let bytes = token.as_bytes();
    let mut bracket_depth: usize = 0;
    let mut start = 0;
    let mut prefix_cap_hit = false;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'[' => bracket_depth = bracket_depth.saturating_add(1),
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b':' if bracket_depth == 0 => {
                if parts.len() >= MAX_VARIANT_PREFIXES {
                    prefix_cap_hit = true;
                    break;
                }
                parts.push(&token[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    let utility = &token[start..];
    let mut variant = NormalizedVariant::default();
    let mut has_unsupported_variant = prefix_cap_hit;
    for prefix in parts {
        if prefix == "dark" {
            if variant.dark {
                has_unsupported_variant = true;
            }
            variant.dark = true;
        } else if let Some(bp) = Breakpoint::from_prefix(prefix) {
            if variant.breakpoint.is_some() {
                has_unsupported_variant = true;
            }
            variant.breakpoint = Some(bp);
        } else if let Some(state) = InteractiveState::from_prefix(prefix) {
            if variant.interactive.is_some() {
                has_unsupported_variant = true;
            }
            variant.interactive = Some(state);
        } else {
            has_unsupported_variant = true;
        }
    }
    (variant, utility, has_unsupported_variant)
}

/// Resolve a Tailwind color token (`slate-900/80`, `[#38bdf8]`, `brand`, `white/50`).
/// Queries `custom.colors` ahead of the built-in Tailwind palette. Rejects `/N` > 100.
pub fn resolve_color(spec: &str, custom: &CustomTokenMap) -> Option<Rgba> {
    let (base, alpha_opt) = if let Some((b, a)) = spec.rsplit_once('/') {
        let pct = a.parse::<u8>().ok()?;
        if pct > 100 {
            return None;
        }
        (b, Some(pct))
    } else {
        (spec, None)
    };

    let color = if let Some(rgba) = custom.colors.get(base).copied() {
        rgba
    } else if let Some(inner) = base.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        parse_css_color(inner)?
    } else if base == "white" {
        Rgba::rgb(255, 255, 255)
    } else if base == "black" {
        Rgba::rgb(0, 0, 0)
    } else if base == "transparent" {
        Rgba::from_rgba(0, 0, 0, 0)
    } else {
        let (family, shade_str) = base.rsplit_once('-')?;
        let shade: u16 = shade_str.parse().ok()?;
        lookup_builtin_palette(family, shade)?
    };

    Some(match alpha_opt {
        Some(pct) => color.with_opacity_pct(pct),
        None => color,
    })
}

/// Resolve a Tailwind spacing token (`4` -> 16.0, `0.5` -> 2.0, `px` -> 1.0, `[24px]`, or custom token).
pub fn resolve_spacing_px(spec: &str, custom: &CustomTokenMap) -> Option<f32> {
    if let Some(&px) = custom.spacing.get(spec) {
        return Some(px);
    }
    if spec == "px" {
        return Some(1.0);
    }
    if let Some(inner) = spec.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return parse_css_length_px(inner);
    }
    let units = spec.parse::<f32>().ok()?;
    if units.is_finite() && (0.0..=256.0).contains(&units) {
        Some(units * 4.0)
    } else {
        None
    }
}

/// Resolve a Tailwind width/height token (`full`, `1/2`, `64`, `[320px]`, custom spacing).
pub fn resolve_size(spec: &str, custom: &CustomTokenMap) -> Option<SizeValue> {
    if spec == "full" || spec == "screen" {
        return Some(SizeValue::Full);
    }
    if let Some((n_str, d_str)) = spec.split_once('/') {
        let n: u8 = n_str.parse().ok()?;
        let d: u8 = d_str.parse().ok()?;
        if n > 0 && d > 0 && n <= d && d <= 12 {
            return Some(SizeValue::Fraction(n, d));
        }
    }
    resolve_spacing_px(spec, custom).map(SizeValue::Px)
}

fn is_known_css_effect(token: &str, utility: &str) -> bool {
    token.starts_with("before:")
        || token.starts_with("after:")
        || utility.contains("calc(")
        || utility.starts_with("backdrop-")
        || utility.starts_with("animate-")
        || utility.starts_with("prose")
        || utility.starts_with("shadow")
        || utility.starts_with("ring")
        || utility.starts_with("blur")
        || utility.starts_with("transition")
        || utility.starts_with("duration-")
        || utility.starts_with("ease-")
        || utility.starts_with("translate-")
        || utility.starts_with("rotate-")
        || utility.starts_with("scale-")
        || utility.starts_with("skew-")
        || utility == "filter"
}

fn is_layout_utility(utility: &str) -> bool {
    matches!(
        utility,
        "flex" | "inline-flex" | "flex-row" | "flex-col" | "grid" | "hidden" | "block" | "inline-block"
    ) || utility.starts_with("grid-cols-")
}

/// Compile a whitespace-separated `class="..."` string into a [`CompiledTailwind`] bundle
/// for Native GUI (`egui` / `iced`) lowering.
pub fn compile_classes(class_attr: &str, custom: &CustomTokenMap) -> CompiledTailwind {
    let mut out = CompiledTailwind::default();
    let mut losses = LoweringLossCollector::new();
    let mut responsive_map: BTreeMap<Breakpoint, ResponsiveLayoutRule> = BTreeMap::new();
    let mut cosmetic_rank: BTreeMap<(bool, Option<InteractiveState>, &'static str), (u8, String)> =
        BTreeMap::new();

    for (tok_idx, raw_token) in class_attr.split_whitespace().enumerate() {
        if tok_idx >= MAX_CLASS_TOKENS {
            losses.record(LoweringLossCategory::UnmappedToken, raw_token);
            continue;
        }
        let (variant, utility, unsupported_variant) = split_variants(raw_token);
        if unsupported_variant {
            let cat = if is_known_css_effect(raw_token, utility) {
                LoweringLossCategory::CssEffect
            } else {
                LoweringLossCategory::UnmappedToken
            };
            losses.record(cat, raw_token);
            continue;
        }
        if is_known_css_effect(raw_token, utility) {
            losses.record(LoweringLossCategory::CssEffect, raw_token);
            continue;
        }

        if let Some(bp) = variant.breakpoint {
            if variant.interactive.is_none() && !variant.dark && is_layout_utility(utility) {
                match utility {
                    "flex-row" => {
                        let rule = responsive_map.entry(bp).or_insert(ResponsiveLayoutRule {
                            breakpoint: bp,
                            min_width_px: bp.min_width_px(),
                            direction: None,
                            grid_cols: None,
                            hidden: None,
                        });
                        rule.direction = Some(FlexDirection::Row);
                    }
                    "flex-col" => {
                        let rule = responsive_map.entry(bp).or_insert(ResponsiveLayoutRule {
                            breakpoint: bp,
                            min_width_px: bp.min_width_px(),
                            direction: None,
                            grid_cols: None,
                            hidden: None,
                        });
                        rule.direction = Some(FlexDirection::Column);
                    }
                    "flex" | "inline-flex" | "block" | "inline-block" | "grid" => {
                        let rule = responsive_map.entry(bp).or_insert(ResponsiveLayoutRule {
                            breakpoint: bp,
                            min_width_px: bp.min_width_px(),
                            direction: None,
                            grid_cols: None,
                            hidden: None,
                        });
                        rule.hidden = Some(false);
                    }
                    "hidden" => {
                        let rule = responsive_map.entry(bp).or_insert(ResponsiveLayoutRule {
                            breakpoint: bp,
                            min_width_px: bp.min_width_px(),
                            direction: None,
                            grid_cols: None,
                            hidden: None,
                        });
                        rule.hidden = Some(true);
                    }
                    u if u.starts_with("grid-cols-") => {
                        if let Some(cols) = u
                            .strip_prefix("grid-cols-")
                            .and_then(|n| n.parse::<u8>().ok())
                            .filter(|&c| (1..=12).contains(&c))
                        {
                            let rule = responsive_map.entry(bp).or_insert(ResponsiveLayoutRule {
                                breakpoint: bp,
                                min_width_px: bp.min_width_px(),
                                direction: None,
                                grid_cols: None,
                                hidden: None,
                            });
                            rule.grid_cols = Some(cols);
                        } else {
                            losses.record(LoweringLossCategory::UnmappedToken, raw_token);
                        }
                    }
                    _ => {
                        losses.record(LoweringLossCategory::UnmappedToken, raw_token);
                    }
                }
                continue;
            }
        }

        if variant.breakpoint.is_none()
            && variant.interactive.is_none()
            && !variant.dark
            && apply_base_layout_utility(utility, &mut out)
        {
            continue;
        }

        let bp_rank: u8 = match variant.breakpoint {
            None => 0,
            Some(Breakpoint::Sm) => 1,
            Some(Breakpoint::Md) => 2,
            Some(Breakpoint::Lg) => 3,
            Some(Breakpoint::Xl) => 4,
            Some(Breakpoint::Xl2) => 5,
        };

        // Handle edge-based padding/margin utilities with per-side breakpoint precedence
        // so `md:px-6 p-4` and `md:p-6 px-2` respect `2xl > xl > lg > md > sm > base` per edge.
        if let Some((is_padding, sides, px)) = parse_edge_spacing_utility(utility, custom) {
            let mut token_overridden = false;
            let mut overridden_prev: Vec<String> = Vec::new();
            let target_frame = select_style_frame(&mut out, variant);
            let edges = if is_padding {
                &mut target_frame.padding
            } else {
                &mut target_frame.margin
            };
            for &side in sides {
                let slot = edge_slot_name(is_padding, side);
                let rank_key = (variant.dark, variant.interactive, slot);
                if let Some((prev_rank, prev_tok)) = cosmetic_rank.get(&rank_key) {
                    if bp_rank < *prev_rank {
                        token_overridden = true;
                        continue;
                    }
                    if bp_rank > *prev_rank && !overridden_prev.contains(prev_tok) {
                        overridden_prev.push(prev_tok.clone());
                    }
                }
                match side {
                    EdgeSide::Top => edges.top = px,
                    EdgeSide::Right => edges.right = px,
                    EdgeSide::Bottom => edges.bottom = px,
                    EdgeSide::Left => edges.left = px,
                }
                cosmetic_rank.insert(rank_key, (bp_rank, raw_token.to_string()));
            }
            if token_overridden {
                losses.record(LoweringLossCategory::CosmeticBreakpoint, raw_token);
            }
            for prev_tok in overridden_prev {
                losses.record(LoweringLossCategory::CosmeticBreakpoint, &prev_tok);
            }
            continue;
        }

        let Some(slot) = classify_cosmetic_slot(utility, custom) else {
            losses.record(LoweringLossCategory::UnmappedToken, raw_token);
            continue;
        };

        let rank_key = (variant.dark, variant.interactive, slot);
        if let Some((prev_rank, prev_tok)) = cosmetic_rank.get(&rank_key) {
            if bp_rank < *prev_rank {
                losses.record(LoweringLossCategory::CosmeticBreakpoint, raw_token);
                continue;
            }
            if bp_rank > *prev_rank {
                losses.record(LoweringLossCategory::CosmeticBreakpoint, prev_tok);
            }
        }

        let target_frame = select_style_frame(&mut out, variant);
        if apply_cosmetic_utility(utility, custom, target_frame) {
            cosmetic_rank.insert(rank_key, (bp_rank, raw_token.to_string()));
        } else {
            losses.record(LoweringLossCategory::UnmappedToken, raw_token);
        }
    }

    out.responsive_rules = responsive_map.into_values().collect();
    out.losses = losses.entries();
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeSide {
    Top,
    Right,
    Bottom,
    Left,
}

fn edge_slot_name(is_padding: bool, side: EdgeSide) -> &'static str {
    match (is_padding, side) {
        (true, EdgeSide::Top) => "pt",
        (true, EdgeSide::Right) => "pr",
        (true, EdgeSide::Bottom) => "pb",
        (true, EdgeSide::Left) => "pl",
        (false, EdgeSide::Top) => "mt",
        (false, EdgeSide::Right) => "mr",
        (false, EdgeSide::Bottom) => "mb",
        (false, EdgeSide::Left) => "ml",
    }
}

fn parse_edge_spacing_utility(
    utility: &str,
    custom: &CustomTokenMap,
) -> Option<(bool, &'static [EdgeSide], f32)> {
    const ALL: &[EdgeSide] = &[
        EdgeSide::Top,
        EdgeSide::Right,
        EdgeSide::Bottom,
        EdgeSide::Left,
    ];
    const X: &[EdgeSide] = &[EdgeSide::Left, EdgeSide::Right];
    const Y: &[EdgeSide] = &[EdgeSide::Top, EdgeSide::Bottom];
    const T: &[EdgeSide] = &[EdgeSide::Top];
    const R: &[EdgeSide] = &[EdgeSide::Right];
    const B: &[EdgeSide] = &[EdgeSide::Bottom];
    const L: &[EdgeSide] = &[EdgeSide::Left];

    for (prefix, is_padding, sides) in [
        ("p-", true, ALL),
        ("px-", true, X),
        ("py-", true, Y),
        ("pt-", true, T),
        ("pr-", true, R),
        ("pb-", true, B),
        ("pl-", true, L),
        ("m-", false, ALL),
        ("mx-", false, X),
        ("my-", false, Y),
        ("mt-", false, T),
        ("mr-", false, R),
        ("mb-", false, B),
        ("ml-", false, L),
    ] {
        if let Some(rest) = utility.strip_prefix(prefix) {
            return resolve_spacing_px(rest, custom).map(|px| (is_padding, sides, px));
        }
    }
    None
}

fn select_style_frame(out: &mut CompiledTailwind, variant: NormalizedVariant) -> &mut StyleFrame {
    match (variant.dark, variant.interactive) {
        (true, Some(InteractiveState::Hover)) => &mut out.dark_hover,
        (true, Some(InteractiveState::Active)) => &mut out.dark_active,
        (true, Some(InteractiveState::Focus)) => &mut out.dark_focus,
        (true, Some(InteractiveState::Disabled)) => &mut out.dark_disabled,
        (true, None) => &mut out.dark,
        (false, Some(InteractiveState::Hover)) => &mut out.hover,
        (false, Some(InteractiveState::Active)) => &mut out.active,
        (false, Some(InteractiveState::Focus)) => &mut out.focus,
        (false, Some(InteractiveState::Disabled)) => &mut out.disabled,
        (false, None) => &mut out.base,
    }
}

fn apply_base_layout_utility(utility: &str, out: &mut CompiledTailwind) -> bool {
    match utility {
        "flex" | "inline-flex" => {
            out.is_flex = true;
            if out.direction.is_none() {
                out.direction = Some(FlexDirection::Row);
            }
            true
        }
        "flex-row" => {
            out.is_flex = true;
            out.direction = Some(FlexDirection::Row);
            true
        }
        "flex-col" => {
            out.is_flex = true;
            out.direction = Some(FlexDirection::Column);
            true
        }
        "flex-wrap" => {
            out.flex_wrap = true;
            true
        }
        "grid" => {
            if out.grid_cols.is_none() {
                out.grid_cols = Some(1);
            }
            true
        }
        "items-start" => {
            out.align_items = Some(Align::Start);
            true
        }
        "items-center" => {
            out.align_items = Some(Align::Center);
            true
        }
        "items-end" => {
            out.align_items = Some(Align::End);
            true
        }
        "items-stretch" => {
            out.align_items = Some(Align::Stretch);
            true
        }
        "justify-start" => {
            out.justify_content = Some(Align::Start);
            true
        }
        "justify-center" => {
            out.justify_content = Some(Align::Center);
            true
        }
        "justify-end" => {
            out.justify_content = Some(Align::End);
            true
        }
        "justify-between" => {
            out.justify_content = Some(Align::SpaceBetween);
            true
        }
        "justify-around" => {
            out.justify_content = Some(Align::SpaceAround);
            true
        }
        "justify-evenly" => {
            out.justify_content = Some(Align::SpaceEvenly);
            true
        }
        "overflow-auto" | "overflow-scroll" => {
            out.scroll = ScrollAxis::Both;
            true
        }
        "overflow-y-auto" | "overflow-y-scroll" => {
            out.scroll = ScrollAxis::Vertical;
            true
        }
        "overflow-x-auto" | "overflow-x-scroll" => {
            out.scroll = ScrollAxis::Horizontal;
            true
        }
        "overflow-hidden" => {
            out.scroll = ScrollAxis::None;
            true
        }
        "hidden" => {
            out.hidden = true;
            true
        }
        "block" | "inline-block" => {
            out.hidden = false;
            true
        }
        u if u.starts_with("grid-cols-") => {
            if let Some(cols) = u
                .strip_prefix("grid-cols-")
                .and_then(|n| n.parse::<u8>().ok())
                .filter(|&c| (1..=12).contains(&c))
            {
                out.grid_cols = Some(cols);
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

fn classify_cosmetic_slot(utility: &str, custom: &CustomTokenMap) -> Option<&'static str> {
    if let Some(rest) = utility.strip_prefix("bg-") {
        return resolve_color(rest, custom).map(|_| "bg");
    }
    if let Some(rest) = utility.strip_prefix("text-") {
        if matches!(rest, "left" | "center" | "right") {
            return Some("text_align");
        }
        if parse_font_size(rest).is_some() {
            return Some("font_size");
        }
        return resolve_color(rest, custom).map(|_| "text_color");
    }
    if utility == "border" {
        return Some("border_width");
    }
    if let Some(rest) = utility.strip_prefix("border-") {
        if matches!(rest, "0" | "2" | "4" | "8") {
            return Some("border_width");
        }
        return resolve_color(rest, custom).map(|_| "border_color");
    }
    if utility == "rounded" || utility.starts_with("rounded-") {
        return parse_border_radius(utility).map(|_| "border_radius");
    }
    if let Some(rest) = utility.strip_prefix("opacity-") {
        return rest.parse::<u8>().ok().filter(|&v| v <= 100).map(|_| "opacity");
    }
    if let Some(rest) = utility.strip_prefix("font-") {
        return parse_font_weight(rest).map(|_| "font_weight");
    }
    if matches!(utility, "italic" | "not-italic") {
        return Some("italic");
    }
    if matches!(utility, "underline" | "no-underline") {
        return Some("underline");
    }
    if let Some(rest) = utility.strip_prefix("gap-") {
        let rest = rest
            .strip_prefix("x-")
            .or_else(|| rest.strip_prefix("y-"))
            .unwrap_or(rest);
        return resolve_spacing_px(rest, custom).map(|_| "gap");
    }
    for (prefix, slot) in [
        ("w-", "w"),
        ("h-", "h"),
        ("min-w-", "min_w"),
        ("max-w-", "max_w"),
    ] {
        if let Some(rest) = utility.strip_prefix(prefix) {
            return resolve_size(rest, custom).map(|_| slot);
        }
    }
    None
}

fn apply_cosmetic_utility(utility: &str, custom: &CustomTokenMap, frame: &mut StyleFrame) -> bool {
    if let Some(rest) = utility.strip_prefix("bg-") {
        if let Some(c) = resolve_color(rest, custom) {
            frame.bg = Some(c);
            return true;
        }
        return false;
    }
    if let Some(rest) = utility.strip_prefix("text-") {
        match rest {
            "left" => {
                frame.text_align = Some(TextAlign::Left);
                return true;
            }
            "center" => {
                frame.text_align = Some(TextAlign::Center);
                return true;
            }
            "right" => {
                frame.text_align = Some(TextAlign::Right);
                return true;
            }
            _ => {}
        }
        if let Some(sz) = parse_font_size(rest) {
            frame.font_size = Some(sz);
            return true;
        }
        if let Some(c) = resolve_color(rest, custom) {
            frame.text_color = Some(c);
            return true;
        }
        return false;
    }
    if utility == "border" {
        frame.border_width = Some(1.0);
        return true;
    }
    if let Some(rest) = utility.strip_prefix("border-") {
        match rest {
            "0" => {
                frame.border_width = Some(0.0);
                return true;
            }
            "2" => {
                frame.border_width = Some(2.0);
                return true;
            }
            "4" => {
                frame.border_width = Some(4.0);
                return true;
            }
            "8" => {
                frame.border_width = Some(8.0);
                return true;
            }
            _ => {}
        }
        if let Some(c) = resolve_color(rest, custom) {
            frame.border_color = Some(c);
            return true;
        }
        return false;
    }
    if utility == "rounded" || utility.starts_with("rounded-") {
        if let Some(r) = parse_border_radius(utility) {
            frame.border_radius = Some(r);
            return true;
        }
        return false;
    }
    if let Some(rest) = utility.strip_prefix("opacity-") {
        if let Ok(v) = rest.parse::<u8>() {
            if v <= 100 {
                frame.opacity = Some((v as f32) / 100.0);
                return true;
            }
        }
        return false;
    }
    if let Some(rest) = utility.strip_prefix("font-") {
        if let Some(w) = parse_font_weight(rest) {
            frame.font_weight = Some(w);
            return true;
        }
        return false;
    }
    match utility {
        "italic" => {
            frame.italic = Some(true);
            return true;
        }
        "not-italic" => {
            frame.italic = Some(false);
            return true;
        }
        "underline" => {
            frame.underline = Some(true);
            return true;
        }
        "no-underline" => {
            frame.underline = Some(false);
            return true;
        }
        _ => {}
    }
    if let Some(rest) = utility.strip_prefix("gap-") {
        let rest = rest
            .strip_prefix("x-")
            .or_else(|| rest.strip_prefix("y-"))
            .unwrap_or(rest);
        if let Some(px) = resolve_spacing_px(rest, custom) {
            frame.gap = Some(px);
            return true;
        }
        return false;
    }
    if let Some(rest) = utility.strip_prefix("w-") {
        if let Some(sz) = resolve_size(rest, custom) {
            frame.width = Some(sz);
            return true;
        }
    } else if let Some(rest) = utility.strip_prefix("h-") {
        if let Some(sz) = resolve_size(rest, custom) {
            frame.height = Some(sz);
            return true;
        }
    } else if let Some(rest) = utility.strip_prefix("min-w-") {
        if let Some(sz) = resolve_size(rest, custom) {
            frame.min_width = Some(sz);
            return true;
        }
    } else if let Some(rest) = utility.strip_prefix("max-w-") {
        if let Some(sz) = resolve_size(rest, custom) {
            frame.max_width = Some(sz);
            return true;
        }
    }
    false
}

fn parse_font_size(s: &str) -> Option<f32> {
    match s {
        "xs" => Some(12.0),
        "sm" => Some(14.0),
        "base" => Some(16.0),
        "lg" => Some(18.0),
        "xl" => Some(20.0),
        "2xl" => Some(24.0),
        "3xl" => Some(30.0),
        "4xl" => Some(36.0),
        "5xl" => Some(48.0),
        "6xl" => Some(60.0),
        _ => {
            let inner = s.strip_prefix('[').and_then(|v| v.strip_suffix(']'))?;
            parse_css_length_px(inner)
        }
    }
}

fn parse_font_weight(s: &str) -> Option<FontWeight> {
    match s {
        "thin" => Some(FontWeight::Thin),
        "light" => Some(FontWeight::Light),
        "normal" => Some(FontWeight::Normal),
        "medium" => Some(FontWeight::Medium),
        "semibold" => Some(FontWeight::SemiBold),
        "bold" => Some(FontWeight::Bold),
        "extrabold" => Some(FontWeight::ExtraBold),
        "black" => Some(FontWeight::Black),
        _ => None,
    }
}

fn parse_border_radius(utility: &str) -> Option<f32> {
    match utility {
        "rounded-none" => Some(0.0),
        "rounded-sm" => Some(2.0),
        "rounded" => Some(4.0),
        "rounded-md" => Some(6.0),
        "rounded-lg" => Some(8.0),
        "rounded-xl" => Some(12.0),
        "rounded-2xl" => Some(16.0),
        "rounded-3xl" => Some(24.0),
        "rounded-full" => Some(9999.0),
        _ => {
            let rest = utility.strip_prefix("rounded-")?;
            let inner = rest.strip_prefix('[').and_then(|v| v.strip_suffix(']'))?;
            parse_css_length_px(inner)
        }
    }
}

/// Built-in default Tailwind color palette (`slate`..`rose` x `50..950`).
fn lookup_builtin_palette(family: &str, shade: u16) -> Option<Rgba> {
    let idx = match shade {
        50 => 0,
        100 => 1,
        200 => 2,
        300 => 3,
        400 => 4,
        500 => 5,
        600 => 6,
        700 => 7,
        800 => 8,
        900 => 9,
        950 => 10,
        _ => return None,
    };
    const PALETTE: &[(&str, [u32; 11])] = &[
        ("slate", [0xf8fafc, 0xf1f5f9, 0xe2e8f0, 0xcbd5e1, 0x94a3b8, 0x64748b, 0x475569, 0x334155, 0x1e293b, 0x0f172a, 0x020617]),
        ("gray", [0xf9fafb, 0xf3f4f6, 0xe5e7eb, 0xd1d5db, 0x9ca3af, 0x6b7280, 0x4b5563, 0x374151, 0x1f2937, 0x111827, 0x030712]),
        ("zinc", [0xfafafa, 0xf4f4f5, 0xe4e4e7, 0xd4d4d8, 0xa1a1aa, 0x71717a, 0x52525b, 0x3f3f46, 0x27272a, 0x18181b, 0x09090b]),
        ("neutral", [0xfafafa, 0xf5f5f5, 0xe5e5e5, 0xd4d4d4, 0xa3a3a3, 0x737373, 0x525252, 0x404040, 0x262626, 0x171717, 0x0a0a0a]),
        ("stone", [0xfafaf9, 0xf5f5f4, 0xe7e5e4, 0xd6d3d1, 0xa8a29e, 0x78716c, 0x57534e, 0x44403c, 0x292524, 0x1c1917, 0x0c0a09]),
        ("red", [0xfef2f2, 0xfee2e2, 0xfecaca, 0xfca5a5, 0xf87171, 0xef4444, 0xdc2626, 0xb91c1c, 0x991b1b, 0x7f1d1d, 0x450a0a]),
        ("orange", [0xfff7ed, 0xffedd5, 0xfed7aa, 0xfdba74, 0xfb923c, 0xf97316, 0xea580c, 0xc2410c, 0x9a3412, 0x7c2d12, 0x431407]),
        ("amber", [0xfffbeb, 0xfef3c7, 0xfde68a, 0xfcd34d, 0xfbbf24, 0xf59e0b, 0xd97706, 0xb45309, 0x92400e, 0x78350f, 0x451a03]),
        ("yellow", [0xfefce8, 0xfef9c3, 0xfef08a, 0xfde047, 0xfacc15, 0xeab308, 0xca8a04, 0xa16207, 0x854d0e, 0x713f12, 0x422006]),
        ("lime", [0xf7fee7, 0xecfccb, 0xd9f99d, 0xbef264, 0xa3e635, 0x84cc16, 0x65a30d, 0x4d7c0f, 0x3f6212, 0x365314, 0x1a2e05]),
        ("green", [0xf0fdf4, 0xdcfce7, 0xbbf7d0, 0x86efac, 0x4ade80, 0x22c55e, 0x16a34a, 0x15803d, 0x166534, 0x14532d, 0x052e16]),
        ("emerald", [0xecfdf5, 0xd1fae5, 0xa7f3d0, 0x6ee7b7, 0x34d399, 0x10b981, 0x059669, 0x047857, 0x065f46, 0x064e3b, 0x022c22]),
        ("teal", [0xf0fdfa, 0xccfbf1, 0x99f6e4, 0x5eead4, 0x2dd4bf, 0x14b8a6, 0x0d9488, 0x0f766e, 0x115e59, 0x134e4a, 0x042f2e]),
        ("cyan", [0xecfeff, 0xcffafe, 0xa5f3fc, 0x67e8f9, 0x22d3ee, 0x06b6d4, 0x0891b2, 0x0e7490, 0x155e75, 0x164e63, 0x083344]),
        ("sky", [0xf0f9ff, 0xe0f2fe, 0xbae6fd, 0x7dd3fc, 0x38bdf8, 0x0ea5e9, 0x0284c7, 0x0369a1, 0x075985, 0x0c4a6e, 0x082f49]),
        ("blue", [0xeff6ff, 0xdbeafe, 0xbfdbfe, 0x93c5fd, 0x60a5fa, 0x3b82f6, 0x2563eb, 0x1d4ed8, 0x1e40af, 0x1e3a8a, 0x172554]),
        ("indigo", [0xeef2ff, 0xe0e7ff, 0xc7d2fe, 0xa5b4fc, 0x818cf8, 0x6366f1, 0x4f46e5, 0x4338ca, 0x3730a3, 0x312e81, 0x1e1b4b]),
        ("violet", [0xf5f3ff, 0xede9fe, 0xddd6fe, 0xc4b5fd, 0xa78bfa, 0x8b5cf6, 0x7c3aed, 0x6d28d9, 0x5b21b6, 0x4c1d95, 0x2e1065]),
        ("purple", [0xfaf5ff, 0xf3e8ff, 0xe9d5ff, 0xd8b4fe, 0xc084fc, 0xa855f7, 0x9333ea, 0x7e22ce, 0x6b21a8, 0x581c87, 0x3b0764]),
        ("fuchsia", [0xfdf4ff, 0xfae8ff, 0xf5d0fe, 0xf0abfc, 0xe879f9, 0xd946ef, 0xc026d3, 0xa21caf, 0x86198f, 0x701a75, 0x4a044e]),
        ("pink", [0xfdf2f8, 0xfce7f3, 0xfbcfe8, 0xf9a8d4, 0xf472b6, 0xec4899, 0xdb2777, 0xbe185d, 0x9d174d, 0x831843, 0x500724]),
        ("rose", [0xfff1f2, 0xffe4e6, 0xfecdd3, 0xfda4af, 0xfb7185, 0xf43f5e, 0xe11d48, 0xbe123c, 0x9f1239, 0x881337, 0x4c0519]),
    ];
    let hex = PALETTE
        .iter()
        .find(|(name, _)| *name == family)
        .map(|(_, shades)| shades[idx])?;
    Some(Rgba::rgb(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_tailwind_v3_and_v4_markers() {
        assert_eq!(
            detect_tailwind_version_in_css("@tailwind base;\r\n@tailwind utilities;"),
            Some(TailwindVersion::V3)
        );
        assert_eq!(
            detect_tailwind_version_in_css(
                "@import \"tailwindcss\";\r\n@theme\r\n{ --color-brand: #0ea5e9; }"
            ),
            Some(TailwindVersion::V4)
        );
        // Commented directives must not trigger false positives.
        assert_eq!(
            detect_tailwind_version_in_css("/* @tailwind base; @import \"tailwindcss\"; */\nbody { color: red; }"),
            None
        );
        assert!(is_tailwind_config_file("tailwind.config.js"));
        assert!(is_tailwind_config_file("web/tailwind.config.ts"));
        assert!(!is_tailwind_config_file("vite.config.ts"));
    }

    #[test]
    fn extracts_css_theme_and_static_js_config_tokens_and_caps_oversized() {
        let mut custom = CustomTokenMap::default();
        // Includes UTF-8 BOM, non-ASCII text outside comments, and inline comment inside @theme.
        extract_css_theme_tokens(
            "\u{FEFF}body::after { content: \"— © 🦀\"; }\n@theme { /* brand */ --color-brand: #0ea5e9; --spacing-card: 1.5rem; }",
            &mut custom,
        );
        assert_eq!(custom.colors.get("brand"), Some(&Rgba::rgb(14, 165, 233)));
        assert_eq!(custom.spacing.get("card"), Some(&24.0));

        // Quoted JS keys, nested color scales with DEFAULT, multi-byte escape '\é', and dynamic expr.
        let js = r#"
            module.exports = {
                "theme": {
                    'extend': {
                        "colors": {
                            accent: '#f43f5e',
                            brand: {
                                DEFAULT: '#0284c7',
                                500: '#0ea5e9',
                            },
                            escaped: '\é',
                            dynamic: process.env.BRAND_COLOR,
                        },
                        "spacing": {
                            gutter: '20px',
                            rawPx: 12,
                        }
                    }
                }
            }
        "#;
        extract_js_config_tokens(js, &mut custom);
        assert_eq!(custom.colors.get("accent"), Some(&Rgba::rgb(244, 63, 94)));
        assert_eq!(custom.colors.get("brand"), Some(&Rgba::rgb(2, 132, 199)));
        assert_eq!(custom.colors.get("brand-500"), Some(&Rgba::rgb(14, 165, 233)));
        assert_eq!(custom.spacing.get("gutter"), Some(&20.0));
        assert_eq!(custom.spacing.get("rawPx"), Some(&12.0));
        assert!(custom
            .opaque_spans
            .iter()
            .any(|s| s.reason == OpaqueSpanReason::UnsupportedSyntax));

        // Non-ASCII hex values must return None without panicking.
        assert_eq!(parse_css_color("#éa"), None);
        assert_eq!(parse_css_color("#€abc"), None);
        assert_eq!(parse_css_color("#😀ab"), None);

        // Oversized config triggers ByteCap.
        let mut big_map = CustomTokenMap::default();
        let huge = format!(
            "module.exports = {{ /* {} */ }}",
            "x".repeat(MAX_BLOCK_SCAN_BYTES + 128)
        );
        extract_js_config_tokens(&huge, &mut big_map);
        assert!(big_map.opaque_spans.iter().any(|s| {
            s.kind == OpaqueSpanKind::TailwindConfig && s.reason == OpaqueSpanReason::ByteCap
        }));
    }

    #[test]
    fn compiles_palette_alpha_arbitrary_hex_spacing_layout_variants_and_breakpoints() {
        let mut custom = CustomTokenMap::default();
        custom
            .colors
            .insert("brand".to_string(), Rgba::rgb(14, 165, 233));

        let compiled = compile_classes(
            "flex flex-col md:flex-row gap-4 md:px-6 p-4 bg-slate-900/80 text-[#38bdf8] dark:bg-brand hover:bg-blue-700 dark:hover:bg-slate-800 disabled:opacity-50 rounded-lg border-2 border-rose-500 w-full text-sm lg:text-base font-bold backdrop-blur-md animate-pulse backdrop-blur-md",
            &custom,
        );

        assert!(compiled.is_flex);
        assert_eq!(compiled.direction, Some(FlexDirection::Column));
        assert_eq!(compiled.responsive_rules.len(), 1);
        assert_eq!(compiled.responsive_rules[0].breakpoint, Breakpoint::Md);
        assert_eq!(compiled.responsive_rules[0].min_width_px, 768.0);
        assert_eq!(
            compiled.responsive_rules[0].direction,
            Some(FlexDirection::Row)
        );

        // Edge-level breakpoint precedence: `md:px-6` (24px) wins on left/right over `p-4` (16px),
        // while `p-4` still sets top/bottom to 16px and logs CosmeticBreakpoint for `p-4`.
        assert_eq!(compiled.base.padding.left, 24.0);
        assert_eq!(compiled.base.padding.right, 24.0);
        assert_eq!(compiled.base.padding.top, 16.0);
        assert_eq!(compiled.base.padding.bottom, 16.0);
        assert_eq!(compiled.base.font_size, Some(16.0));
        assert_eq!(compiled.base.gap, Some(16.0));
        assert_eq!(compiled.base.width, Some(SizeValue::Full));
        assert_eq!(compiled.base.bg, Some(Rgba::from_rgba(15, 23, 42, 204)));
        assert_eq!(compiled.base.text_color, Some(Rgba::rgb(56, 189, 248)));
        assert_eq!(compiled.dark.bg, Some(Rgba::rgb(14, 165, 233)));
        // Stacked dark:hover must not overwrite light hover.
        assert_eq!(compiled.hover.bg, Some(Rgba::rgb(29, 78, 216)));
        assert_eq!(compiled.dark_hover.bg, Some(Rgba::rgb(30, 41, 59)));
        assert_eq!(compiled.disabled.opacity, Some(0.5));
        assert_eq!(compiled.base.border_radius, Some(8.0));
        assert_eq!(compiled.base.border_width, Some(2.0));
        assert_eq!(compiled.base.border_color, Some(Rgba::rgb(244, 63, 94)));
        assert_eq!(compiled.base.font_weight, Some(FontWeight::Bold));

        assert!(compiled.losses.iter().any(|l| {
            l.category == LoweringLossCategory::CosmeticBreakpoint && l.token == "p-4"
        }));
        assert!(compiled.losses.iter().any(|l| {
            l.category == LoweringLossCategory::CosmeticBreakpoint && l.token == "text-sm"
        }));
        let blur = compiled
            .losses
            .iter()
            .find(|l| l.token == "backdrop-blur-md")
            .unwrap();
        assert_eq!(blur.category, LoweringLossCategory::CssEffect);
        assert_eq!(blur.occurrences, 2);

        // Responsive grid-cols must not unhide `hidden`, and invalid grid-cols-16 logs loss.
        let grid = compile_classes("hidden md:grid-cols-3 lg:grid-cols-16 bg-slate-900/150", &custom);
        assert!(grid.hidden);
        assert_eq!(grid.responsive_rules.len(), 1);
        assert_eq!(grid.responsive_rules[0].grid_cols, Some(3));
        assert_eq!(grid.responsive_rules[0].hidden, None);
        assert!(grid.losses.iter().any(|l| l.token == "lg:grid-cols-16"));
        assert!(grid.losses.iter().any(|l| l.token == "bg-slate-900/150"));
    }

    #[test]
    fn lowering_loss_collector_caps_file_comments_at_12_and_manifest_samples_at_64() {
        let mut collector = LoweringLossCollector::new();
        // Empty collector still emits all 4 canonical keys with 0.
        let empty_totals = collector.to_manifest_totals_json();
        assert!(empty_totals.contains(r#""css_effect": 0"#), "{empty_totals}");
        assert!(
            empty_totals.contains(r#""cosmetic_breakpoint": 0"#),
            "{empty_totals}"
        );
        assert!(
            empty_totals.contains(r#""inline_style": 0"#),
            "{empty_totals}"
        );
        assert!(
            empty_totals.contains(r#""unmapped_token": 0"#),
            "{empty_totals}"
        );

        for i in 0..300 {
            collector.record(
                LoweringLossCategory::UnmappedToken,
                &format!("custom-tok-{i:03}"),
            );
        }
        assert_eq!(collector.total_occurrences(), 300);
        assert_eq!(collector.unique_count(), 300);
        let comments = collector.format_file_comments();
        assert_eq!(comments.len(), MAX_FILE_LOSS_COMMENTS + 1);
        assert!(comments.last().unwrap().contains("+288 more"));

        let samples_json = collector.to_manifest_samples_json();
        let parsed = json::parse(&samples_json).unwrap();
        let json::Value::Array(arr) = parsed else {
            panic!("expected JSON array");
        };
        assert_eq!(arr.len(), MAX_MANIFEST_LOSS_SAMPLES);
    }
}
