//! Native GUI layout & widget mapping hints for `egui`, `iced`, and `slint`.
//!
//! Scans HTML, JSX/TSX, Vue/Svelte/Astro SFC, Qt (C++/PyQt/PySide/QML/UI XML),
//! and Tkinter/Tk source files (read-only, symlink-safe, bounded) to detect
//! common layouts and interactive widgets, mapping them to idiomatic `egui`,
//! `iced`, or `slint` constructs in `PORTING_PLAN.md` and `src/ui_hints.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::Path;

use crate::safety;
use crate::scanner::ProjectScan;

use super::backend_routes::is_bidi_or_invisible;

const MAX_SCAN_FILES: usize = 500;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_HINTS: usize = 128;
const MAX_SOURCES_PER_HINT: usize = 6;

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

fn read_source_capped(path: &Path, cap: u64) -> Option<(String, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if is_reparse_or_symlink(&meta) || !meta.is_file() {
        return None;
    }
    let limit = cap.min(MAX_FILE_BYTES);
    if limit == 0 || meta.len() > limit {
        return None;
    }
    let mut file = safety::open_file_nofollow(path).ok()?;
    let fmeta = file.metadata().ok()?;
    if !fmeta.is_file() || fmeta.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    file.by_ref()
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > limit {
        return None;
    }
    let len = bytes.len() as u64;
    let text = String::from_utf8(bytes).ok()?;
    Some((text, len))
}

