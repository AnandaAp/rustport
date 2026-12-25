//! Native GUI layout & widget mapping hints for `egui`, `iced`, and `slint`.
//!
//! Scans HTML, JSX/TSX, Vue/Svelte/Astro SFC, Qt (C++/PyQt/PySide/QML/UI XML),
//! and Tkinter/Tk source files (read-only, symlink-safe, bounded) to detect
//! common layouts and interactive widgets, mapping them to idiomatic `egui`,
//! `iced`, or `slint` constructs in `PORTING_PLAN.md` and `src/ui_hints.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path};

use crate::safety;
use crate::scanner::ProjectScan;

use super::backend_routes::is_bidi_or_invisible;

const MAX_SCAN_FILES: usize = 500;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_HINTS: usize = 128;
const MAX_SOURCES_PER_HINT: usize = 6;
const MAX_TAG_SCAN_BYTES: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GuiTarget {
    Egui,
    Iced,
    Slint,
}

impl GuiTarget {
    pub fn from_framework_id(id: &str) -> Option<Self> {
        match id {
            "egui" => Some(Self::Egui),
            "iced" => Some(Self::Iced),
            "slint" => Some(Self::Slint),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Egui => "egui",
            Self::Iced => "iced",
            Self::Slint => "Slint",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GuiSourceKind {
    HtmlJsx,
    Qt,
    Tk,
}

impl GuiSourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::HtmlJsx => "HTML/JSX/SFC",
            Self::Qt => "Qt",
            Self::Tk => "Tkinter/Tk",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuiMappingHint {
    pub source_pattern: String,
    pub source_kind: &'static str,
    pub category: &'static str,
    pub target_mapping: &'static str,
    pub notes: &'static str,
    pub occurrences: usize,
    pub source_files: Vec<String>,
    pub extra_sources: usize,
}

struct MappingRule {
    category: &'static str,
    egui: &'static str,
    iced: &'static str,
    slint: &'static str,
    notes: &'static str,
}

impl MappingRule {
    fn for_target(&self, target: GuiTarget) -> &'static str {
        match target {
            GuiTarget::Egui => self.egui,
            GuiTarget::Iced => self.iced,
            GuiTarget::Slint => self.slint,
        }
    }
}

const RULE_VSTACK: MappingRule = MappingRule {
    category: "layout",
    egui: "ui.vertical(|ui| { ... })",
    iced: "column![...].spacing(8)",
    slint: "VerticalBox { ... }",
    notes: "Top-to-bottom container layout",
};

const RULE_HSTACK: MappingRule = MappingRule {
    category: "layout",
    egui: "ui.horizontal(|ui| { ... })",
    iced: "row![...].spacing(8)",
    slint: "HorizontalBox { ... }",
    notes: "Left-to-right container layout",
};

const RULE_GRID: MappingRule = MappingRule {
    category: "layout",
    egui: "egui::Grid::new(\"id\").show(ui, |ui| { ... })",
    iced: "column![row![...], row![...]]",
    slint: "GridBox { Row { ... } }",
    notes: "2D aligned rows and columns",
};

const RULE_PANEL_NAV: MappingRule = MappingRule {
    category: "layout",
    egui: "egui::TopBottomPanel / egui::SidePanel",
    iced: "container(row![...]) / container(column![...])",
    slint: "HorizontalBox / SidePanel container",
    notes: "Persistent chrome around main content",
};

const RULE_SCROLL: MappingRule = MappingRule {
    category: "layout",
    egui: "egui::ScrollArea::vertical().show(ui, |ui| { ... })",
    iced: "scrollable(column![...])",
    slint: "ScrollView { ... }",
    notes: "Overflow scrolling container",
};

const RULE_TABS: MappingRule = MappingRule {
    category: "layout",
    egui: "ui.selectable_value(&mut tab, Tab::A, \"A\")",
    iced: "enum Tab + conditional view() match",
    slint: "TabWidget { Tab { ... } }",
    notes: "Switchable multi-pane views",
};

const RULE_DIALOG: MappingRule = MappingRule {
    category: "layout",
    egui: "egui::Window::new(\"Title\").open(&mut open)",
    iced: "stack![base, opaque(center(modal))]",
    slint: "Dialog { StandardButton { kind: ok; } }",
    notes: "Modal or floating window",
};

const RULE_BUTTON: MappingRule = MappingRule {
    category: "widget",
    egui: "if ui.button(\"Label\").clicked() { ... }",
    iced: "button(\"Label\").on_press(Message::Clicked)",
    slint: "Button { text: \"Label\"; clicked => { ... } }",
    notes: "Clickable action trigger",
};

const RULE_LABEL: MappingRule = MappingRule {
    category: "widget",
    egui: "ui.label(\"Text\") / ui.heading(\"Title\")",
    iced: "text(\"Text\")",
    slint: "Text { text: \"Text\"; }",
    notes: "Static or dynamic text display",
};

const RULE_TEXT_INPUT: MappingRule = MappingRule {
    category: "widget",
    egui: "ui.text_edit_singleline(&mut state.text)",
    iced: "text_input(\"Placeholder\", &state.text).on_input(Message::Changed)",
    slint: "LineEdit { text <=> root.value; }",
    notes: "Editable single-line string field",
};

const RULE_TEXT_AREA: MappingRule = MappingRule {
    category: "widget",
    egui: "ui.text_edit_multiline(&mut state.body)",
    iced: "text_editor(&state.content).on_action(Message::Edit)",
    slint: "TextEdit { text <=> root.body; }",
    notes: "Multi-line text input buffer",
};

const RULE_CHECKBOX: MappingRule = MappingRule {
    category: "widget",
    egui: "ui.checkbox(&mut state.checked, \"Label\")",
    iced: "checkbox(\"Label\", state.checked).on_toggle(Message::Toggled)",
    slint: "CheckBox { text: \"Label\"; checked <=> root.checked; }",
    notes: "Boolean toggle control",
};

const RULE_RADIO: MappingRule = MappingRule {
    category: "widget",
    egui: "ui.radio_value(&mut state.choice, Choice::A, \"A\")",
    iced: "radio(\"A\", Choice::A, Some(state.choice), Message::Selected)",
    slint: "CheckBox / custom exclusive group",
    notes: "Mutually exclusive option selector",
};

const RULE_SELECT: MappingRule = MappingRule {
    category: "widget",
    egui: "egui::ComboBox::from_label(\"Pick\").selected_text(...)",
    iced: "pick_list(&OPTIONS[..], state.selected, Message::Picked)",
    slint: "ComboBox { model: [...]; current-value <=> root.selected; }",
    notes: "Select one value from a list",
};

const RULE_SLIDER: MappingRule = MappingRule {
    category: "widget",
    egui: "ui.add(egui::Slider::new(&mut state.val, 0.0..=100.0))",
    iced: "slider(0.0..=100.0, state.val, Message::Slide)",
    slint: "Slider { minimum: 0; maximum: 100; value <=> root.val; }",
    notes: "Continuous numeric value control",
};

const RULE_SPINBOX: MappingRule = MappingRule {
    category: "widget",
    egui: "ui.add(egui::DragValue::new(&mut state.num))",
    iced: "text_input(...) with parsed numeric state",
    slint: "SpinBox { value <=> root.num; }",
    notes: "Bounded integer/numeric stepper",
};

const RULE_PROGRESS: MappingRule = MappingRule {
    category: "widget",
    egui: "ui.add(egui::ProgressBar::new(state.progress))",
    iced: "progress_bar(0.0..=1.0, state.progress)",
    slint: "ProgressIndicator { progress: root.progress; }",
    notes: "Task completion indicator",
};

const RULE_TABLE_LIST: MappingRule = MappingRule {
    category: "widget",
    egui: "egui::Grid / egui_extras::TableBuilder",
    iced: "scrollable(column(items.iter().map(...)))",
    slint: "StandardListView / StandardTableView",
    notes: "Structured rows or virtualized list",
};

const RULE_IMAGE: MappingRule = MappingRule {
    category: "widget",
    egui: "ui.image(...) / ui.allocate_painter(...)",
    iced: "image(...) / svg(...) / canvas(&state.program)",
    slint: "Image { source: @image-url(\"...\"); }",
    notes: "Raster image, vector graphic, or custom drawing",
};

const RULE_LINK: MappingRule = MappingRule {
    category: "widget",
    egui: "ui.hyperlink_to(\"Label\", \"https://...\")",
    iced: "button(text(\"Label\")).style(button::text)",
    slint: "TouchArea { Text { ... } }",
    notes: "Clickable navigation link",
};

const RULE_MENU: MappingRule = MappingRule {
    category: "widget",
    egui: "egui::menu::bar(ui, |ui| { ui.menu_button(...) })",
    iced: "row![...] action bar (or custom menu overlay)",
    slint: "MenuBar { Menu { MenuItem { ... } } }",
    notes: "Application command menu",
};

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

/// Verify `rel` is a strictly safe relative path (only `Normal` / `CurDir`
/// components, no `..`, root, or drive/UNC prefix) and that no path component
/// under `root` is a symlink or Windows reparse point.
fn is_safe_source_rel(root: &Path, rel: &str) -> bool {
    if rel.is_empty() || safety::has_windows_drive_or_unc(rel) {
        return false;
    }
    let rel_path = Path::new(rel);
    if safety::reject_parent_traversal(rel_path, "source").is_err() {
        return false;
    }
    let mut has_normal = false;
    for comp in rel_path.components() {
        match comp {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    if !has_normal {
        return false;
    }
    if safety::ensure_no_symlink_components(root, rel_path).is_err() {
        return false;
    }
    let mut cur = root.to_path_buf();
    for comp in rel_path.components() {
        if let Component::Normal(seg) = comp {
            cur.push(seg);
            match fs::symlink_metadata(&cur) {
                Ok(meta) if !is_reparse_or_symlink(&meta) => {}
                _ => return false,
            }
        }
    }
    true
}

/// Read up to `cap.min(MAX_FILE_BYTES)` bytes from a regular non-symlink file.
/// Always returns the number of bytes actually read so callers can debit their
/// cumulative I/O budget even on non-UTF-8, oversize, or partial-read errors.
fn read_source_capped(path: &Path, cap: u64) -> (Option<String>, u64) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return (None, 0);
    };
    if is_reparse_or_symlink(&meta) || !meta.is_file() {
        return (None, 0);
    }
    let limit = cap.min(MAX_FILE_BYTES);
    if limit == 0 || meta.len() > limit {
        return (None, 0);
    }
    let Ok(mut file) = safety::open_file_nofollow(path) else {
        return (None, 0);
    };
    let Ok(fmeta) = file.metadata() else {
        return (None, 0);
    };
    if is_reparse_or_symlink(&fmeta) || !fmeta.is_file() || fmeta.len() > limit {
        return (None, 0);
    }
    let mut bytes = Vec::new();
    let read_res = file
        .by_ref()
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes);
    let read_len = bytes.len() as u64;
    if read_res.is_err() || read_len > limit {
        return (None, read_len);
    }
    match String::from_utf8(bytes) {
        Ok(text) => (Some(text), read_len),
        Err(_) => (None, read_len),
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Strip `<!-- ... -->`, `/* ... */`, and `// ...` comments while preserving
/// string literals (`"..."`, `'...'`, `` `...` ``) and URL schemes (`://`).
fn strip_html_js_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        let b = bytes[i];
        // String literals (stop single/double quotes at newline so prose apostrophes in HTML don't eat the file)
        if b == b'"' || b == b'\'' || b == b'`' {
            let quote = b;
            let start = i;
            i += 1;
            while i < len {
                let c = bytes[i];
                if c == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if c == quote {
                    i += 1;
                    break;
                }
                if quote != b'`' && c == b'\n' {
                    break;
                }
                i += 1;
            }
            out.push_str(&text[start..i]);
            continue;
        }
        // HTML comment <!-- ... -->
        if b == b'<' && text[i..].starts_with("<!--") {
            i += 4;
            if let Some(end_rel) = text[i..].find("-->") {
                i += end_rel + 3;
            } else {
                i = len;
            }
            out.push(' ');
            continue;
        }
        // Block comment /* ... */
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            if let Some(end_rel) = text[i..].find("*/") {
                i += end_rel + 2;
            } else {
                i = len;
            }
            out.push(' ');
            continue;
        }
        // Line comment // ... (skip URL schemes like http:// or https://)
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' && (i == 0 || bytes[i - 1] != b':') {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            out.push(' ');
            continue;
        }
        // Advance one UTF-8 char
        if let Some(ch) = text[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Strip `/* ... */` and `// ...` comments for C++/QML while preserving strings.
fn strip_c_style_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let quote = b;
            let start = i;
            i += 1;
            while i < len {
                let c = bytes[i];
                if c == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if c == quote {
                    i += 1;
                    break;
                }
                if c == b'\n' {
                    break;
                }
                i += 1;
            }
            out.push_str(&text[start..i]);
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            if let Some(end_rel) = text[i..].find("*/") {
                i += end_rel + 2;
            } else {
                i = len;
            }
            out.push(' ');
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' && (i == 0 || bytes[i - 1] != b':') {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            out.push(' ');
            continue;
        }
        if let Some(ch) = text[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Strip `# ...` comments for Python and Tcl/Tk while preserving string literals.
fn strip_hash_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let quote = b;
            let start = i;
            i += 1;
            while i < len {
                let c = bytes[i];
                if c == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if c == quote {
                    i += 1;
                    break;
                }
                if c == b'\n' {
                    break;
                }
                i += 1;
            }
            out.push_str(&text[start..i]);
            continue;
        }
        if b == b'#' {
            i += 1;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            out.push(' ');
            continue;
        }
        if let Some(ch) = text[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn is_valid_tag_prefix(bytes: &[u8], start: usize) -> bool {
    if start == 0 {
        return true;
    }
    let prev = bytes[start - 1];
    !(is_ident_byte(prev) || matches!(prev, b')' | b']' | b'$'))
}

fn count_case_insensitive_tag(lower: &str, tag: &str) -> usize {
    let needle = format!("<{tag}");
    let bytes = lower.as_bytes();
    let nlen = needle.len();
    let mut count = 0;
    let mut pos = 0;
    while let Some(idx) = lower[pos..].find(&needle) {
        let start = pos + idx;
        let end = start + nlen;
        let next = bytes.get(end).copied();
        if is_valid_tag_prefix(bytes, start)
            && matches!(next, Some(b' ' | b'>' | b'/' | b'\t' | b'\n' | b'\r') | None)
        {
            count += 1;
        }
        pos = end;
    }
    count
}

struct InputCounts {
    button: usize,
    checkbox: usize,
    radio: usize,
    range: usize,
    number: usize,
    text: usize,
}

fn extract_input_type_attr(tag_body: &str) -> Option<&str> {
    let bytes = tag_body.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i + 4 <= len {
        if &tag_body[i..i + 4] == "type" {
            let prev_ok = i == 0 || !is_ident_byte(bytes[i - 1]) && bytes[i - 1] != b'-';
            let mut j = i + 4;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if prev_ok && j < len && bytes[j] == b'=' {
                j += 1;
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j >= len {
                    return None;
                }
                if bytes[j] == b'"' || bytes[j] == b'\'' {
                    let quote = bytes[j];
                    let val_start = j + 1;
                    let mut val_end = val_start;
                    while val_end < len && bytes[val_end] != quote {
                        val_end += 1;
                    }
                    return Some(tag_body[val_start..val_end].trim());
                } else {
                    let val_start = j;
                    let mut val_end = val_start;
                    while val_end < len
                        && !bytes[val_end].is_ascii_whitespace()
                        && bytes[val_end] != b'/'
                        && bytes[val_end] != b'>'
                    {
                        val_end += 1;
                    }
                    return Some(tag_body[val_start..val_end].trim());
                }
            }
        }
        i += 1;
    }
    None
}

fn scan_input_tags(lower: &str) -> InputCounts {
    let mut counts = InputCounts {
        button: 0,
        checkbox: 0,
        radio: 0,
        range: 0,
        number: 0,
        text: 0,
    };
    let needle = "<input";
    let bytes = lower.as_bytes();
    let nlen = needle.len();
    let mut pos = 0;

    while let Some(idx) = lower[pos..].find(needle) {
        let start = pos + idx;
        let end = start + nlen;
        let next = bytes.get(end).copied();
        if !is_valid_tag_prefix(bytes, start)
            || !matches!(next, Some(b' ' | b'>' | b'/' | b'\t' | b'\n' | b'\r') | None)
        {
            pos = end;
            continue;
        }
        // Scan tag body until unquoted '>' (bounded)
        let mut cur = end;
        let max_end = bytes.len().min(end.saturating_add(MAX_TAG_SCAN_BYTES));
        let mut in_quote: Option<u8> = None;
        while cur < max_end {
            let b = bytes[cur];
            if let Some(q) = in_quote {
                if b == q {
                    in_quote = None;
                }
            } else if b == b'"' || b == b'\'' {
                in_quote = Some(b);
            } else if b == b'>' {
                break;
            }
            cur += 1;
        }
        // Ensure `cur` lands on a UTF-8 char boundary before slicing
        while cur > end && !lower.is_char_boundary(cur) {
            cur -= 1;
        }
        let body = &lower[end..cur];
        match extract_input_type_attr(body) {
            Some("hidden") => {}
            Some("submit" | "button" | "reset") => counts.button += 1,
            Some("checkbox") => counts.checkbox += 1,
            Some("radio") => counts.radio += 1,
            Some("range") => counts.range += 1,
            Some("number") => counts.number += 1,
            _ => counts.text += 1,
        }
        pos = if cur < bytes.len() && bytes[cur] == b'>' {
            cur + 1
        } else {
            end
        };
    }

    counts
}

fn count_ident_occurrences(text: &str, ident: &str) -> usize {
    let bytes = text.as_bytes();
    let ilen = ident.len();
    let mut count = 0;
    let mut pos = 0;
    while let Some(idx) = text[pos..].find(ident) {
        let start = pos + idx;
        let end = start + ilen;
        let prev_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
        let next_ok = end >= bytes.len() || !is_ident_byte(bytes[end]);
        if prev_ok && next_ok {
            count += 1;
        }
        pos = end;
    }
    count
}

/// Match constructor calls `Ident(` (allowing optional horizontal whitespace
/// before `(`) so type annotations/imports like `from typing import Text` do
/// not false-positive.
fn count_call_occurrences(text: &str, ident: &str) -> usize {
    let bytes = text.as_bytes();
    let ilen = ident.len();
    let mut count = 0;
    let mut pos = 0;
    while let Some(idx) = text[pos..].find(ident) {
        let start = pos + idx;
        let end = start + ilen;
        let prev_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
        if prev_ok {
            let mut j = end;
            while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'(' {
                count += 1;
            }
        }
        pos = end;
    }
    count
}

/// Match lowercase Tcl/Tk command invocations (delimited by line start,
/// whitespace, `[`, or `;` before, and horizontal whitespace after).
fn count_tcl_command(text: &str, cmd: &str) -> usize {
    let bytes = text.as_bytes();
    let clen = cmd.len();
    let mut count = 0;
    let mut pos = 0;
    while let Some(idx) = text[pos..].find(cmd) {
        let start = pos + idx;
        let end = start + clen;
        let prev_ok = start == 0
            || matches!(
                bytes[start - 1],
                b' ' | b'\t' | b'\n' | b'\r' | b'[' | b';' | b'{'
            );
        let next_ok = end < bytes.len() && matches!(bytes[end], b' ' | b'\t');
        if prev_ok && next_ok {
            count += 1;
        }
        pos = end;
    }
    count
}

fn scan_html_jsx_file(
    text: &str,
    record: &mut impl FnMut(GuiSourceKind, &'static MappingRule, &str, usize),
) {
    let cleaned = strip_html_js_comments(text);
    let lower = cleaned.to_ascii_lowercase();

    // Layout patterns
    let nav_hits = count_case_insensitive_tag(&lower, "nav")
        + count_case_insensitive_tag(&lower, "header")
        + count_case_insensitive_tag(&lower, "footer")
        + count_case_insensitive_tag(&lower, "aside");
    if nav_hits > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_PANEL_NAV,
            "<nav>/<header>/<aside>",
            nav_hits,
        );
    }

    let form_hits = count_case_insensitive_tag(&lower, "form");
    if form_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_GRID, "<form>", form_hits);
    }

    let flex_row_hits = lower.matches("flex-row").count()
        + lower.matches("display: flex").count()
        + lower.matches("display:flex").count();
    if flex_row_hits > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_HSTACK,
            "flex / flex-row",
            flex_row_hits,
        );
    }

    let flex_col_hits = lower.matches("flex-col").count()
        + lower.matches("flex-direction: column").count()
        + lower.matches("flex-direction:column").count();
    if flex_col_hits > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_VSTACK,
            "flex-col / column",
            flex_col_hits,
        );
    }

    let grid_hits = lower.matches("grid-cols-").count()
        + lower.matches("display: grid").count()
        + lower.matches("display:grid").count();
    if grid_hits > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_GRID,
            "CSS grid / grid-cols-*",
            grid_hits,
        );
    }

    let dialog_hits = count_case_insensitive_tag(&lower, "dialog");
    if dialog_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_DIALOG, "<dialog>", dialog_hits);
    }

    let scroll_hits = lower.matches("overflow-y-auto").count()
        + lower.matches("overflow-auto").count()
        + lower.matches("overflow-scroll").count();
    if scroll_hits > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_SCROLL,
            "overflow-scroll/auto",
            scroll_hits,
        );
    }

    // Widgets
    let inputs = scan_input_tags(&lower);

    let button_hits = count_case_insensitive_tag(&lower, "button");
    if button_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_BUTTON, "<button>", button_hits);
    }
    if inputs.button > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_BUTTON,
            "<input type=\"button\">",
            inputs.button,
        );
    }

    let label_hits = count_case_insensitive_tag(&lower, "label")
        + count_case_insensitive_tag(&lower, "h1")
        + count_case_insensitive_tag(&lower, "h2")
        + count_case_insensitive_tag(&lower, "h3")
        + count_case_insensitive_tag(&lower, "h4")
        + count_case_insensitive_tag(&lower, "h5")
        + count_case_insensitive_tag(&lower, "h6")
        + count_case_insensitive_tag(&lower, "p")
        + count_case_insensitive_tag(&lower, "span");
    if label_hits > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_LABEL,
            "<label>/<h1-h6>/<p>/<span>",
            label_hits,
        );
    }

    if inputs.checkbox > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_CHECKBOX,
            "<input type=\"checkbox\">",
            inputs.checkbox,
        );
    }
    if inputs.radio > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_RADIO,
            "<input type=\"radio\">",
            inputs.radio,
        );
    }
    if inputs.range > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_SLIDER,
            "<input type=\"range\">",
            inputs.range,
        );
    }
    if inputs.number > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_SPINBOX,
            "<input type=\"number\">",
            inputs.number,
        );
    }
    if inputs.text > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_TEXT_INPUT,
            "<input>",
            inputs.text,
        );
    }

    let textarea_hits = count_case_insensitive_tag(&lower, "textarea");
    if textarea_hits > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_TEXT_AREA,
            "<textarea>",
            textarea_hits,
        );
    }

    let select_hits = count_case_insensitive_tag(&lower, "select");
    if select_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_SELECT, "<select>", select_hits);
    }

    let progress_hits = count_case_insensitive_tag(&lower, "progress");
    if progress_hits > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_PROGRESS,
            "<progress>",
            progress_hits,
        );
    }

    let table_hits = count_case_insensitive_tag(&lower, "table");
    if table_hits > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_TABLE_LIST,
            "<table>",
            table_hits,
        );
    }

    let img_hits = count_case_insensitive_tag(&lower, "img")
        + count_case_insensitive_tag(&lower, "svg")
        + count_case_insensitive_tag(&lower, "canvas");
    if img_hits > 0 {
        record(
            GuiSourceKind::HtmlJsx,
            &RULE_IMAGE,
            "<img>/<svg>/<canvas>",
            img_hits,
        );
    }

    let link_hits = count_case_insensitive_tag(&lower, "a");
    if link_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_LINK, "<a>", link_hits);
    }
}

