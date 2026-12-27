//! Closed Two-Tier Native GUI Intermediate Representation (`egui` / `iced`).
//!
//! Tier 1 ([`LayoutNode`]) captures layout, styling, and widgets with **zero**
//! framework-specific fields (`egui` or `iced` types never appear here).
//! Tier 2 ([`InteractionContract`]) captures state slots and action signatures
//! derived from HTML/JSX/SFC interactive elements and handlers.
//!
//! All passes are deterministic, single-pass `O(n)`, and bounded by
//! [`MAX_GUI_IR_DEPTH`] and [`MAX_IR_NODES`].

use crate::config::ConversionContext;
use crate::html_parser::{self, Node};
use crate::jsx_convert;
use crate::safety::{
    self, LoweringLossCategory, OpaqueSpan, OpaqueSpanKind, OpaqueSpanReason, MAX_NESTING_DEPTH,
};
use crate::sfc_convert::{self, SfcFormat};
use crate::tailwind::{
    self, Align, Breakpoint, CustomTokenMap, Edges, LoweringLossCollector, ResponsiveLayoutRule,
    ScrollAxis, StyleFrame,
};

/// Maximum total IR nodes lowered per component to keep processing `O(n)` bounded.
pub const MAX_IR_NODES: usize = 4_096;
/// Maximum nesting depth for native GUI IR lowering and wrapper collapse (bounded <= `MAX_NESTING_DEPTH`).
pub const MAX_GUI_IR_DEPTH: usize = 64;
/// Maximum number of `<style>` or `<script>` summary comments kept per document.
pub const MAX_BLOCK_SUMMARIES: usize = 16;
/// Maximum number of state slots extracted per component.
pub const MAX_STATE_SLOTS: usize = 256;
/// Maximum number of action signatures extracted per component.
pub const MAX_ACTIONS: usize = 256;
/// Maximum number of opaque spans tracked per component.
pub const MAX_IR_OPAQUE_SPANS: usize = 64;
const MAX_INLINE_STYLE_DECLS: usize = 64;
const MAX_SUMMARY_CHARS: usize = 100;

/// Shared visual and responsive metadata attached uniformly to every [`LayoutNode`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeMeta {
    pub style: StyleFrame,
    pub dark: Option<Box<StyleFrame>>,
    pub hover: Option<Box<StyleFrame>>,
    pub active: Option<Box<StyleFrame>>,
    pub focus: Option<Box<StyleFrame>>,
    pub disabled: Option<Box<StyleFrame>>,
    pub dark_hover: Option<Box<StyleFrame>>,
    pub dark_active: Option<Box<StyleFrame>>,
    pub dark_focus: Option<Box<StyleFrame>>,
    pub dark_disabled: Option<Box<StyleFrame>>,
    pub padding: Edges,
    pub margin: Edges,
    pub responsive_rules: Vec<ResponsiveLayoutRule>,
    pub hidden: bool,
    /// True when the HTML/JSX/SFC element carries the `disabled` attribute.
    pub is_disabled: bool,
}

impl NodeMeta {
    /// Returns `true` when this node carries no visual styling, spacing,
    /// visibility, disabled state, or responsive metadata.
    pub fn is_unstyled(&self) -> bool {
        self.style == StyleFrame::default()
            && self.dark.is_none()
            && self.hover.is_none()
            && self.active.is_none()
            && self.focus.is_none()
            && self.disabled.is_none()
            && self.dark_hover.is_none()
            && self.dark_active.is_none()
            && self.dark_focus.is_none()
            && self.dark_disabled.is_none()
            && self.padding == Edges::default()
            && self.margin == Edges::default()
            && self.responsive_rules.is_empty()
            && !self.hidden
            && !self.is_disabled
    }
}

/// Primary layout direction for a [`LayoutNode::Container`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// Closed set of native GUI leaf widget kinds (Tier 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeafKind {
    Text,
    Heading,
    Button,
    Input,
    Checkbox,
    ImagePlaceholder,
}

/// Tier 1 closed layout tree — strictly framework-agnostic.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutNode {
    Container {
        meta: NodeMeta,
        axis: Axis,
        wrap: bool,
        align: Option<Align>,
        justify: Option<Align>,
        gap: Option<f32>,
        children: Vec<LayoutNode>,
    },
    Grid {
        meta: NodeMeta,
        cols: u16,
        gap: Option<f32>,
        responsive_cols: Vec<(Breakpoint, u16)>,
        children: Vec<LayoutNode>,
    },
    Scroll {
        meta: NodeMeta,
        vertical: bool,
        horizontal: bool,
        child: Box<LayoutNode>,
    },
    Leaf {
        meta: NodeMeta,
        kind: LeafKind,
        label: String,
        placeholder: Option<String>,
        action_id: Option<String>,
        state_slot_id: Option<String>,
    },
}

/// Closed scalar types for Tier 2 [`StateSlot`] fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateValueType {
    Bool,
    Int,
    Float,
    String,
}

impl StateValueType {
    pub fn rust_type(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Int => "i64",
            Self::Float => "f64",
            Self::String => "String",
        }
    }
}

/// Closed scalar literal value for deterministic Tier 2 state mutations.
#[derive(Debug, Clone, PartialEq)]
pub enum StateLiteral {
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
}

impl StateLiteral {
    pub fn value_type(&self) -> StateValueType {
        match self {
            Self::Bool(_) => StateValueType::Bool,
            Self::Int(_) => StateValueType::Int,
            Self::Float(_) => StateValueType::Float,
            Self::String(_) => StateValueType::String,
        }
    }

    /// Render a deterministic Rust literal expression matching [`StateValueType::rust_type`].
    pub fn to_rust_expr(&self) -> String {
        match self {
            Self::Bool(b) => {
                if *b {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            Self::Int(n) => format!("{n}_i64"),
            Self::Float(f) => {
                let clean = if f.is_finite() { *f } else { 0.0 };
                let s = format!("{clean}");
                if s.contains('.') || s.contains('e') || s.contains('E') {
                    format!("{s}_f64")
                } else {
                    format!("{s}.0_f64")
                }
            }
            Self::String(s) => {
                if s.is_empty() {
                    "String::new()".to_string()
                } else {
                    format!(
                        "\"{}\".to_string()",
                        safety::escape_rust_string_literal(s)
                    )
                }
            }
        }
    }
}

/// Deterministic state mutation lowered from a simple literal setter or boolean toggle.
#[derive(Debug, Clone, PartialEq)]
pub enum DeterministicEffect {
    SetLiteral {
        slot_ident: String,
        value: StateLiteral,
    },
    ToggleBool {
        slot_ident: String,
    },
}

/// Tier 2 state slot bound to an interactive widget (input, checkbox, etc.).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateSlot {
    pub ident: String,
    pub value_type: StateValueType,
    /// Escaped Rust literal expression used in `Default::default()`.
    pub initial_literal: String,
}

/// Tier 2 action signature bound to a button click or DOM `on*` event handler.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionSignature {
    pub ident: String,
    pub source_event: String,
    /// Single-line sanitized summary safe to embed in a `//` comment.
    pub comment_summary: String,
    /// Optional deterministic state mutation when click handler matches a known slot type-safely.
    pub deterministic_effect: Option<DeterministicEffect>,
}

/// Tier 2 interaction contract: state slots + action signatures.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InteractionContract {
    pub state_slots: Vec<StateSlot>,
    pub actions: Vec<ActionSignature>,
}

/// Complete lowered GUI component ready for target-specific code emission.
#[derive(Debug, Clone)]
pub struct GuiDocument {
    pub component_name: String,
    pub root: LayoutNode,
    pub contract: InteractionContract,
    pub style_summaries: Vec<String>,
    pub script_summaries: Vec<String>,
    pub opaque_spans: Vec<OpaqueSpan>,
    pub losses: LoweringLossCollector,
}

/// Lower standalone HTML source into a [`GuiDocument`].
pub fn lower_html(
    source: &str,
    source_file: &str,
    component_name: &str,
    custom: &CustomTokenMap,
) -> GuiDocument {
    lower_html_with_context(source, source_file, component_name, custom, None)
}

/// Lower standalone HTML source into a [`GuiDocument`] with an optional `ConversionContext`.
pub fn lower_html_with_context(
    source: &str,
    source_file: &str,
    component_name: &str,
    custom: &CustomTokenMap,
    mapping_ctx: Option<&mut ConversionContext<'_>>,
) -> GuiDocument {
    let nodes = html_parser::parse_nodes(source);
    lower_parsed_nodes_with_bindings(&nodes, source_file, component_name, custom, &[], mapping_ctx)
}

/// Lower JSX/TSX source into a [`GuiDocument`].
pub fn lower_jsx(
    source: &str,
    source_file: &str,
    component_name: &str,
    custom: &CustomTokenMap,
) -> GuiDocument {
    lower_jsx_with_context(source, source_file, component_name, custom, None)
}