fn count_case_insensitive_tag(lower: &str, tag: &str) -> usize {
    let needle = format!("<{tag}");
    let bytes = lower.as_bytes();
    let nlen = needle.len();
    let mut count = 0;
    let mut pos = 0;
    while let Some(idx) = lower[pos..].find(&needle) {
        let end = pos + idx + nlen;
        let next = bytes.get(end).copied();
        if matches!(next, Some(b' ' | b'>' | b'/' | b'\t' | b'\n' | b'\r') | None) {
            count += 1;
        }
        pos = end;
    }
    count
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

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn scan_html_jsx_file(
    text: &str,
    record: &mut impl FnMut(GuiSourceKind, &'static MappingRule, &str, usize),
) {
    let lower = text.to_ascii_lowercase();

    // Layout patterns
    let nav_hits = count_case_insensitive_tag(&lower, "nav")
        + count_case_insensitive_tag(&lower, "header")
        + count_case_insensitive_tag(&lower, "footer")
        + count_case_insensitive_tag(&lower, "aside");
    if nav_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_PANEL_NAV, "<nav>/<header>/<aside>", nav_hits);
    }

    let form_hits = count_case_insensitive_tag(&lower, "form");
    if form_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_GRID, "<form>", form_hits);
    }

    let flex_row_hits = lower.matches("flex-row").count()
        + lower.matches("display: flex").count()
        + lower.matches("display:flex").count();
    if flex_row_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_HSTACK, "flex / flex-row", flex_row_hits);
    }

    let flex_col_hits = lower.matches("flex-col").count()
        + lower.matches("flex-direction: column").count()
        + lower.matches("flex-direction:column").count();
    if flex_col_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_VSTACK, "flex-col / column", flex_col_hits);
    }

    let grid_hits = lower.matches("grid-cols-").count()
        + lower.matches("display: grid").count()
        + lower.matches("display:grid").count();
    if grid_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_GRID, "CSS grid / grid-cols-*", grid_hits);
    }

    let dialog_hits = count_case_insensitive_tag(&lower, "dialog");
    if dialog_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_DIALOG, "<dialog>", dialog_hits);
    }

    let scroll_hits = lower.matches("overflow-y-auto").count()
        + lower.matches("overflow-auto").count()
        + lower.matches("overflow-scroll").count();
    if scroll_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_SCROLL, "overflow-scroll/auto", scroll_hits);
    }

    // Widgets
    let button_hits = count_case_insensitive_tag(&lower, "button");
    if button_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_BUTTON, "<button>", button_hits);
    }

    let checkbox_hits = lower.matches("type=\"checkbox\"").count()
        + lower.matches("type='checkbox'").count();
    if checkbox_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_CHECKBOX, "<input type=\"checkbox\">", checkbox_hits);
    }

    let radio_hits =
        lower.matches("type=\"radio\"").count() + lower.matches("type='radio'").count();
    if radio_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_RADIO, "<input type=\"radio\">", radio_hits);
    }

    let range_hits =
        lower.matches("type=\"range\"").count() + lower.matches("type='range'").count();
    if range_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_SLIDER, "<input type=\"range\">", range_hits);
    }

    let number_hits =
        lower.matches("type=\"number\"").count() + lower.matches("type='number'").count();
    if number_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_SPINBOX, "<input type=\"number\">", number_hits);
    }

    let total_input = count_case_insensitive_tag(&lower, "input");
    let text_input_hits =
        total_input.saturating_sub(checkbox_hits + radio_hits + range_hits + number_hits);
    if text_input_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_TEXT_INPUT, "<input>", text_input_hits);
    }

    let textarea_hits = count_case_insensitive_tag(&lower, "textarea");
    if textarea_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_TEXT_AREA, "<textarea>", textarea_hits);
    }

    let select_hits = count_case_insensitive_tag(&lower, "select");
    if select_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_SELECT, "<select>", select_hits);
    }

    let progress_hits = count_case_insensitive_tag(&lower, "progress");
    if progress_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_PROGRESS, "<progress>", progress_hits);
    }

    let table_hits = count_case_insensitive_tag(&lower, "table");
    if table_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_TABLE_LIST, "<table>", table_hits);
    }

    let img_hits = count_case_insensitive_tag(&lower, "img")
        + count_case_insensitive_tag(&lower, "svg")
        + count_case_insensitive_tag(&lower, "canvas");
    if img_hits > 0 {
        record(GuiSourceKind::HtmlJsx, &RULE_IMAGE, "<img>/<svg>/<canvas>", img_hits);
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
    let qt_table: &[(&str, &MappingRule)] = &[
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
        let hits = count_ident_occurrences(text, sym);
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
            let hits = count_ident_occurrences(text, sym);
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
    let is_tk_python = ext == "py"
        && (text.contains("tkinter")
            || text.contains("Tkinter")
            || text.contains("customtkinter")
            || text.contains("ttk."));
    let is_tcl_tk = matches!(ext, "tcl" | "tk");
    if !is_tk_python && !is_tcl_tk {
        return;
    }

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
        let hits = count_ident_occurrences(text, sym);
        if hits > 0 {
            record(GuiSourceKind::Tk, rule, sym, hits);
        }
    }

    let grid_hits = text.matches(".grid(").count();
    if grid_hits > 0 {
        record(GuiSourceKind::Tk, &RULE_GRID, ".grid(...)", grid_hits);
    }
    let pack_left_hits = text.matches("side=tk.LEFT").count()
        + text.matches("side=\"left\"").count()
        + text.matches("side='left'").count()
        + text.matches("side=LEFT").count();
    if pack_left_hits > 0 {
        record(GuiSourceKind::Tk, &RULE_HSTACK, ".pack(side=left)", pack_left_hits);
    }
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

    // Key: (source_kind, source_pattern) -> (rule, occurrences, files)
    let mut agg: BTreeMap<(GuiSourceKind, String), (&'static MappingRule, usize, BTreeSet<String>)> =
        BTreeMap::new();
    let mut bytes_used: u64 = 0;

    for rel in candidate_files.into_iter().take(MAX_SCAN_FILES) {
        let left = remaining_bytes.saturating_sub(bytes_used);
        if left == 0 {
            break;
        }
        let full = scan.root.join(&rel);
        let Some((text, read_len)) = read_source_capped(&full, left) else {
            continue;
        };
        bytes_used = bytes_used.saturating_add(read_len);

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
            let entry = agg.entry(key).or_insert((rule, 0, BTreeSet::new()));
            entry.1 = entry.1.saturating_add(count);
            entry.2.insert(rel.clone());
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
        .map(|((kind, source_pattern), (rule, occurrences, files))| {
            let total_files = files.len();
            let source_files: Vec<String> = files
                .into_iter()
                .take(MAX_SOURCES_PER_HINT)
                .map(|s| sanitize_source_label(&s))
                .collect();
            let extra_sources = total_files.saturating_sub(source_files.len());
            GuiMappingHint {
                source_pattern,
                source_kind: kind.label(),
                category: rule.category,
                target_mapping: rule.for_target(target),
                notes: rule.notes,
                occurrences,
                source_files,
                extra_sources,
            }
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
    out.push_str("    pub occurrences: usize,\n");
    out.push_str("}\n\n");
    out.push_str("#[allow(dead_code)]\n");
    out.push_str("pub const GUI_HINTS: &[GuiMappingHint] = &[\n");
    for h in hints {
        out.push_str(&format!(
            "    GuiMappingHint {{\n        category: \"{}\",\n        source_kind: \"{}\",\n        source_pattern: \"{}\",\n        target_mapping: \"{}\",\n        occurrences: {},\n    }},\n",
            safety::escape_rust_str(h.category),
            safety::escape_rust_str(h.source_kind),
            safety::escape_rust_str(&h.source_pattern),
            safety::escape_rust_str(h.target_mapping),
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
            r#"export function App() {
  return (
    <div className="flex flex-col">
      <nav>Header</nav>
      <form>
        <input type="text" />
        <input type="checkbox" />
        <input type="range" />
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
            r#"from PyQt6.QtWidgets import QVBoxLayout, QPushButton, QLineEdit, QSlider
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
                hints.iter().any(|h| h.source_kind == "HTML/JSX/SFC" && h.source_pattern == "<button>"),
                "missing HTML button hint for {:?}: {hints:?}",
                target
            );
            assert!(
                hints.iter().any(|h| h.source_kind == "Qt" && h.source_pattern == "QVBoxLayout"),
                "missing Qt layout hint for {:?}",
                target
            );
            assert!(
                hints.iter().any(|h| h.source_kind == "Tkinter/Tk" && h.source_pattern == ".grid(...)"),
                "missing Tk grid hint for {:?}",
                target
            );
            let stub = render_gui_hints_stub(target, &hints).expect("stub");
            assert!(stub.contains("pub const GUI_HINTS"), "{stub}");
            match target {
                GuiTarget::Egui => assert!(stub.contains("ui.vertical"), "{stub}"),
                GuiTarget::Iced => assert!(stub.contains("column!"), "{stub}"),
                GuiTarget::Slint => assert!(stub.contains("VerticalBox"), "{stub}"),
            }
        }

        // Respects --only filter
        let (scoped, _) =
            extract_gui_hints(&scan, GuiTarget::Egui, 4 * 1024 * 1024, |rel| rel == "src/tool.py");
        assert!(scoped.iter().all(|h| h.source_kind == "Tkinter/Tk"), "{scoped:?}");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn mutated_gui_hints_never_panics_seeded_lcg() {
        let mut seed: u64 = 0x5EED_601D_CAFE_BEEF;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed
        };
        let corpus = [
            "<button><input type=\"checkbox\"><form><dialog>",
            "QVBoxLayout QPushButton QLineEdit QComboBox",
            "import tkinter as tk\nFrame Button Entry .grid(row=0)",
            "ColumnLayout { Button {} Slider {} }",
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
            let _ = total;
        }
    }
}