fn scan_qt_file(
    text: &str,
    ext: &str,
    record: &mut impl FnMut(GuiSourceKind, &'static MappingRule, &str, usize),
) {
    let cleaned = match ext {
        "qml" | "cpp" | "cc" | "cxx" | "h" | "hpp" => strip_c_style_comments(text),
        "py" => strip_hash_comments(text),
        "ui" => strip_html_js_comments(text),
        _ => text.to_string(),
    };

    let qt_table: &[(&str, &MappingRule)] = &[
        ("QMainWindow", &RULE_PANEL_NAV),
        ("QSplitter", &RULE_HSTACK),
        ("QGroupBox", &RULE_VSTACK),
        ("QVBoxLayout", &RULE_VSTACK),
        ("QHBoxLayout", &RULE_HSTACK),
        ("QGridLayout", &RULE_GRID),
        ("QFormLayout", &RULE_GRID),
        ("QScrollArea", &RULE_SCROLL),
        ("QTabWidget", &RULE_TABS),
        ("QStackedLayout", &RULE_TABS),
        ("QStackedWidget", &RULE_TABS),
        ("QDialog", &RULE_DIALOG),
        ("QPushButton", &RULE_BUTTON),
        ("QToolButton", &RULE_BUTTON),
        ("QLabel", &RULE_LABEL),
        ("QLineEdit", &RULE_TEXT_INPUT),
        ("QTextEdit", &RULE_TEXT_AREA),
        ("QPlainTextEdit", &RULE_TEXT_AREA),
        ("QCheckBox", &RULE_CHECKBOX),
        ("QRadioButton", &RULE_RADIO),
        ("QComboBox", &RULE_SELECT),
        ("QSlider", &RULE_SLIDER),
        ("QSpinBox", &RULE_SPINBOX),
        ("QDoubleSpinBox", &RULE_SPINBOX),
        ("QProgressBar", &RULE_PROGRESS),
        ("QTableWidget", &RULE_TABLE_LIST),
        ("QTableView", &RULE_TABLE_LIST),
        ("QListWidget", &RULE_TABLE_LIST),
        ("QListView", &RULE_TABLE_LIST),
        ("QMenuBar", &RULE_MENU),
        ("QToolBar", &RULE_MENU),
    ];

    for (sym, rule) in qt_table {
        let hits = count_ident_occurrences(&cleaned, sym);
        if hits > 0 {
            record(GuiSourceKind::Qt, rule, sym, hits);
        }
    }

    if ext == "qml" {
        let qml_table: &[(&str, &MappingRule)] = &[
            ("ColumnLayout", &RULE_VSTACK),
            ("RowLayout", &RULE_HSTACK),
            ("GridLayout", &RULE_GRID),
            ("ScrollView", &RULE_SCROLL),
            ("StackView", &RULE_TABS),
            ("TabBar", &RULE_TABS),
            ("Dialog", &RULE_DIALOG),
            ("Button", &RULE_BUTTON),
            ("TextField", &RULE_TEXT_INPUT),
            ("TextArea", &RULE_TEXT_AREA),
            ("CheckBox", &RULE_CHECKBOX),
            ("RadioButton", &RULE_RADIO),
            ("ComboBox", &RULE_SELECT),
            ("Slider", &RULE_SLIDER),
            ("SpinBox", &RULE_SPINBOX),
            ("ProgressBar", &RULE_PROGRESS),
            ("ListView", &RULE_TABLE_LIST),
            ("Image", &RULE_IMAGE),
        ];
        for (sym, rule) in qml_table {
            let hits = count_ident_occurrences(&cleaned, sym);
            if hits > 0 {
                record(GuiSourceKind::Qt, rule, sym, hits);
            }
        }
    }
}

fn scan_tk_file(
    text: &str,
    ext: &str,
    record: &mut impl FnMut(GuiSourceKind, &'static MappingRule, &str, usize),
) {
    let cleaned = strip_hash_comments(text);
    let is_tk_python = ext == "py"
        && (cleaned.contains("tkinter")
            || cleaned.contains("Tkinter")
            || cleaned.contains("customtkinter")
            || cleaned.contains("ttk."));
    let is_tcl_tk = matches!(ext, "tcl" | "tk");
    if !is_tk_python && !is_tcl_tk {
        return;
    }

    if is_tk_python {
        let tk_table: &[(&str, &MappingRule)] = &[
            ("Frame", &RULE_VSTACK),
            ("LabelFrame", &RULE_VSTACK),
            ("Notebook", &RULE_TABS),
            ("Toplevel", &RULE_DIALOG),
            ("Button", &RULE_BUTTON),
            ("CTkButton", &RULE_BUTTON),
            ("Label", &RULE_LABEL),
            ("CTkLabel", &RULE_LABEL),
            ("Entry", &RULE_TEXT_INPUT),
            ("CTkEntry", &RULE_TEXT_INPUT),
            ("Text", &RULE_TEXT_AREA),
            ("CTkTextbox", &RULE_TEXT_AREA),
            ("Checkbutton", &RULE_CHECKBOX),
            ("CTkCheckBox", &RULE_CHECKBOX),
            ("Radiobutton", &RULE_RADIO),
            ("Combobox", &RULE_SELECT),
            ("OptionMenu", &RULE_SELECT),
            ("Scale", &RULE_SLIDER),
            ("CTkSlider", &RULE_SLIDER),
            ("Spinbox", &RULE_SPINBOX),
            ("Progressbar", &RULE_PROGRESS),
            ("Treeview", &RULE_TABLE_LIST),
            ("Listbox", &RULE_TABLE_LIST),
            ("Canvas", &RULE_IMAGE),
            ("Menu", &RULE_MENU),
        ];

        for (sym, rule) in tk_table {
            let hits = count_call_occurrences(&cleaned, sym);
            if hits > 0 {
                record(GuiSourceKind::Tk, rule, sym, hits);
            }
        }

        let grid_hits = cleaned.matches(".grid(").count();
        if grid_hits > 0 {
            record(GuiSourceKind::Tk, &RULE_GRID, ".grid(...)", grid_hits);
        }
        let pack_left_hits = cleaned.matches("side=tk.LEFT").count()
            + cleaned.matches("side=\"left\"").count()
            + cleaned.matches("side='left'").count()
            + cleaned.matches("side=LEFT").count();
        if pack_left_hits > 0 {
            record(
                GuiSourceKind::Tk,
                &RULE_HSTACK,
                ".pack(side=left)",
                pack_left_hits,
            );
        }
    }

    if is_tcl_tk {
        let tcl_table: &[(&str, &MappingRule)] = &[
            ("ttk::frame", &RULE_VSTACK),
            ("frame", &RULE_VSTACK),
            ("ttk::labelframe", &RULE_VSTACK),
            ("labelframe", &RULE_VSTACK),
            ("ttk::notebook", &RULE_TABS),
            ("toplevel", &RULE_DIALOG),
            ("ttk::button", &RULE_BUTTON),
            ("button", &RULE_BUTTON),
            ("ttk::label", &RULE_LABEL),
            ("label", &RULE_LABEL),
            ("ttk::entry", &RULE_TEXT_INPUT),
            ("entry", &RULE_TEXT_INPUT),
            ("text", &RULE_TEXT_AREA),
            ("ttk::checkbutton", &RULE_CHECKBOX),
            ("checkbutton", &RULE_CHECKBOX),
            ("ttk::radiobutton", &RULE_RADIO),
            ("radiobutton", &RULE_RADIO),
            ("ttk::combobox", &RULE_SELECT),
            ("ttk::scale", &RULE_SLIDER),
            ("scale", &RULE_SLIDER),
            ("ttk::spinbox", &RULE_SPINBOX),
            ("spinbox", &RULE_SPINBOX),
            ("ttk::progressbar", &RULE_PROGRESS),
            ("ttk::treeview", &RULE_TABLE_LIST),
            ("listbox", &RULE_TABLE_LIST),
            ("canvas", &RULE_IMAGE),
            ("menu", &RULE_MENU),
            ("grid", &RULE_GRID),
            ("pack", &RULE_VSTACK),
        ];

        for (cmd, rule) in tcl_table {
            let hits = count_tcl_command(&cleaned, cmd);
            if hits > 0 {
                record(GuiSourceKind::Tk, rule, cmd, hits);
            }
        }
    }
}

struct HintAgg {
    rule: &'static MappingRule,
    occurrences: usize,
    source_files: Vec<String>,
    extra_sources: usize,
    last_file: String,
}

/// Extract deterministic native GUI layout & widget mapping hints from
/// HTML/JSX/SFC, Qt, and Tkinter/Tk source files in `scan`.
///
/// Respects `remaining_bytes` (cumulative I/O budget) and `filter` (`--only` / `--file`).
pub fn extract_gui_hints(
    scan: &ProjectScan,
    target: GuiTarget,
    remaining_bytes: u64,
    mut filter: impl FnMut(&str) -> bool,
) -> (Vec<GuiMappingHint>, u64) {
    let mut candidate_files: BTreeSet<String> = BTreeSet::new();
    for f in scan
        .html_files
        .iter()
        .chain(scan.jsx_files.iter())
        .chain(scan.sfc_files.iter())
        .chain(scan.code_files.iter())
        .chain(scan.other_files.iter())
    {
        if !filter(f) {
            continue;
        }
        let ext = Path::new(f)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(
            ext.as_str(),
            "html"
                | "htm"
                | "jsx"
                | "tsx"
                | "vue"
                | "svelte"
                | "astro"
                | "py"
                | "cpp"
                | "cc"
                | "cxx"
                | "h"
                | "hpp"
                | "qml"
                | "ui"
                | "tcl"
                | "tk"
        ) {
            candidate_files.insert(f.clone());
        }
    }

    let mut agg: BTreeMap<(GuiSourceKind, String), HintAgg> = BTreeMap::new();
    let mut bytes_used: u64 = 0;

    for rel in candidate_files.into_iter().take(MAX_SCAN_FILES) {
        let left = remaining_bytes.saturating_sub(bytes_used);
        if left == 0 {
            break;
        }
        if !is_safe_source_rel(&scan.root, &rel) {
            continue;
        }
        let full = scan.root.join(&rel);
        let (maybe_text, read_len) = read_source_capped(&full, left);
        bytes_used = bytes_used.saturating_add(read_len);
        let Some(text) = maybe_text else {
            continue;
        };

        let ext = Path::new(&rel)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();

        let mut record = |kind: GuiSourceKind, rule: &'static MappingRule, pat: &str, count: usize| {
            if count == 0 {
                return;
            }
            let key = (kind, pat.to_string());
            if !agg.contains_key(&key) && agg.len() >= MAX_HINTS {
                return;
            }
            let entry = agg.entry(key).or_insert_with(|| HintAgg {
                rule,
                occurrences: 0,
                source_files: Vec::new(),
                extra_sources: 0,
                last_file: String::new(),
            });
            entry.occurrences = entry.occurrences.saturating_add(count);
            if entry.last_file != rel {
                entry.last_file.clone_from(&rel);
                if entry.source_files.len() < MAX_SOURCES_PER_HINT {
                    entry.source_files.push(sanitize_source_label(&rel));
                } else {
                    entry.extra_sources = entry.extra_sources.saturating_add(1);
                }
            }
        };

        match ext.as_str() {
            "html" | "htm" | "jsx" | "tsx" | "vue" | "svelte" | "astro" => {
                scan_html_jsx_file(&text, &mut record);
            }
            "cpp" | "cc" | "cxx" | "h" | "hpp" | "qml" | "ui" => {
                scan_qt_file(&text, &ext, &mut record);
            }
            "py" => {
                scan_qt_file(&text, &ext, &mut record);
                scan_tk_file(&text, &ext, &mut record);
            }
            "tcl" | "tk" => {
                scan_tk_file(&text, &ext, &mut record);
            }
            _ => {}
        }
    }

    let mut hints: Vec<GuiMappingHint> = agg
        .into_iter()
        .map(|((kind, source_pattern), item)| GuiMappingHint {
            source_pattern,
            source_kind: kind.label(),
            category: item.rule.category,
            target_mapping: item.rule.for_target(target),
            notes: item.rule.notes,
            occurrences: item.occurrences,
            source_files: item.source_files,
            extra_sources: item.extra_sources,
        })
        .collect();

    // Sort: layouts first, then widgets, then descending occurrences, then pattern.
    hints.sort_by(|a, b| {
        let cat_ord = |c: &str| if c == "layout" { 0u8 } else { 1u8 };
        cat_ord(a.category)
            .cmp(&cat_ord(b.category))
            .then_with(|| b.occurrences.cmp(&a.occurrences))
            .then_with(|| a.source_pattern.cmp(&b.source_pattern))
    });

    (hints, bytes_used)
}

pub fn format_hint_sources(hint: &GuiMappingHint) -> String {
    if hint.source_files.is_empty() {
        return String::new();
    }
    let mut joined = hint.source_files.join(", ");
    if hint.extra_sources > 0 {
        joined.push_str(&format!(" (+{} more)", hint.extra_sources));
    }
    joined
}

fn sanitize_source_label(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !is_bidi_or_invisible(*c))
        .collect()
}