/// Lower JSX/TSX source into a [`GuiDocument`] with an optional `ConversionContext`.
pub fn lower_jsx_with_context(
    source: &str,
    source_file: &str,
    component_name: &str,
    custom: &CustomTokenMap,
    mapping_ctx: Option<&mut ConversionContext<'_>>,
) -> GuiDocument {
    let nodes = jsx_convert::extract_jsx_roots(source);
    let bindings = extract_top_level_state_bindings(source, false);
    lower_parsed_nodes_with_bindings(
        &nodes,
        source_file,
        component_name,
        custom,
        &bindings,
        mapping_ctx,
    )
}

/// Lower a Vue, Svelte, or Astro SFC into a [`GuiDocument`].
pub fn lower_sfc(
    source: &str,
    format: SfcFormat,
    source_file: &str,
    component_name: &str,
    custom: &CustomTokenMap,
) -> GuiDocument {
    lower_sfc_with_context(source, format, source_file, component_name, custom, None)
}

/// Lower a Vue, Svelte, or Astro SFC into a [`GuiDocument`] with an optional `ConversionContext`.
pub fn lower_sfc_with_context(
    source: &str,
    format: SfcFormat,
    source_file: &str,
    component_name: &str,
    custom: &CustomTokenMap,
    mapping_ctx: Option<&mut ConversionContext<'_>>,
) -> GuiDocument {
    let (nodes, scripts) = sfc_convert::extract_sfc_nodes(source, format);
    let mut bindings = Vec::new();
    if matches!(format, SfcFormat::Vue) {
        for script in &scripts {
            let mut found = extract_top_level_state_bindings(script, true);
            bindings.append(&mut found);
            if bindings.len() >= MAX_STATE_SLOTS {
                bindings.truncate(MAX_STATE_SLOTS);
                break;
            }
        }
    }
    let mut doc = lower_parsed_nodes_with_bindings(
        &nodes,
        source_file,
        component_name,
        custom,
        &bindings,
        mapping_ctx,
    );
    for script in scripts {
        if doc.script_summaries.len() >= MAX_BLOCK_SUMMARIES {
            break;
        }
        let summary = format!(
            "SFC <script> ({} bytes): {}",
            script.len(),
            sanitize_single_line(&script, MAX_SUMMARY_CHARS)
        );
        doc.script_summaries.push(summary);
    }
    doc
}

/// Core shared lowering pipeline from [`html_parser::Node`] trees into [`GuiDocument`].
pub fn lower_parsed_nodes(
    nodes: &[Node],
    source_file: &str,
    component_name: &str,
    custom: &CustomTokenMap,
) -> GuiDocument {
    lower_parsed_nodes_with_bindings(nodes, source_file, component_name, custom, &[], None)
}

fn lower_parsed_nodes_with_bindings(
    nodes: &[Node],
    source_file: &str,
    component_name: &str,
    custom: &CustomTokenMap,
    state_bindings: &[ExtractedStateBinding],
    mapping_ctx: Option<&mut ConversionContext<'_>>,
) -> GuiDocument {
    let mut ctx = LowerCtx {
        _source_file: source_file,
        custom,
        mapping_ctx,
        node_count: 0,
        contract: InteractionContract::default(),
        style_summaries: Vec::new(),
        script_summaries: Vec::new(),
        opaque_spans: Vec::new(),
        losses: LoweringLossCollector::new(),
        next_slot_id: 1,
        next_action_id: 1,
        binding_map: Vec::new(),
    };

    for binding in state_bindings {
        if let Some(slot_ident) = ctx.alloc_state_slot(
            &binding.var_name,
            binding.literal.value_type(),
            binding.literal.to_rust_expr(),
        ) {
            ctx.binding_map.push(StateBindingEntry {
                js_var: binding.var_name.clone(),
                setter_name: binding.setter_name.clone(),
                slot_ident,
            });
        }
    }

    let mut lowered = Vec::new();
    for node in nodes {
        ctx.lower_node(node, 0, &mut lowered);
    }

    let root = if lowered.is_empty() {
        LayoutNode::Container {
            meta: NodeMeta::default(),
            axis: Axis::Vertical,
            wrap: false,
            align: None,
            justify: None,
            gap: None,
            children: Vec::new(),
        }
    } else if lowered.len() == 1 {
        lowered.remove(0)
    } else {
        LayoutNode::Container {
            meta: NodeMeta::default(),
            axis: Axis::Vertical,
            wrap: false,
            align: None,
            justify: None,
            gap: None,
            children: lowered,
        }
    };

    let collapsed = collapse_unstyled_wrappers(root, 0);

    GuiDocument {
        component_name: component_name.to_string(),
        root: collapsed,
        contract: ctx.contract,
        style_summaries: ctx.style_summaries,
        script_summaries: ctx.script_summaries,
        opaque_spans: ctx.opaque_spans,
        losses: ctx.losses,
    }
}

/// Recursively collapse single-child unstyled [`LayoutNode::Container`] wrappers.
/// Bounded by [`MAX_GUI_IR_DEPTH`].
pub fn collapse_unstyled_wrappers(node: LayoutNode, depth: usize) -> LayoutNode {
    if depth >= MAX_GUI_IR_DEPTH.min(MAX_NESTING_DEPTH) {
        return node;
    }
    match node {
        LayoutNode::Container {
            meta,
            axis,
            wrap,
            align,
            justify,
            gap,
            children,
        } => {
            let mut collapsed_children: Vec<LayoutNode> = children
                .into_iter()
                .map(|c| collapse_unstyled_wrappers(c, depth + 1))
                .collect();
            let is_transparent_wrapper = collapsed_children.len() == 1
                && meta.is_unstyled()
                && !wrap
                && align.is_none()
                && justify.is_none()
                && gap.is_none();
            if is_transparent_wrapper {
                collapsed_children.remove(0)
            } else {
                LayoutNode::Container {
                    meta,
                    axis,
                    wrap,
                    align,
                    justify,
                    gap,
                    children: collapsed_children,
                }
            }
        }
        LayoutNode::Grid {
            meta,
            cols,
            gap,
            responsive_cols,
            children,
        } => LayoutNode::Grid {
            meta,
            cols,
            gap,
            responsive_cols,
            children: children
                .into_iter()
                .map(|c| collapse_unstyled_wrappers(c, depth + 1))
                .collect(),
        },
        LayoutNode::Scroll {
            meta,
            vertical,
            horizontal,
            child,
        } => LayoutNode::Scroll {
            meta,
            vertical,
            horizontal,
            child: Box::new(collapse_unstyled_wrappers(*child, depth + 1)),
        },
        leaf @ LayoutNode::Leaf { .. } => leaf,
    }
}

#[derive(Debug, Clone)]
struct ExtractedStateBinding {
    var_name: String,
    setter_name: Option<String>,
    literal: StateLiteral,
}

#[derive(Debug, Clone)]
struct StateBindingEntry {
    js_var: String,
    setter_name: Option<String>,
    slot_ident: String,
}

struct LowerCtx<'a, 'b> {
    _source_file: &'a str,
    custom: &'a CustomTokenMap,
    mapping_ctx: Option<&'a mut ConversionContext<'b>>,
    node_count: usize,
    contract: InteractionContract,
    style_summaries: Vec<String>,
    script_summaries: Vec<String>,
    opaque_spans: Vec<OpaqueSpan>,
    losses: LoweringLossCollector,
    next_slot_id: usize,
    next_action_id: usize,
    binding_map: Vec<StateBindingEntry>,
}

impl<'a, 'b> LowerCtx<'a, 'b> {
    fn record_opaque(&mut self, kind: OpaqueSpanKind, token: &str, reason: OpaqueSpanReason) {
        self.losses.record(LoweringLossCategory::UnmappedToken, token);
        if self.opaque_spans.len() < MAX_IR_OPAQUE_SPANS {
            self.opaque_spans.push(OpaqueSpan {
                kind,
                byte_offset: 0,
                reason,
            });
        }
    }

    fn alloc_state_slot(
        &mut self,
        hint: &str,
        value_type: StateValueType,
        initial_literal: String,
    ) -> Option<String> {
        if self.contract.state_slots.len() >= MAX_STATE_SLOTS {
            self.record_opaque(
                OpaqueSpanKind::GuiTree,
                "state_slot_cap_exceeded",
                OpaqueSpanReason::ItemCap,
            );
            return None;
        }
        let base = safety::sanitize_ident(hint);
        let base = if base.is_empty() {
            format!("field_{}", self.next_slot_id)
        } else {
            base
        };
        let mut ident = base.clone();
        while self
            .contract
            .state_slots
            .iter()
            .any(|slot| slot.ident == ident)
        {
            self.next_slot_id += 1;
            ident = format!("{base}_{}", self.next_slot_id);
        }
        self.next_slot_id += 1;
        self.contract.state_slots.push(StateSlot {
            ident: ident.clone(),
            value_type,
            initial_literal,
        });
        Some(ident)
    }