/// Render a standalone, compiling `src/ui_hints.rs` starter reference module
/// for `egui`, `iced`, or `slint` when at least one GUI hint was extracted.
pub fn render_gui_hints_stub(target: GuiTarget, hints: &[GuiMappingHint]) -> Option<String> {
    if hints.is_empty() {
        return None;
    }
    let mut out = String::new();
    out.push_str(&format!(
        "//! Auto-generated native GUI layout & widget mapping hints for `{}`.\n",
        target.display_name()
    ));
    out.push_str("//! Generated by rustport from detected HTML/JSX/SFC, Qt, or Tkinter/Tk sources.\n");
    out.push_str("//! Use this table alongside `PORTING_PLAN.md` while porting views into Rust.\n\n");
    out.push_str("#[allow(dead_code)]\n");
    out.push_str("#[derive(Debug, Clone, Copy)]\n");
    out.push_str("pub struct GuiMappingHint {\n");
    out.push_str("    pub category: &'static str,\n");
    out.push_str("    pub source_kind: &'static str,\n");
    out.push_str("    pub source_pattern: &'static str,\n");
    out.push_str("    pub target_mapping: &'static str,\n");
    out.push_str("    pub notes: &'static str,\n");
    out.push_str("    pub occurrences: usize,\n");
    out.push_str("}\n\n");
    out.push_str("#[allow(dead_code)]\n");
    out.push_str("pub const GUI_HINTS: &[GuiMappingHint] = &[\n");
    for h in hints {
        out.push_str(&format!(
            "    GuiMappingHint {{\n        category: \"{}\",\n        source_kind: \"{}\",\n        source_pattern: \"{}\",\n        target_mapping: \"{}\",\n        notes: \"{}\",\n        occurrences: {},\n    }},\n",
            safety::escape_rust_str(h.category),
            safety::escape_rust_str(h.source_kind),
            safety::escape_rust_str(&h.source_pattern),
            safety::escape_rust_str(h.target_mapping),
            safety::escape_rust_str(h.notes),
            h.occurrences,
        ));
    }
    out.push_str("];\n");
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::SafetyLimits;
    use crate::scanner;
    use std::env;

    #[test]
    fn extracts_html_qt_and_tk_hints_for_egui_iced_and_slint() {
        let base = env::temp_dir().join(format!("rustport_gui_hints_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("src")).unwrap();

        fs::write(
            base.join("src/App.tsx"),
            r#"export function App(): Promise<A> {
  // <dialog>commented out</dialog>
  /* <select>also commented</select> */
  const url = "https://example.com";
  return (
    <div className="flex flex-col">
      <!-- <progress value="50" /> -->
      <nav>Header</nav>
      <h1>Title</h1>
      <label>Name</label>
      <form>
        <input type="text" />
        <input type="checkbox" />
        <input type="range" />
        <input type="submit" value="Go" />
        <input type="hidden" name="csrf" value="abc" />
        <button>Save</button>
      </form>
    </div>
  );
}
"#,
        )
        .unwrap();

        fs::write(
            base.join("src/window.py"),
            r#"from PyQt6.QtWidgets import QMainWindow, QSplitter, QGroupBox, QVBoxLayout, QPushButton, QLineEdit, QSlider
# QProgressBar commented out
win = QMainWindow()
split = QSplitter()
box = QGroupBox()
layout = QVBoxLayout()
btn = QPushButton("Go")
edit = QLineEdit()
slider = QSlider()
"#,
        )
        .unwrap();

        fs::write(
            base.join("src/tool.py"),
            r#"import tkinter as tk
from tkinter import ttk
from typing import Text
# Button(root) commented out
root = tk.Tk()
frame = ttk.Frame(root)
frame.grid(row=0, column=0)
btn = ttk.Button(frame, text="Run")
entry = ttk.Entry(frame)
"#,
        )
        .unwrap();

        let scan = scanner::scan_project(&base, &SafetyLimits::default()).unwrap();

        for target in [GuiTarget::Egui, GuiTarget::Iced, GuiTarget::Slint] {
            let (hints, used) = extract_gui_hints(&scan, target, 4 * 1024 * 1024, |_| true);
            assert!(used > 0);
            assert!(
                hints
                    .iter()
                    .any(|h| h.source_kind == "HTML/JSX/SFC" && h.source_pattern == "<button>"),
                "missing HTML button hint for {:?}: {hints:?}",
                target
            );
            assert!(
                hints.iter().any(|h| h.source_kind == "HTML/JSX/SFC"
                    && h.source_pattern == "<input type=\"button\">"),
                "missing <input type=submit> button hint for {:?}: {hints:?}",
                target
            );
            assert!(
                hints.iter().any(|h| h.source_kind == "HTML/JSX/SFC"
                    && h.source_pattern == "<label>/<h1-h6>/<p>/<span>"),
                "missing RULE_LABEL hint for {:?}: {hints:?}",
                target
            );
            // Promise<A> must NOT false-positive as <a>
            assert!(
                !hints.iter().any(|h| h.source_pattern == "<a>"),
                "Promise<A> false-positived as <a>: {hints:?}"
            );
            // Commented-out tags must NOT trigger
            assert!(
                !hints.iter().any(|h| matches!(
                    h.source_pattern.as_str(),
                    "<dialog>" | "<select>" | "<progress>" | "QProgressBar"
                )),
                "commented tags leaked into hints: {hints:?}"
            );
            // `from typing import Text` must NOT false-positive as Tk Text widget
            assert!(
                !hints
                    .iter()
                    .any(|h| h.source_kind == "Tkinter/Tk" && h.source_pattern == "Text"),
                "typing.Text false-positived as Tk Text: {hints:?}"
            );
            // New Qt widgets (QMainWindow, QSplitter, QGroupBox)
            assert!(
                hints
                    .iter()
                    .any(|h| h.source_kind == "Qt" && h.source_pattern == "QMainWindow"),
                "missing QMainWindow hint"
            );
            assert!(
                hints
                    .iter()
                    .any(|h| h.source_kind == "Qt" && h.source_pattern == "QSplitter"),
                "missing QSplitter hint"
            );
            assert!(
                hints
                    .iter()
                    .any(|h| h.source_kind == "Qt" && h.source_pattern == "QGroupBox"),
                "missing QGroupBox hint"
            );
            assert!(
                hints
                    .iter()
                    .any(|h| h.source_kind == "Qt" && h.source_pattern == "QVBoxLayout"),
                "missing Qt layout hint for {:?}",
                target
            );
            assert!(
                hints
                    .iter()
                    .any(|h| h.source_kind == "Tkinter/Tk" && h.source_pattern == ".grid(...)"),
                "missing Tk grid hint for {:?}",
                target
            );
            let stub = render_gui_hints_stub(target, &hints).expect("stub");
            assert!(stub.contains("pub const GUI_HINTS"), "{stub}");
            assert!(stub.contains("pub notes: &'static str,"), "{stub}");
            assert!(stub.contains("notes: \"Clickable action trigger\""), "{stub}");
            match target {
                GuiTarget::Egui => assert!(stub.contains("ui.vertical"), "{stub}"),
                GuiTarget::Iced => assert!(stub.contains("column!"), "{stub}"),
                GuiTarget::Slint => assert!(stub.contains("VerticalBox"), "{stub}"),
            }
        }

        // Respects --only filter
        let (scoped, _) =
            extract_gui_hints(&scan, GuiTarget::Egui, 4 * 1024 * 1024, |rel| rel == "src/tool.py");
        assert!(
            scoped.iter().all(|h| h.source_kind == "Tkinter/Tk"),
            "{scoped:?}"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn scans_qml_ui_xml_and_tcl_tk_files() {
        let base = env::temp_dir().join(format!("rustport_gui_qml_tcl_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("ui")).unwrap();

        fs::write(
            base.join("ui/Main.qml"),
            r#"import QtQuick.Layouts
// SpinBox { }
/* ProgressBar { } */
ColumnLayout {
    Button { text: "OK" }
    Slider { from: 0; to: 100 }
}
"#,
        )
        .unwrap();

        fs::write(
            base.join("ui/form.ui"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<ui version="4.0">
  <!-- <widget class="QProgressBar" name="ignored" /> -->
  <widget class="QDialog" name="Prefs">
    <layout class="QGridLayout" name="gridLayout" />
    <widget class="QCheckBox" name="chk" />
  </widget>
</ui>
"#,
        )
        .unwrap();

        fs::write(
            base.join("ui/app.tcl"),
            r#"# canvas .ignored
ttk::frame .f
ttk::button .f.b -text "Run"
ttk::entry .f.e
label .f.l -text "Hi"
checkbutton .f.c
radiobutton .f.r
scale .f.s
menu .m
grid .f.b -row 0 -column 0
pack .f -side left
"#,
        )
        .unwrap();

        let scan = scanner::scan_project(&base, &SafetyLimits::default()).unwrap();
        let (hints, _) = extract_gui_hints(&scan, GuiTarget::Slint, 4 * 1024 * 1024, |_| true);

        for expected in [
            "ColumnLayout",
            "Slider",
            "QDialog",
            "QGridLayout",
            "QCheckBox",
            "ttk::frame",
            "ttk::button",
            "ttk::entry",
            "label",
            "checkbutton",
            "radiobutton",
            "scale",
            "menu",
            "grid",
            "pack",
        ] {
            assert!(
                hints.iter().any(|h| h.source_pattern == expected),
                "missing expected hint '{expected}': {hints:?}"
            );
        }
        // Commented-out patterns must be skipped
        for forbidden in ["SpinBox", "ProgressBar", "QProgressBar", "canvas"] {
            assert!(
                !hints.iter().any(|h| h.source_pattern == forbidden),
                "commented hint '{forbidden}' leaked: {hints:?}"
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn debits_bytes_on_non_utf8_and_caps_sources_per_hint() {
        let base = env::temp_dir().join(format!("rustport_gui_budget_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("src")).unwrap();

        // Non-UTF-8 file with .html extension should still debit bytes_used
        fs::write(base.join("src/00_bad.html"), [0xFFu8, 0xFE, 0xFD, 0xFC, 0xFB]).unwrap();
        // 8 files with <button> to test MAX_SOURCES_PER_HINT = 6 + extra_sources = 2
        for i in 1..=8 {
            fs::write(
                base.join(format!("src/p{i:02}.html")),
                "<button>Click</button>",
            )
            .unwrap();
        }

        let scan = scanner::scan_project(&base, &SafetyLimits::default()).unwrap();
        let (hints, used) = extract_gui_hints(&scan, GuiTarget::Egui, 4 * 1024 * 1024, |_| true);
        let btn = hints
            .iter()
            .find(|h| h.source_pattern == "<button>")
            .expect("button hint");
        assert_eq!(btn.occurrences, 8);
        assert_eq!(btn.source_files.len(), MAX_SOURCES_PER_HINT);
        assert_eq!(btn.extra_sources, 2);
        assert!(format_hint_sources(btn).ends_with("(+2 more)"));
        // 5 bytes from 00_bad.html + 8 * 22 bytes from p01..p08 = 181 bytes
        assert_eq!(used, 5 + 8 * 22);

        // Path traversal guard check
        assert!(!is_safe_source_rel(&base, "../outside.html"));
        assert!(!is_safe_source_rel(&base, "src/../p01.html"));
        assert!(!is_safe_source_rel(&base, "/etc/passwd"));
        assert!(!is_safe_source_rel(&base, "C:\\Windows\\win.ini"));

        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_intermediate_directory() {
        use std::os::unix::fs::symlink;
        let base = env::temp_dir().join(format!("rustport_gui_sym_{}", std::process::id()));
        let outside = env::temp_dir().join(format!("rustport_gui_out_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&outside);
        fs::create_dir_all(&base).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.html"), "<button>Secret</button>").unwrap();
        symlink(&outside, base.join("linked")).unwrap();

        assert!(!is_safe_source_rel(&base, "linked/secret.html"));

        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn mutated_gui_hints_never_panics_seeded_lcg() {
        let mut seed: u64 = 0x5EED_601D_CAFE_BEEF;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            seed
        };
        let corpus = [
            "<button><input type=\"checkbox\"><form><dialog><!-- comment -->",
            "QVBoxLayout QPushButton QLineEdit QComboBox // comment",
            "import tkinter as tk\nFrame(r) Button(r) Entry(r) .grid(row=0)",
            "ColumnLayout { Button {} Slider {} }",
            "ttk::button .b -text \"Go\"\ngrid .b -row 0",
        ];
        for _ in 0..120 {
            let mut s = corpus[(next() as usize) % corpus.len()].to_string();
            for _ in 0..8 {
                let b = (next() % 128) as u8 as char;
                s.push(b);
            }
            let mut total = 0usize;
            scan_html_jsx_file(&s, &mut |_, _, _, c| total = total.saturating_add(c));
            scan_qt_file(&s, "qml", &mut |_, _, _, c| total = total.saturating_add(c));
            scan_tk_file(&s, "py", &mut |_, _, _, c| total = total.saturating_add(c));
            scan_tk_file(&s, "tcl", &mut |_, _, _, c| total = total.saturating_add(c));
            let _ = total;
        }
    }
}