    fn alloc_action(
        &mut self,
        hint: &str,
        source_event: &str,
        raw_handler: &str,
    ) -> Option<String> {
        if self.contract.actions.len() >= MAX_ACTIONS {
            self.record_opaque(
                OpaqueSpanKind::GuiTree,
                "action_cap_exceeded",
                OpaqueSpanReason::ItemCap,
            );
            return None;
        }
        let base = safety::sanitize_ident(hint);
        let base = if base.is_empty() {
            format!("action_{}", self.next_action_id)
        } else {
            base
        };
        let mut ident = base.clone();
        while self.contract.actions.iter().any(|a| a.ident == ident) {
            self.next_action_id += 1;
            ident = format!("{base}_{}", self.next_action_id);
        }
        self.next_action_id += 1;
        let deterministic_effect = if is_click_event(source_event) {
            parse_deterministic_effect(
                raw_handler,
                &self.binding_map,
                &self.contract.state_slots,
                &mut self.losses,
            )
        } else {
            None
        };
        self.contract.actions.push(ActionSignature {
            ident: ident.clone(),
            source_event: sanitize_single_line(source_event, 32),
            comment_summary: sanitize_single_line(raw_handler, MAX_SUMMARY_CHARS),
            deterministic_effect,
        });
        Some(ident)
    }

    fn lower_node(&mut self, node: &Node, depth: usize, out: &mut Vec<LayoutNode>) {
        if depth >= MAX_GUI_IR_DEPTH.min(MAX_NESTING_DEPTH) {
            self.record_opaque(
                OpaqueSpanKind::GuiTree,
                "max_nesting_depth_exceeded",
                OpaqueSpanReason::DepthCap,
            );
            return;
        }
        if self.node_count >= MAX_IR_NODES {
            self.record_opaque(
                OpaqueSpanKind::GuiTree,
                "max_ir_nodes_exceeded",
                OpaqueSpanReason::ItemCap,
            );
            return;
        }
        match node {
            Node::Text(text) => {
                let cleaned = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !cleaned.is_empty() {
                    self.node_count += 1;
                    out.push(LayoutNode::Leaf {
                        meta: NodeMeta::default(),
                        kind: LeafKind::Text,
                        label: cleaned,
                        placeholder: None,
                        action_id: None,
                        state_slot_id: None,
                    });
                }
            }
            Node::Comment(_) => {}
            Node::Fragment(children) => {
                for child in children {
                    self.lower_node(child, depth + 1, out);
                }
            }
            Node::Conditional { cond, then, else_ } => {
                self.record_opaque(
                    OpaqueSpanKind::GuiTree,
                    &format!("conditional:{cond}"),
                    OpaqueSpanReason::UnsupportedSyntax,
                );
                for child in then {
                    self.lower_node(child, depth + 1, out);
                }
                for child in else_ {
                    self.lower_node(child, depth + 1, out);
                }
            }
            Node::List {
                collection, body, ..
            } => {
                self.record_opaque(
                    OpaqueSpanKind::GuiTree,
                    &format!("list:{collection}"),
                    OpaqueSpanReason::UnsupportedSyntax,
                );
                for child in body {
                    self.lower_node(child, depth + 1, out);
                }
            }
            Node::Expr(expr) => {
                self.node_count += 1;
                out.push(LayoutNode::Leaf {
                    meta: NodeMeta::default(),
                    kind: LeafKind::Text,
                    label: format!("{{{}}}", sanitize_single_line(expr, 64)),
                    placeholder: None,
                    action_id: None,
                    state_slot_id: None,
                });
            }
            Node::Children => {
                self.record_opaque(
                    OpaqueSpanKind::GuiTree,
                    "children_slot",
                    OpaqueSpanReason::UnsupportedSyntax,
                );
            }
            Node::Element {
                tag,
                attrs,
                children,
                ..
            } => self.lower_element(tag, attrs, children, depth, out),
        }
    }

    fn lower_element(
        &mut self,
        tag: &str,
        attrs: &[(String, Option<String>)],
        children: &[Node],
        depth: usize,
        out: &mut Vec<LayoutNode>,
    ) {
        let lower_tag = tag.to_ascii_lowercase();
        if matches!(lower_tag.as_str(), "head" | "meta" | "link" | "title" | "noscript") {
            return;
        }
        if lower_tag == "style" {
            if self.style_summaries.len() < MAX_BLOCK_SUMMARIES {
                let raw_bytes = collect_raw_text_bytes(children);
                let text = collect_inline_text(children);
                let summary = format!(
                    "embedded <style> ({raw_bytes} bytes): {}",
                    sanitize_single_line(&text, MAX_SUMMARY_CHARS)
                );
                self.style_summaries.push(summary);
            }
            return;
        }
        if lower_tag == "script" {
            if self.script_summaries.len() < MAX_BLOCK_SUMMARIES {
                let raw_bytes = collect_raw_text_bytes(children);
                let text = collect_inline_text(children);
                let summary = format!(
                    "embedded <script> ({raw_bytes} bytes): {}",
                    sanitize_single_line(&text, MAX_SUMMARY_CHARS)
                );
                self.script_summaries.push(summary);
            }
            return;
        }
        if matches!(lower_tag.as_str(), "html" | "body") {
            for child in children {
                self.lower_node(child, depth + 1, out);
            }
            return;
        }

        // Single-hop ASCII-case-insensitive `[mappings.gui_tags]` lookup into closed 26-tag allowlist.
        let lower_tag = self
            .mapping_ctx
            .as_deref_mut()
            .and_then(|c| c.resolve_gui_tag(tag))
            .unwrap_or(lower_tag);

        // Compile Tailwind classes from `class` or `className`. If the attribute
        // carries internal JSX expression sentinels (`\u{2}...`), extract any
        // static template tokens safely and record a `dynamic_class` loss.
        let raw_class = find_attr(attrs, "class").or_else(|| find_attr(attrs, "className"));
        let (class_attr_owned, had_dynamic_class) = match raw_class {
            Some(raw) if raw.contains('\u{2}') || raw.contains('\u{3}') => {
                (extract_static_class_tokens(raw), true)
            }
            Some(raw) => (raw.to_string(), false),
            None => (String::new(), false),
        };
        if had_dynamic_class {
            self.losses
                .record(LoweringLossCategory::UnmappedToken, "dynamic_class");
        }
        let compiled = tailwind::compile_classes(&class_attr_owned, self.custom);
        for loss in &compiled.losses {
            self.losses.record_loss(loss);
        }

        let frame_opt = |f: StyleFrame| {
            if f == StyleFrame::default() {
                None
            } else {
                Some(Box::new(f))
            }
        };

        let is_disabled = parse_bool_attr(attrs, "disabled");

        let mut meta = NodeMeta {
            style: compiled.base.clone(),
            dark: frame_opt(compiled.dark.clone()),
            hover: frame_opt(compiled.hover.clone()),
            active: frame_opt(compiled.active.clone()),
            focus: frame_opt(compiled.focus.clone()),
            disabled: frame_opt(compiled.disabled.clone()),
            dark_hover: frame_opt(compiled.dark_hover.clone()),
            dark_active: frame_opt(compiled.dark_active.clone()),
            dark_focus: frame_opt(compiled.dark_focus.clone()),
            dark_disabled: frame_opt(compiled.dark_disabled.clone()),
            padding: compiled.base.padding,
            margin: compiled.base.margin,
            responsive_rules: compiled.responsive_rules.clone(),
            hidden: compiled.hidden,
            is_disabled,
        };

        let mut axis = match compiled.direction {
            Some(tailwind::FlexDirection::Row) => Axis::Horizontal,
            Some(tailwind::FlexDirection::Column) => Axis::Vertical,
            None => {
                if compiled.is_flex {
                    Axis::Horizontal
                } else {
                    Axis::Vertical
                }
            }
        };
        let mut gap = compiled.base.gap;

        // Apply allowlisted inline `style="..."` declarations (standalone HTML).
        if let Some(raw_style) = find_attr(attrs, "style") {
            if raw_style.contains('\u{2}') || raw_style.contains('\u{3}') {
                self.losses
                    .record(LoweringLossCategory::InlineStyle, "style:dynamic");
            } else {
                apply_inline_style(
                    raw_style,
                    &mut meta,
                    &mut axis,
                    &mut gap,
                    self._source_file,
                    &mut self.losses,
                );
            }
        }

        // Extract inline `on*` event handler if present.
        let handler_attr = find_event_handler(attrs);

        // Leaf widget classification.
        match lower_tag.as_str() {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let label = collect_inline_text(children);
                self.node_count += 1;
                out.push(LayoutNode::Leaf {
                    meta,
                    kind: LeafKind::Heading,
                    label: if label.is_empty() {
                        lower_tag.clone()
                    } else {
                        label
                    },
                    placeholder: None,
                    action_id: None,
                    state_slot_id: None,
                });
                return;
            }
            "button" => {
                let label = collect_inline_text(children);
                let label = if label.is_empty() {
                    find_literal_attr(attrs, "aria-label")
                        .unwrap_or("Button")
                        .to_string()
                } else {
                    label
                };
                let static_disabled = is_static_bool_attr(attrs, "disabled");
                let action_id = if static_disabled && handler_attr.is_none() {
                    None
                } else {
                    let (ev_name, ev_body) = handler_attr.unwrap_or(("onclick", "button clicked"));
                    self.alloc_action(&format!("on_{label}"), ev_name, ev_body)
                };
                self.node_count += 1;
                out.push(LayoutNode::Leaf {
                    meta,
                    kind: LeafKind::Button,
                    label,
                    placeholder: None,
                    action_id,
                    state_slot_id: None,
                });
                return;
            }
            "input" | "textarea" => {
                let input_type = find_literal_attr(attrs, "type")
                    .unwrap_or("text")
                    .to_ascii_lowercase();
                let name_hint = find_literal_attr(attrs, "name")
                    .or_else(|| find_literal_attr(attrs, "id"))
                    .or_else(|| extract_sentinel_ident(attrs, "value"))
                    .or_else(|| extract_sentinel_ident(attrs, "checked"))
                    .or_else(|| find_literal_attr(attrs, "placeholder"))
                    .unwrap_or("input");
                if input_type == "checkbox" || input_type == "radio" {
                    let checked = parse_bool_attr(attrs, "checked");
                    let state_slot_id = self.alloc_state_slot(
                        name_hint,
                        StateValueType::Bool,
                        if checked { "true" } else { "false" }.to_string(),
                    );
                    let action_id = handler_attr
                        .and_then(|(ev, body)| self.alloc_action(&format!("on_{name_hint}"), ev, body));
                    let safe_fallback = state_slot_id.as_deref().unwrap_or(name_hint);
                    let label = find_literal_attr(attrs, "aria-label")
                        .or_else(|| find_literal_attr(attrs, "value"))
                        .unwrap_or(safe_fallback)
                        .to_string();
                    self.node_count += 1;
                    out.push(LayoutNode::Leaf {
                        meta,
                        kind: LeafKind::Checkbox,
                        label,
                        placeholder: None,
                        action_id,
                        state_slot_id,
                    });
                } else {
                    let init_val = find_literal_attr(attrs, "value").unwrap_or("");
                    let initial_literal = if init_val.is_empty() {
                        "String::new()".to_string()
                    } else {
                        format!("String::from(\"{}\")", safety::escape_rust_string_literal(init_val))
                    };
                    let state_slot_id = self.alloc_state_slot(
                        name_hint,
                        StateValueType::String,
                        initial_literal,
                    );
                    let action_id = handler_attr
                        .and_then(|(ev, body)| self.alloc_action(&format!("on_{name_hint}"), ev, body));
                    let placeholder = find_literal_attr(attrs, "placeholder").map(|s| s.to_string());
                    let safe_fallback = state_slot_id.as_deref().unwrap_or(name_hint);
                    let label = find_literal_attr(attrs, "aria-label")
                        .unwrap_or(safe_fallback)
                        .to_string();
                    self.node_count += 1;
                    out.push(LayoutNode::Leaf {
                        meta,
                        kind: LeafKind::Input,
                        label,
                        placeholder,
                        action_id,
                        state_slot_id,
                    });
                }
                return;
            }
            "img" | "svg" => {
                let alt = find_literal_attr(attrs, "alt")
                    .or_else(|| find_literal_attr(attrs, "aria-label"))
                    .or_else(|| find_literal_attr(attrs, "src"))
                    .unwrap_or("image")
                    .to_string();
                self.node_count += 1;
                out.push(LayoutNode::Leaf {
                    meta,
                    kind: LeafKind::ImagePlaceholder,
                    label: alt,
                    placeholder: None,
                    action_id: None,
                    state_slot_id: None,
                });
                return;
            }
            "p" | "span" | "label" | "a" | "small" | "strong" | "em" | "code" => {
                let has_element_children = children
                    .iter()
                    .any(|c| matches!(c, Node::Element { .. }));
                if !has_element_children {
                    let label = collect_inline_text(children);
                    if !label.is_empty() {
                        let action_id = handler_attr.and_then(|(ev, body)| {
                            self.alloc_action(&format!("on_{label}"), ev, body)
                        });
                        let kind = if lower_tag == "a" && action_id.is_some() {
                            LeafKind::Button
                        } else {
                            LeafKind::Text
                        };
                        self.node_count += 1;
                        out.push(LayoutNode::Leaf {
                            meta,
                            kind,
                            label,
                            placeholder: None,
                            action_id,
                            state_slot_id: None,
                        });
                        return;
                    }
                }
            }
            _ => {}
        }

        // Container / Grid / Scroll lowering.
        let mut child_nodes = Vec::new();
        for child in children {
            self.lower_node(child, depth + 1, &mut child_nodes);
        }

        // Attach container-level handler to contract if present.
        if let Some((ev, body)) = handler_attr {
            let _ = self.alloc_action(&format!("on_{lower_tag}"), ev, body);
        }

        let mut responsive_cols: Vec<(Breakpoint, u16)> = Vec::new();
        for rule in &meta.responsive_rules {
            if let Some(c) = rule.grid_cols {
                responsive_cols.push((rule.breakpoint, u16::from(c)));
            }
        }

        self.node_count += 1;
        let has_scroll = compiled.scroll != ScrollAxis::None;
        let inner = if let Some(cols) = compiled.grid_cols {
            LayoutNode::Grid {
                meta: if has_scroll {
                    NodeMeta::default()
                } else {
                    meta.clone()
                },
                cols: u16::from(cols),
                gap,
                responsive_cols,
                children: child_nodes,
            }
        } else {
            LayoutNode::Container {
                meta: if has_scroll {
                    NodeMeta::default()
                } else {
                    meta.clone()
                },
                axis,
                wrap: compiled.flex_wrap,
                align: compiled.align_items,
                justify: compiled.justify_content,
                gap,
                children: child_nodes,
            }
        };

        let final_node = match compiled.scroll {
            ScrollAxis::Vertical => LayoutNode::Scroll {
                meta,
                vertical: true,
                horizontal: false,
                child: Box::new(inner),
            },
            ScrollAxis::Horizontal => LayoutNode::Scroll {
                meta,
                vertical: false,
                horizontal: true,
                child: Box::new(inner),
            },
            ScrollAxis::Both => LayoutNode::Scroll {
                meta,
                vertical: true,
                horizontal: true,
                child: Box::new(inner),
            },
            ScrollAxis::None => inner,
        };

        out.push(final_node);
    }
}

fn find_attr<'a>(attrs: &'a [(String, Option<String>)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .and_then(|(_, v)| v.as_deref())
}

fn find_literal_attr<'a>(attrs: &'a [(String, Option<String>)], name: &str) -> Option<&'a str> {
    find_attr(attrs, name).filter(|v| !v.contains('\u{2}') && !v.contains('\u{3}'))
}

fn parse_bool_attr(attrs: &[(String, Option<String>)], name: &str) -> bool {
    attrs.iter().any(|(k, v)| {
        if !k.eq_ignore_ascii_case(name) {
            return false;
        }
        let Some(raw) = v.as_deref() else {
            return true;
        };
        let cleaned = raw
            .strip_prefix(crate::html_convert::BOOL_EXPR_SENTINEL)
            .or_else(|| raw.strip_prefix(crate::html_convert::VALUE_EXPR_SENTINEL))
            .unwrap_or(raw)
            .trim()
            .to_ascii_lowercase();
        !matches!(cleaned.as_str(), "false" | "0")
    })
}

fn is_static_bool_attr(attrs: &[(String, Option<String>)], name: &str) -> bool {
    attrs.iter().any(|(k, v)| {
        if !k.eq_ignore_ascii_case(name) {
            return false;
        }
        let Some(raw) = v.as_deref() else {
            return true;
        };
        let cleaned = raw
            .strip_prefix(crate::html_convert::BOOL_EXPR_SENTINEL)
            .or_else(|| raw.strip_prefix(crate::html_convert::VALUE_EXPR_SENTINEL))
            .unwrap_or(raw)
            .trim()
            .to_ascii_lowercase();
        cleaned.is_empty() || cleaned == "true" || cleaned == "1" || cleaned == name
    })
}

fn is_click_event(source_event: &str) -> bool {
    let lower = source_event.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "onclick" | "on_click" | "click" | "@click" | "v-on:click"
    )
}

fn is_js_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

fn parse_js_state_literal(raw: &str) -> Option<StateLiteral> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 256 {
        return None;
    }
    if s == "true" {
        return Some(StateLiteral::Bool(true));
    }
    if s == "false" {
        return Some(StateLiteral::Bool(false));
    }
    if (s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')) {
        if s.len() < 2 {
            return None;
        }
        let quote = s.as_bytes()[0];
        let inner = &s[1..s.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                let esc = chars.next()?;
                match esc {
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    '\'' => out.push('\''),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    _ => return None,
                }
            } else if ch as u32 == u32::from(quote) {
                return None;
            } else {
                out.push(ch);
            }
        }
        return Some(StateLiteral::String(out));
    }
    let num_body = s.strip_prefix('-').unwrap_or(s);
    if !num_body.is_empty() && num_body.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(n) = s.parse::<i64>() {
            return Some(StateLiteral::Int(n));
        }
    }
    if let Some((whole, frac)) = num_body.split_once('.') {
        if !whole.is_empty()
            && !frac.is_empty()
            && whole.bytes().all(|b| b.is_ascii_digit())
            && frac.bytes().all(|b| b.is_ascii_digit())
        {
            if let Ok(f) = s.parse::<f64>() {
                if f.is_finite() {
                    return Some(StateLiteral::Float(f));
                }
            }
        }
    }
    None
}

/// Bounded `O(n)` scanner extracting top-level React `useState` or Vue `ref` bindings
/// with scalar literal initializers. Skips nested helper scopes, shadowed names, and
/// non-literal initializers.
fn extract_top_level_state_bindings(source: &str, is_vue: bool) -> Vec<ExtractedStateBinding> {
    let limit = source.len().min(safety::MAX_BLOCK_SCAN_BYTES);
    let mut scan_end = limit;
    while scan_end > 0 && !source.is_char_boundary(scan_end) {
        scan_end -= 1;
    }
    let slice = &source[..scan_end];
    let bytes = slice.as_bytes();
    let max_depth: usize = if is_vue { 0 } else { 1 };

    let mut out: Vec<ExtractedStateBinding> = Vec::new();
    let mut seen_vars: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut shadowed_vars: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut brace_depth: usize = 0;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        // Skip line comments
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Skip block comments
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        // Skip string/template literals
        if b == b'"' || b == b'\'' || b == b'`' {
            let q = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if bytes[i] == q {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'{' {
            brace_depth = brace_depth.saturating_add(1);
            i += 1;
            continue;
        }
        if b == b'}' {
            brace_depth = brace_depth.saturating_sub(1);
            i += 1;
            continue;
        }

        // Check `const ` or `let ` at eligible top-level depth (byte-slice safe for multibyte UTF-8)
        let kw_len = if bytes[i..].starts_with(b"const ") {
            Some(6)
        } else if bytes[i..].starts_with(b"let ") {
            Some(4)
        } else {
            None
        };
        let is_word_start = i == 0
            || !(bytes[i - 1].is_ascii_alphanumeric()
                || bytes[i - 1] == b'_'
                || bytes[i - 1] == b'$');

        if let Some(klen) = kw_len {
            if is_word_start {
                let mut stmt_end = i + klen;
                let mut paren = 0usize;
                let mut bracket = 0usize;
                while stmt_end < bytes.len() {
                    let c = bytes[stmt_end];
                    if c == b'"' || c == b'\'' || c == b'`' {
                        let q = c;
                        stmt_end += 1;
                        while stmt_end < bytes.len() {
                            if bytes[stmt_end] == b'\\' {
                                stmt_end = (stmt_end + 2).min(bytes.len());
                                continue;
                            }
                            if bytes[stmt_end] == q {
                                stmt_end += 1;
                                break;
                            }
                            stmt_end += 1;
                        }
                        continue;
                    }
                    match c {
                        b'(' => paren += 1,
                        b')' => paren = paren.saturating_sub(1),
                        b'[' => bracket += 1,
                        b']' => bracket = bracket.saturating_sub(1),
                        b';' | b'\n' if paren == 0 && bracket == 0 => break,
                        b'{' if paren == 0 && bracket == 0 => break,
                        _ => {}
                    }
                    stmt_end += 1;
                }
                let stmt = slice[i + klen..stmt_end].trim();
                if let Some((lhs, rhs)) = stmt.split_once('=') {
                    let lhs = lhs.trim();
                    let rhs = rhs.trim();
                    if !rhs.starts_with('=') {
                        if !is_vue && lhs.starts_with('[') && lhs.ends_with(']') {
                            let inner = &lhs[1..lhs.len() - 1];
                            let mut parts = inner.split(',');
                            if let (Some(v), Some(setter), None) =
                                (parts.next(), parts.next(), parts.next())
                            {
                                let var_name = v.trim();
                                let setter_name = setter.trim();
                                if is_js_ident(var_name) && is_js_ident(setter_name) {
                                    if seen_vars.contains(var_name) {
                                        shadowed_vars.insert(var_name.to_string());
                                    } else if brace_depth <= max_depth {
                                        seen_vars.insert(var_name.to_string());
                                        if let Some(arg) =
                                            extract_call_arg(rhs, &["useState", "React.useState"])
                                        {
                                            if let Some(lit) = parse_js_state_literal(arg) {
                                                if out.len() < MAX_STATE_SLOTS {
                                                    out.push(ExtractedStateBinding {
                                                        var_name: var_name.to_string(),
                                                        setter_name: Some(setter_name.to_string()),
                                                        literal: lit,
                                                    });
                                                }
                                            }
                                        }
                                    } else {
                                        shadowed_vars.insert(var_name.to_string());
                                    }
                                }
                            }
                        } else if is_vue {
                            let var_name = lhs.split(':').next().unwrap_or(lhs).trim();
                            if is_js_ident(var_name) {
                                if seen_vars.contains(var_name) {
                                    shadowed_vars.insert(var_name.to_string());
                                } else if brace_depth <= max_depth {
                                    seen_vars.insert(var_name.to_string());
                                    if let Some(arg) = extract_call_arg(rhs, &["ref"]) {
                                        if let Some(lit) = parse_js_state_literal(arg) {
                                            if out.len() < MAX_STATE_SLOTS {
                                                out.push(ExtractedStateBinding {
                                                    var_name: var_name.to_string(),
                                                    setter_name: None,
                                                    literal: lit,
                                                });
                                            }
                                        }
                                    }
                                } else {
                                    shadowed_vars.insert(var_name.to_string());
                                }
                            }
                        }
                    }
                }
                i = stmt_end.max(i + 1);
                continue;
            }
        }
        i += 1;
    }

    if !shadowed_vars.is_empty() {
        out.retain(|b| !shadowed_vars.contains(&b.var_name));
    }
    out
}

fn extract_call_arg<'a>(rhs: &'a str, callees: &[&str]) -> Option<&'a str> {
    let mut rest = None;
    for callee in callees {
        if let Some(after) = rhs.strip_prefix(callee) {
            let after = after.trim_start();
            if after.starts_with('(') || after.starts_with('<') {
                rest = Some(after);
                break;
            }
        }
    }
    let mut after = rest?;
    // Skip optional TypeScript generic annotation `<...>`
    if after.starts_with('<') {
        let abytes = after.as_bytes();
        let mut depth = 0usize;
        let mut in_quote: Option<u8> = None;
        let mut escaped = false;
        let mut end_idx = None;
        for (idx, &b) in abytes.iter().enumerate() {
            if let Some(q) = in_quote {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == q {
                    in_quote = None;
                }
                continue;
            }
            match b {
                b'"' | b'\'' | b'`' => in_quote = Some(b),
                b'<' => depth += 1,
                b'>' => {
                    // Ignore arrow `=>` inside TypeScript function type generics
                    if idx > 0 && abytes[idx - 1] == b'=' {
                        continue;
                    }
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end_idx = Some(idx + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        after = after[end_idx?..].trim_start();
    }
    if !after.starts_with('(') {
        return None;
    }
    let inner = &after[1..];
    let mut depth = 1usize;
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    for (idx, &b) in inner.as_bytes().iter().enumerate() {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' | b'`' => in_quote = Some(b),
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(inner[..idx].trim());
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_arrow_wrapper(raw: &str) -> &str {
    let mut s = raw.trim();
    if let Some(idx) = s.find("=>") {
        let head = s[..idx].trim();
        let valid_head = head == "()"
            || (head.starts_with('(')
                && head.ends_with(')')
                && is_js_ident(head[1..head.len() - 1].trim()))
            || is_js_ident(head);
        if valid_head {
            s = s[idx + 2..].trim();
        }
    }
    if s.starts_with('{') && s.ends_with('}') && s.len() >= 2 {
        s = s[1..s.len() - 1].trim();
    }
    s.trim_end_matches(';').trim()
}

fn has_unquoted_semicolon(s: &str) -> bool {
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    for &b in s.as_bytes() {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' | b'`' => in_quote = Some(b),
            b';' => return true,
            _ => {}
        }
    }
    false
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(open_idx) != Some(&b'(') {
        return None;
    }
    let mut depth = 0usize;
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    for (idx, &b) in bytes.iter().enumerate().skip(open_idx) {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' | b'`' => in_quote = Some(b),
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_deterministic_effect(
    raw_handler: &str,
    binding_map: &[StateBindingEntry],
    state_slots: &[StateSlot],
    losses: &mut LoweringLossCollector,
) -> Option<DeterministicEffect> {
    if binding_map.is_empty() {
        return None;
    }
    let expr = strip_arrow_wrapper(raw_handler);
    if expr.is_empty() || has_unquoted_semicolon(expr) {
        return None;
    }

    // 1) React setter call: `setX(arg)`
    if let Some(open_idx) = expr.find('(') {
        if find_matching_paren(expr, open_idx) == Some(expr.len() - 1) {
            let callee = expr[..open_idx].trim();
            let arg = expr[open_idx + 1..expr.len() - 1].trim();
            if is_js_ident(callee) {
                if let Some(entry) = binding_map
                    .iter()
                    .find(|e| e.setter_name.as_deref() == Some(callee))
                {
                    let slot = state_slots.iter().find(|s| s.ident == entry.slot_ident)?;
                    // Check boolean toggle: `!x` or `v => !v` / `(v) => !v`
                    let is_toggle = if let Some(neg) = arg.strip_prefix('!') {
                        neg.trim() == entry.js_var
                    } else if let Some((p, body)) = arg.split_once("=>") {
                        let p = p.trim().trim_start_matches('(').trim_end_matches(')').trim();
                        let body = body.trim();
                        is_js_ident(p) && body.strip_prefix('!').map(str::trim) == Some(p)
                    } else {
                        false
                    };
                    if is_toggle {
                        if slot.value_type == StateValueType::Bool {
                            return Some(DeterministicEffect::ToggleBool {
                                slot_ident: slot.ident.clone(),
                            });
                        }
                        losses.record(
                            LoweringLossCategory::UnmappedToken,
                            &format!("effect:type_mismatch:{}", slot.ident),
                        );
                        return None;
                    }
                    if let Some(lit) = parse_js_state_literal(arg) {
                        if slot.value_type == lit.value_type() {
                            return Some(DeterministicEffect::SetLiteral {
                                slot_ident: slot.ident.clone(),
                                value: lit,
                            });
                        }
                        losses.record(
                            LoweringLossCategory::UnmappedToken,
                            &format!("effect:type_mismatch:{}", slot.ident),
                        );
                        return None;
                    }
                }
            }
        }
    }

    // 2) Vue assignment: `x = rhs` or `x.value = rhs`
    if let Some((lhs, rhs)) = expr.split_once('=') {
        let lhs = lhs.trim();
        let rhs = rhs.trim();
        if !rhs.starts_with('=')
            && !lhs.ends_with('!')
            && !lhs.ends_with('<')
            && !lhs.ends_with('>')
        {
            let var_name = lhs.strip_suffix(".value").unwrap_or(lhs).trim();
            if let Some(entry) = binding_map.iter().find(|e| e.js_var == var_name) {
                let slot = state_slots.iter().find(|s| s.ident == entry.slot_ident)?;
                if let Some(neg) = rhs.strip_prefix('!') {
                    let neg_var = neg.trim();
                    if neg_var == entry.js_var
                        || neg_var.strip_suffix(".value") == Some(entry.js_var.as_str())
                    {
                        if slot.value_type == StateValueType::Bool {
                            return Some(DeterministicEffect::ToggleBool {
                                slot_ident: slot.ident.clone(),
                            });
                        }
                        losses.record(
                            LoweringLossCategory::UnmappedToken,
                            &format!("effect:type_mismatch:{}", slot.ident),
                        );
                        return None;
                    }
                }
                if let Some(lit) = parse_js_state_literal(rhs) {
                    if slot.value_type == lit.value_type() {
                        return Some(DeterministicEffect::SetLiteral {
                            slot_ident: slot.ident.clone(),
                            value: lit,
                        });
                    }
                    losses.record(
                        LoweringLossCategory::UnmappedToken,
                        &format!("effect:type_mismatch:{}", slot.ident),
                    );
                    return None;
                }
            }
        }
    }

    None
}

fn extract_sentinel_ident<'a>(attrs: &'a [(String, Option<String>)], name: &str) -> Option<&'a str> {
    let raw = find_attr(attrs, name)?;
    let expr = raw
        .strip_prefix(crate::html_convert::VALUE_EXPR_SENTINEL)
        .or_else(|| raw.strip_prefix(crate::html_convert::BOOL_EXPR_SENTINEL))?
        .trim();
    if expr.is_empty()
        || !expr
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$')
    {
        return None;
    }
    Some(expr)
}

fn extract_static_class_tokens(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(crate::html_convert::TEMPLATE_EXPR_SENTINEL) {
        let fmt = rest.split('\u{3}').next().unwrap_or("");
        return fmt
            .split_whitespace()
            .filter(|tok| !tok.contains('{') && !tok.contains('}') && !tok.contains('\u{2}'))
            .collect::<Vec<_>>()
            .join(" ");
    }
    String::new()
}

fn find_event_handler(attrs: &[(String, Option<String>)]) -> Option<(&str, &str)> {
    for (k, v) in attrs {
        let lower = k.to_ascii_lowercase();
        if lower.len() > 2 && lower.starts_with("on") {
            let body = v
                .as_deref()
                .map(|raw| raw.trim_start_matches(crate::html_convert::HANDLER_SENTINEL))
                .unwrap_or("event");
            return Some((k.as_str(), body));
        }
    }
    None
}

fn collect_raw_text_bytes(children: &[Node]) -> usize {
    let mut total = 0usize;
    collect_raw_text_bytes_rec(children, 0, &mut total);
    total
}

fn collect_raw_text_bytes_rec(children: &[Node], depth: usize, total: &mut usize) {
    if depth >= MAX_GUI_IR_DEPTH.min(MAX_NESTING_DEPTH) {
        return;
    }
    for child in children.iter().take(256) {
        match child {
            Node::Text(t) | Node::Expr(t) => *total = total.saturating_add(t.len()),
            Node::Element { children, .. } | Node::Fragment(children) => {
                collect_raw_text_bytes_rec(children, depth + 1, total);
            }
            _ => {}
        }
    }
}

fn collect_inline_text(children: &[Node]) -> String {
    let mut parts = Vec::new();
    collect_inline_text_rec(children, 0, &mut parts);
    parts
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn collect_inline_text_rec(children: &[Node], depth: usize, out: &mut Vec<String>) {
    if depth >= MAX_GUI_IR_DEPTH.min(MAX_NESTING_DEPTH) || out.len() >= 128 {
        return;
    }
    for child in children {
        if out.len() >= 128 {
            break;
        }
        match child {
            Node::Text(t) => {
                let trimmed = t.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                }
            }
            Node::Expr(e) => out.push(format!("{{{}}}", sanitize_single_line(e, 48))),
            Node::Element { children, .. } | Node::Fragment(children) => {
                collect_inline_text_rec(children, depth + 1, out);
            }
            _ => {}
        }
    }
}

fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    let cleaned = safety::strip_control_and_bidi(raw);
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for ch in collapsed.chars().take(max_chars) {
        out.push(ch);
    }
    if collapsed.chars().count() > max_chars {
        out.push_str("...");
    }
    out
}

fn apply_inline_style(
    style_attr: &str,
    meta: &mut NodeMeta,
    axis: &mut Axis,
    gap: &mut Option<f32>,
    _source_file: &str,
    losses: &mut LoweringLossCollector,
) {
    for decl in style_attr.split(';').take(MAX_INLINE_STYLE_DECLS) {
        let trimmed = decl.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((raw_prop, raw_val)) = trimmed.split_once(':') else {
            continue;
        };
        let prop = raw_prop.trim().to_ascii_lowercase();
        let val = raw_val.trim();
        if val.is_empty() {
            continue;
        }
        match prop.as_str() {
            "background" | "background-color" => {
                if let Some(c) = tailwind::parse_css_color(val) {
                    meta.style.bg = Some(c);
                } else {
                    losses.record(LoweringLossCategory::InlineStyle, &format!("style:{prop}"));
                }
            }
            "color" => {
                if let Some(c) = tailwind::parse_css_color(val) {
                    meta.style.text_color = Some(c);
                } else {
                    losses.record(LoweringLossCategory::InlineStyle, "style:color");
                }
            }
            "border-color" => {
                if let Some(c) = tailwind::parse_css_color(val) {
                    meta.style.border_color = Some(c);
                }
            }
            "border-width" => {
                if let Some(px) = tailwind::parse_css_length_px(val) {
                    meta.style.border_width = Some(px);
                }
            }
            "border-radius" => {
                if let Some(px) = tailwind::parse_css_length_px(val) {
                    meta.style.border_radius = Some(px);
                }
            }
            "padding" => {
                if let Some(px) = tailwind::parse_css_length_px(val) {
                    meta.padding = Edges { top: px, right: px, bottom: px, left: px };
                    meta.style.padding = meta.padding;
                }
            }
            "padding-top" => {
                if let Some(px) = tailwind::parse_css_length_px(val) {
                    meta.padding.top = px;
                    meta.style.padding.top = px;
                }
            }
            "padding-right" => {
                if let Some(px) = tailwind::parse_css_length_px(val) {
                    meta.padding.right = px;
                    meta.style.padding.right = px;
                }
            }
            "padding-bottom" => {
                if let Some(px) = tailwind::parse_css_length_px(val) {
                    meta.padding.bottom = px;
                    meta.style.padding.bottom = px;
                }
            }
            "padding-left" => {
                if let Some(px) = tailwind::parse_css_length_px(val) {
                    meta.padding.left = px;
                    meta.style.padding.left = px;
                }
            }
            "margin" => {
                if let Some(px) = tailwind::parse_css_length_px(val) {
                    meta.margin = Edges { top: px, right: px, bottom: px, left: px };
                    meta.style.margin = meta.margin;
                }
            }
            "gap" => {
                if let Some(px) = tailwind::parse_css_length_px(val) {
                    *gap = Some(px);
                    meta.style.gap = Some(px);
                }
            }
            "font-size" => {
                if let Some(px) = tailwind::parse_css_length_px(val) {
                    meta.style.font_size = Some(px);
                }
            }
            "flex-direction" => match val.to_ascii_lowercase().as_str() {
                "row" => *axis = Axis::Horizontal,
                "column" => *axis = Axis::Vertical,
                _ => {}
            },
            "display" => {
                if val.eq_ignore_ascii_case("none") {
                    meta.hidden = true;
                }
            }
            "opacity" => {
                if let Ok(op) = val.parse::<f32>() {
                    if op.is_finite() {
                        meta.style.opacity = Some(op.clamp(0.0, 1.0));
                    }
                }
            }
            _ => {
                losses.record(LoweringLossCategory::InlineStyle, &format!("style:{prop}"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_html_with_tailwind_inline_style_and_handlers() {
        let html = r#"
            <style>.hero { color: red; }</style>
            <script>console.log("hi");</script>
            <div class="flex flex-row gap-4 p-4 bg-slate-900 text-white">
                <h1>Dashboard</h1>
                <input name="email" type="text" placeholder="you@example.com" />
                <input name="agree" type="checkbox" checked />
                <button onclick="submitForm()">Save</button>
            </div>
        "#;
        let doc = lower_html(html, "index.html", "Dashboard", &CustomTokenMap::default());
        assert_eq!(doc.style_summaries.len(), 1);
        assert_eq!(doc.script_summaries.len(), 1);
        assert_eq!(doc.contract.state_slots.len(), 2);
        assert_eq!(doc.contract.actions.len(), 1);
        assert_eq!(doc.contract.actions[0].source_event, "onclick");
        match &doc.root {
            LayoutNode::Container {
                axis,
                gap,
                children,
                meta,
                ..
            } => {
                assert_eq!(*axis, Axis::Horizontal);
                assert_eq!(*gap, Some(16.0));
                assert_eq!(meta.padding, Edges { top: 16.0, right: 16.0, bottom: 16.0, left: 16.0 });
                assert!(meta.style.bg.is_some());
                assert_eq!(children.len(), 4);
            }
            other => panic!("expected Container root, got {other:?}"),
        }
    }

    #[test]
    fn collapses_single_child_unstyled_wrappers_recursively() {
        let html = "<div><div><section><button>Click</button></section></div></div>";
        let doc = lower_html(html, "wrap.html", "Wrap", &CustomTokenMap::default());
        match doc.root {
            LayoutNode::Leaf {
                kind: LeafKind::Button,
                label,
                ..
            } => assert_eq!(label, "Click"),
            other => panic!("expected collapsed Button leaf, got {other:?}"),
        }
    }


    #[test]
    fn strips_internal_jsx_sentinels_from_input_and_checkbox_slots() {
        let jsx = r#"
export function SearchBar() {
  const [searchQuery, setSearchQuery] = useState("");
  const [onlyOpen, setOnlyOpen] = useState(true);
  return (
    <div className={`flex gap-2 ${extra}`} style={dynStyle}>
      <input type="text" value={searchQuery} placeholder="Search..." />
      <input type="text" value={form.email} />
      <input type="checkbox" checked={onlyOpen} />
      <input type="checkbox" checked={false} />
      <button aria-label={btnLabel} disabled={false}></button>
    </div>
  );
}
"#;
        let doc = lower_jsx(jsx, "SearchBar.tsx", "SearchBar", &CustomTokenMap::default());
        let search_slot = doc
            .contract
            .state_slots
            .iter()
            .find(|s| s.ident == "search_query")
            .expect("expected search_query slot from value={searchQuery}");
        assert_eq!(search_slot.initial_literal, "String::new()");

        let email_slot = doc
            .contract
            .state_slots
            .iter()
            .find(|s| s.ident == "form_email")
            .expect("expected form_email slot from value={form.email}");
        assert_eq!(email_slot.initial_literal, "String::new()");

        let check_true = doc
            .contract
            .state_slots
            .iter()
            .find(|s| s.ident == "only_open")
            .expect("expected only_open slot from checked={onlyOpen}");
        assert_eq!(check_true.initial_literal, "true");

        let check_false = doc
            .contract
            .state_slots
            .iter()
            .find(|s| s.initial_literal == "false")
            .expect("expected checked={false} to evaluate to false");
        assert_eq!(check_false.value_type, StateValueType::Bool);

        // No control bytes (STX/ETX) may leak into any slot or emitted GUI code.
        for slot in &doc.contract.state_slots {
            assert!(!slot.ident.contains('\u{2}') && !slot.ident.contains('\u{3}'));
            assert!(
                !slot.initial_literal.contains('\u{2}') && !slot.initial_literal.contains('\u{3}')
            );
        }
        let egui_code = crate::gui_emit::emit_gui_module(&doc, crate::gui_emit::NativeGuiTarget::Egui);
        assert!(!egui_code.contains('\u{2}') && !egui_code.contains('\u{3}'));
        // disabled={false} must emit add_enabled(true, ...)
        assert!(egui_code.contains(r#"ui.add_enabled(true, egui::Button::new("Button"))"#), "{egui_code}");
        // Dynamic className and dynamic style must be recorded as losses (not silently dropped).
        assert!(doc.losses.entries().iter().any(|e| e.token == "dynamic_class"));
        let sentinel_nodes = vec![Node::Element {
            tag: "div".to_string(),
            attrs: vec![("style".to_string(), Some("\u{2}valexpr\u{2}dynStyle".to_string()))],
            children: vec![Node::Element {
                tag: "button".to_string(),
                attrs: vec![("aria-label".to_string(), Some("\u{2}valexpr\u{2}lbl".to_string()))],
                children: vec![],
                self_closing: false,
            }],
            self_closing: false,
        }];
        let sentinel_doc = lower_parsed_nodes(&sentinel_nodes, "sentinel.tsx", "Sentinel", &CustomTokenMap::default());
        assert!(sentinel_doc.losses.entries().iter().any(|e| e.token == "style:dynamic"));
        let sentinel_egui = crate::gui_emit::emit_gui_module(&sentinel_doc, crate::gui_emit::NativeGuiTarget::Egui);
        assert!(!sentinel_egui.contains('\u{2}') && !sentinel_egui.contains('\u{3}'));
        assert!(sentinel_egui.contains(r#"egui::Button::new("Button")"#), "{sentinel_egui}");
    }

    #[test]
    fn enforces_bounded_depth_and_records_opaque_span() {
        let mut html = String::new();
        let depth = MAX_GUI_IR_DEPTH + 10;
        for _ in 0..depth {
            html.push_str("<div class=\"p-1\">");
        }
        html.push_str("<span>Deep</span>");
        for _ in 0..depth {
            html.push_str("</div>");
        }
        let doc = lower_html(&html, "deep.html", "Deep", &CustomTokenMap::default());
        assert!(
            doc.opaque_spans.iter().any(|s| s.kind == OpaqueSpanKind::GuiTree)
                || !doc.losses.format_file_comments().is_empty(),
            "deep nesting should be bounded without stack overflow"
        );
    }

    #[test]
    fn lowers_jsx_and_inline_style_allowlist() {
        let jsx = r#"
            export function Card() {
                return (
                    <div className="grid grid-cols-2 md:grid-cols-4 gap-2" style="background-color: #112233; z-index: 99">
                        <p>Hello</p>
                        <button onClick={() => save()}>Go</button>
                    </div>
                );
            }
        "#;
        let doc = lower_jsx(jsx, "Card.tsx", "Card", &CustomTokenMap::default());
        assert!(!doc.losses.format_file_comments().is_empty(), "z-index should record loss");
        match &doc.root {
            LayoutNode::Grid {
                cols,
                responsive_cols,
                meta,
                ..
            } => {
                assert_eq!(*cols, 2);
                assert_eq!(responsive_cols, &vec![(Breakpoint::Md, 4)]);
                assert!(meta.style.bg.is_some());
            }
            other => panic!("expected Grid root, got {other:?}"),
        }
    }

    #[test]
    fn distinguishes_html_disabled_attr_from_tailwind_disabled_modifier_and_keeps_sfc_scripts() {
        let html = r#"
            <div>
                <button class="disabled:opacity-50">EnabledStyled</button>
                <button disabled>ActuallyDisabled</button>
            </div>
        "#;
        let doc = lower_html(html, "btn.html", "Btns", &CustomTokenMap::default());
        if let LayoutNode::Container { children, .. } = &doc.root {
            assert_eq!(children.len(), 2);
            match &children[0] {
                LayoutNode::Leaf { meta, .. } => {
                    assert!(!meta.is_disabled, "disabled: Tailwind class must not set is_disabled");
                    assert!(meta.disabled.is_some());
                }
                other => panic!("expected leaf, got {other:?}"),
            }
            match &children[1] {
                LayoutNode::Leaf { meta, .. } => {
                    assert!(meta.is_disabled, "HTML disabled attribute must set is_disabled");
                }
                other => panic!("expected leaf, got {other:?}"),
            }
        } else {
            panic!("expected Container root");
        }

        let sfc = "<script setup>const x = 1;</script><template><button>Hi</button></template>";
        let sfc_doc = lower_sfc(sfc, SfcFormat::Vue, "App.vue", "App", &CustomTokenMap::default());
        assert_eq!(sfc_doc.script_summaries.len(), 1);
    }

    #[test]
    fn lowers_top_level_react_use_state_vue_ref_and_type_checked_deterministic_effects() {
        let jsx = r#"
// Multibyte UTF-8 comment — em-dash boundary check
export function CounterPanel() {
  const [open, setOpen] = useState(false);
  const [count, setCount] = useState(0);
  const [ratio, setRatio] = useState(1.5);
  const [title, setTitle] = useState("Ready");
  function nestedHelper() {
    const [ignored, setIgnored] = useState(true);
    return ignored;
  }
  return (
    <div>
      <button onClick={() => setOpen(!open)}>Toggle</button>
      <button onClick={() => setCount(42)}>SetCount</button>
      <button onClick={() => setRatio(2.25)}>SetRatio</button>
      <button onClick={() => setTitle("Done")}>SetTitle</button>
      <button onClick={() => setCount("oops")}>Mismatch</button>
      <button disabled>Locked</button>
    </div>
  );
}
"#;
        let doc = lower_jsx(jsx, "CounterPanel.tsx", "CounterPanel", &CustomTokenMap::default());
        assert!(doc.contract.state_slots.iter().any(|s| s.ident == "open" && s.value_type == StateValueType::Bool));
        assert!(doc.contract.state_slots.iter().any(|s| s.ident == "count" && s.value_type == StateValueType::Int));
        assert!(doc.contract.state_slots.iter().any(|s| s.ident == "ratio" && s.value_type == StateValueType::Float && s.value_type.rust_type() == "f64"));
        assert!(doc.contract.state_slots.iter().any(|s| s.ident == "title" && s.value_type == StateValueType::String));
        assert!(!doc.contract.state_slots.iter().any(|s| s.ident == "ignored"));

        assert!(doc.contract.actions.iter().any(|a| a.deterministic_effect == Some(DeterministicEffect::ToggleBool { slot_ident: "open".to_string() })));
        assert!(doc.contract.actions.iter().any(|a| a.deterministic_effect == Some(DeterministicEffect::SetLiteral { slot_ident: "count".to_string(), value: StateLiteral::Int(42) })));
        assert!(doc.contract.actions.iter().any(|a| a.deterministic_effect == Some(DeterministicEffect::SetLiteral { slot_ident: "ratio".to_string(), value: StateLiteral::Float(2.25) })));
        assert!(doc.contract.actions.iter().any(|a| a.deterministic_effect == Some(DeterministicEffect::SetLiteral { slot_ident: "title".to_string(), value: StateLiteral::String("Done".to_string()) })));
        let mismatch = doc.contract.actions.iter().find(|a| a.ident == "on_mismatch").unwrap();
        assert!(mismatch.deterministic_effect.is_none());
        assert!(doc.losses.entries().iter().any(|l| l.token.contains("effect:type_mismatch:count")));
        assert!(!doc.contract.actions.iter().any(|a| a.ident == "on_locked"));

        let vue = r#"
<template>
  <div>
    <button @click="open = !open">Toggle</button>
    <button @click="count = 7">Seven</button>
  </div>
</template>
<script setup>
const open = ref(false);
const count = ref(0);
</script>
"#;
        let vdoc = lower_sfc(vue, SfcFormat::Vue, "Panel.vue", "Panel", &CustomTokenMap::default());
        assert!(vdoc.contract.actions.iter().any(|a| a.deterministic_effect == Some(DeterministicEffect::ToggleBool { slot_ident: "open".to_string() })));
        assert!(vdoc.contract.actions.iter().any(|a| a.deterministic_effect == Some(DeterministicEffect::SetLiteral { slot_ident: "count".to_string(), value: StateLiteral::Int(7) })));
    }

    #[test]
    fn goldfish_audit_edge_cases_generics_backticks_semicolons_and_compound_calls() {
        let src = r#"
export function EdgePanel() {
    const templateNote = `semi; brace { inside backtick`;
    const [fnVal, setFnVal] = useState<() => void>(0);
    const [msg, setMsg] = useState("init");
    return (
        <div>
            <button onClick={() => setMsg("a;b")}>SemiOk</button>
            <button onClick={() => setMsg("a") + setFnVal(1)}>CompoundReject</button>
        </div>
    );
}
"#;
        let doc = lower_jsx(src, "src/EdgePanel.tsx", "EdgePanel", &CustomTokenMap::default());
        assert!(doc.contract.state_slots.iter().any(|s| s.ident == "fn_val" && s.value_type == StateValueType::Int), "slots: {:?}", doc.contract.state_slots);
        assert!(doc.contract.state_slots.iter().any(|s| s.ident == "msg" && s.value_type == StateValueType::String), "slots: {:?}", doc.contract.state_slots);
        assert!(
            doc.contract.actions.iter().any(|a| a.deterministic_effect == Some(DeterministicEffect::SetLiteral {
                slot_ident: "msg".to_string(),
                value: StateLiteral::String("a;b".to_string()),
            })),
            "semicolon inside string literal must lower cleanly: {:?}", doc.contract.actions
        );
        // Compound expression `setMsg("a") + setFnVal(1)` must NOT produce a deterministic effect.
        let det_count = doc.contract.actions.iter().filter(|a| a.deterministic_effect.is_some()).count();
        assert_eq!(det_count, 1, "compound call must not lower deterministically: {:?}", doc.contract.actions);
    }


    #[test]
    fn gui_tags_mapping_lowers_leaf_and_container_across_egui_iced_and_slint() {
        let cfg = crate::config::parse_config(
            r#"
config_version = 2
[mappings.gui_tags]
UiButton = "button"
CardShell = "section"
"#,
        )
        .unwrap();
        let src = r#"<CardShell><UiButton>Save</UiButton><UnknownWidget>Hi</UnknownWidget></CardShell>"#;
        let mut stats = crate::config::MappingStats::default();
        let mut ctx = crate::config::ConversionContext {
            rules: &cfg.mappings,
            stats: Some(&mut stats),
        };
        let doc = lower_html_with_context(
            src,
            "page.html",
            "Page",
            &CustomTokenMap::default(),
            Some(&mut ctx),
        );
        assert_eq!(stats.applied.gui_tags, 2);
        assert_eq!(stats.unmapped_counts.get("UnknownWidget").copied(), Some(1));

        for target in [
            crate::gui_emit::NativeGuiTarget::Egui,
            crate::gui_emit::NativeGuiTarget::Iced,
            crate::gui_emit::NativeGuiTarget::Slint,
        ] {
            let emitted = crate::gui_emit::emit_gui_module(&doc, target);
            assert!(
                emitted.contains("Save"),
                "expected lowered button label for {target:?}: {emitted}"
            );
        }
    }
}
