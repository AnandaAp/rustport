//! Pure-Rust HTML -> Rust UI markup converter (Dioxus RSX, Leptos view!, Yew html!).
//!
//! Also renders the semantic JSX nodes produced by `jsx_convert`
//! (conditionals, list maps, event handlers, expression children) into
//! each target's idiom. Anything not trivially mappable stays a visible
//! TODO placeholder; nothing is silently dropped.

use crate::config::ConversionContext;
use crate::frameworks::HtmlTarget;
use crate::html_parser::{is_void_tag, parse_nodes, Node};
use crate::safety;

/// Sentinel prefix marking an attribute value as a JS event handler body.
/// Written by `jsx_convert`; never present in HTML/SFC input.
pub const HANDLER_SENTINEL: &str = "\u{2}handler\u{2}";
/// Sentinel prefix marking an attribute value as a JSX `key={expr}`.
pub const KEY_SENTINEL: &str = "\u{2}key\u{2}";
/// Sentinel prefix marking a JSX spread attribute `{...props}`; the rest of
/// the value is the spread expression text.
pub const SPREAD_SENTINEL: &str = "\u{2}spread\u{2}";
/// Sentinel prefix marking a JSX `ref={expr}` attribute value.
pub const REF_SENTINEL: &str = "\u{2}ref\u{2}";
/// Sentinel prefix marking a conditional class attribute
/// (`className={cond ? "a" : "b"}`); payload fields are separated by
/// `\u{3}`: condition, then-class, else-class, original expression.
pub const COND_CLASS_SENTINEL: &str = "\u{2}condclass\u{2}";
/// Sentinel prefix marking a non-spread JSX attribute expression container
/// (`<div {expr} />`), kept visible instead of dropped.
pub const ATTR_EXPR_SENTINEL: &str = "\u{2}attrexpr\u{2}";
/// Sentinel prefix marking a dynamic HTML boolean attribute (`checked={done}`,
/// `disabled={!ready}`).
pub const BOOL_EXPR_SENTINEL: &str = "\u{2}boolexpr\u{2}";
/// Sentinel prefix marking a simple template-literal attribute value
/// (``className={`base ${extra}`}``); payload fields are separated by
/// `\u{3}`: Rust format string followed by mapped argument expressions.
pub const TEMPLATE_EXPR_SENTINEL: &str = "\u{2}tplexpr\u{2}";
/// Sentinel prefix marking a dynamic simple identifier/member value attribute
/// (`value={name}`, `href={item.url}`, `src={avatar}`).
pub const VALUE_EXPR_SENTINEL: &str = "\u{2}valexpr\u{2}";

/// A single extracted component prop for Rust component signatures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentProp {
    pub name: String,
    pub rust_type: String,
    pub optional: bool,
}

/// Output mode for stateless `convert_html`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConvertHtmlMode {
    /// Emit the full component wrapper (`use ...; #[component] pub fn ...`).
    #[default]
    Component,
    /// Emit only the inner macro block (`view! { ... }` / `rsx! { ... }` / `html! { ... }`).
    Snippet,
}

impl ConvertHtmlMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "component" => Some(Self::Component),
            "snippet" => Some(Self::Snippet),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Component => "component",
            Self::Snippet => "snippet",
        }
    }
}

/// Ergonomic options for stateless `convert_html`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConvertHtmlOptions {
    pub mode: ConvertHtmlMode,
    pub interactive: bool,
}

/// Hard cap on warnings emitted by [`analyze_html_warnings`].
pub const MAX_HTML_WARNINGS: usize = 64;
/// Hard cap on MCP `known_classes` entries.
pub const MAX_KNOWN_CLASSES: usize = 1_024;
/// Hard cap on character length of a single `known_classes` entry.
pub const MAX_KNOWN_CLASS_CHARS: usize = 128;

pub fn convert_html(html: &str, target: HtmlTarget, component_name: &str) -> String {
    convert_html_with_context(html, target, component_name, None)
}

/// Convert HTML into Rust UI markup with ergonomic options (`mode`, `interactive`).
/// Stateless: never loads `rustport.toml` or touches the filesystem.
fn is_on_event_attr(k: &str) -> bool {
    k.len() > 2 && k.as_bytes()[..2].eq_ignore_ascii_case(b"on")
}

pub fn convert_html_with_options(
    html: &str,
    target: HtmlTarget,
    component_name: &str,
    opts: ConvertHtmlOptions,
) -> String {
    let clean = strip_internal_sentinels(html);
    let nodes = parse_nodes(&clean);
    let mut body_nodes: Vec<Node> =
        extract_body_or_all(&nodes).into_iter().cloned().collect();
    if let Some(title) = find_title(&nodes) {
        body_nodes.insert(
            0,
            Node::Comment(format!(
                "document title (port to document head): {title}"
            )),
        );
    }
    convert_nodes_internal(
        &body_nodes,
        target,
        component_name,
        &[],
        &[],
        None,
        opts,
    )
}

/// Deterministic, read-only diagnostic pass over HTML markup for MCP `convert_html`.
/// Reports accessibility gaps, unwired interactive elements, static `active` classes,
/// and (when `known_classes` is provided) undefined CSS classes without touching the filesystem.
pub fn analyze_html_warnings(html: &str, known_classes: Option<&[String]>) -> Vec<String> {
    let clean = strip_internal_sentinels(html);
    let nodes = parse_nodes(&clean);
    let mut warnings: Vec<String> = Vec::new();
    let mut unwired_buttons: usize = 0;
    let mut unwired_inputs: usize = 0;
    let mut unwired_forms: usize = 0;
    let mut static_active_count: usize = 0;
    let mut observed_classes: Option<std::collections::BTreeSet<String>> =
        known_classes.map(|_| std::collections::BTreeSet::new());

    fn walk(
        nodes: &[Node],
        warnings: &mut Vec<String>,
        unwired_buttons: &mut usize,
        unwired_inputs: &mut usize,
        unwired_forms: &mut usize,
        static_active_count: &mut usize,
        observed_classes: &mut Option<std::collections::BTreeSet<String>>,
    ) {
        for node in nodes {
            match node {
                Node::Element {
                    tag,
                    attrs,
                    children,
                    ..
                } => {
                    let tag_lower = tag.to_ascii_lowercase();
                    let has_attr = |needle: &str| {
                        attrs.iter().any(|(k, v)| {
                            k.eq_ignore_ascii_case(needle)
                                && match v.as_deref() {
                                    None => true,
                                    Some(val) => !val.trim().is_empty(),
                                }
                        })
                    };
                    let has_event = attrs.iter().any(|(k, v)| {
                        is_on_event_attr(k)
                            || v.as_deref()
                                .is_some_and(|val| val.starts_with(HANDLER_SENTINEL))
                    });

                    // Collect class tokens
                    let mut has_active_class = false;
                    for (k, v) in attrs {
                        if k.eq_ignore_ascii_case("class") {
                            if let Some(val) = v {
                                for tok in val.split_whitespace() {
                                    if tok == "active" {
                                        has_active_class = true;
                                    }
                                    if let Some(obs) = observed_classes.as_mut() {
                                        let sanitized = sanitize_comment(tok);
                                        if !sanitized.is_empty() {
                                            obs.insert(sanitized);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // 1. Accessibility checks
                    if matches!(tag_lower.as_str(), "aside" | "nav")
                        && !has_attr("aria-label")
                        && !has_attr("aria-labelledby")
                        && warnings.len() < MAX_HTML_WARNINGS
                    {
                        warnings.push(format!(
                            "accessibility: <{tag_lower}> is missing an aria-label or aria-labelledby attribute"
                        ));
                    }
                    if tag_lower == "button"
                        && !element_has_visible_text(children)
                        && !has_attr("aria-label")
                        && !has_attr("aria-labelledby")
                        && !has_attr("title")
                        && warnings.len() < MAX_HTML_WARNINGS
                    {
                        warnings.push(
                            "accessibility: <button> has no visible text, aria-label, or title"
                                .to_string(),
                        );
                    }
                    if tag_lower == "img"
                        && !attrs.iter().any(|(k, _)| k.eq_ignore_ascii_case("alt"))
                        && warnings.len() < MAX_HTML_WARNINGS
                    {
                        warnings.push(
                            "accessibility: <img> is missing an alt attribute".to_string(),
                        );
                    }

                    // 2. Unwired interactive elements
                    if !has_event {
                        match tag_lower.as_str() {
                            "button" => *unwired_buttons += 1,
                            "input" => *unwired_inputs += 1,
                            "form" => *unwired_forms += 1,
                            _ => {}
                        }
                    }

                    // 3. Static `active` class on interactive elements
                    if has_active_class
                        && matches!(
                            tag_lower.as_str(),
                            "button" | "a" | "input" | "select" | "textarea"
                        )
                    {
                        *static_active_count += 1;
                    }

                    walk(
                        children,
                        warnings,
                        unwired_buttons,
                        unwired_inputs,
                        unwired_forms,
                        static_active_count,
                        observed_classes,
                    );
                }
                Node::Fragment(children) => walk(
                    children,
                    warnings,
                    unwired_buttons,
                    unwired_inputs,
                    unwired_forms,
                    static_active_count,
                    observed_classes,
                ),
                Node::Conditional { then, else_, .. } => {
                    walk(
                        then,
                        warnings,
                        unwired_buttons,
                        unwired_inputs,
                        unwired_forms,
                        static_active_count,
                        observed_classes,
                    );
                    walk(
                        else_,
                        warnings,
                        unwired_buttons,
                        unwired_inputs,
                        unwired_forms,
                        static_active_count,
                        observed_classes,
                    );
                }
                Node::List { body, .. } => walk(
                    body,
                    warnings,
                    unwired_buttons,
                    unwired_inputs,
                    unwired_forms,
                    static_active_count,
                    observed_classes,
                ),
                Node::Text(_) | Node::Comment(_) | Node::Expr(_) | Node::Children => {}
            }
        }
    }

    walk(
        &nodes,
        &mut warnings,
        &mut unwired_buttons,
        &mut unwired_inputs,
        &mut unwired_forms,
        &mut static_active_count,
        &mut observed_classes,
    );

    let total_unwired = unwired_buttons + unwired_inputs + unwired_forms;
    if total_unwired > 0 && warnings.len() < MAX_HTML_WARNINGS {
        let mut parts = Vec::new();
        if unwired_buttons > 0 {
            parts.push(format!("{unwired_buttons} <button>"));
        }
        if unwired_inputs > 0 {
            parts.push(format!("{unwired_inputs} <input>"));
        }
        if unwired_forms > 0 {
            parts.push(format!("{unwired_forms} <form>"));
        }
        warnings.push(format!(
            "interactive: {total_unwired} unwired interactive element(s) ({}) lack event handlers",
            parts.join(", ")
        ));
    }

    if static_active_count > 0 && warnings.len() < MAX_HTML_WARNINGS {
        warnings.push(format!(
            "state: {static_active_count} interactive element(s) use static CSS class 'active' (consider wiring dynamic active state)"
        ));
    }

    if let (Some(known), Some(observed)) = (known_classes, observed_classes.as_ref()) {
        let known_set: std::collections::HashSet<&str> =
            known.iter().map(String::as_str).collect();
        let missing: Vec<&str> = observed
            .iter()
            .map(String::as_str)
            .filter(|c| !known_set.contains(*c))
            .collect();
        if !missing.is_empty() && warnings.len() < MAX_HTML_WARNINGS {
            const MAX_SHOWN: usize = 20;
            let shown = if missing.len() > MAX_SHOWN {
                format!(
                    "{} (+{} more)",
                    missing[..MAX_SHOWN].join(", "),
                    missing.len() - MAX_SHOWN
                )
            } else {
                missing.join(", ")
            };
            warnings.push(format!(
                "css: undefined class(es) not in known_classes: {shown}"
            ));
        }
    }

    warnings.truncate(MAX_HTML_WARNINGS);
    warnings
}

fn element_has_visible_text(children: &[Node]) -> bool {
    for ch in children {
        match ch {
            Node::Text(t) if !t.trim().is_empty() => return true,
            Node::Element { children, .. } | Node::Fragment(children)
                if element_has_visible_text(children) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn button_stub_label(children: &[Node]) -> String {
    let mut parts = Vec::new();
    for ch in children {
        if let Node::Text(t) = ch {
            let trimmed = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !trimmed.is_empty() {
                parts.push(trimmed);
            }
        }
    }
    let raw = if parts.is_empty() {
        "button".to_string()
    } else {
        parts.join(" ")
    };
    let clean = sanitize_block_comment(&raw);
    if clean.len() > 40 {
        clean.chars().take(40).collect()
    } else if clean.is_empty() {
        "button".to_string()
    } else {
        clean
    }
}

/// Convert HTML into a Rust UI component using an optional `ConversionContext`
/// (used by `rustport port`; stateless `convert-html` passes `None`).
pub fn convert_html_with_context(
    html: &str,
    target: HtmlTarget,
    component_name: &str,
    ctx: Option<&mut ConversionContext<'_>>,
) -> String {
    let clean = strip_internal_sentinels(html);
    let nodes = parse_nodes(&clean);
    let mut body_nodes: Vec<Node> =
        extract_body_or_all(&nodes).into_iter().cloned().collect();
    // Dogfood: <head> (title/meta) used to vanish silently. Surface the
    // title as a comment so the porter knows to wire document head.
    if let Some(title) = find_title(&nodes) {
        body_nodes.insert(
            0,
            Node::Comment(format!(
                "document title (port to document head): {title}"
            )),
        );
    }
    convert_nodes_with_context(&body_nodes, target, component_name, &[], &[], ctx)
}

fn find_title(nodes: &[Node]) -> Option<String> {
    for node in nodes {
        if let Node::Element { tag, children, .. } = node {
            if tag.eq_ignore_ascii_case("title") {
                let text: String = children
                    .iter()
                    .filter_map(|c| match c {
                        Node::Text(t) => Some(t.trim().to_string()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                if !text.is_empty() {
                    return Some(text);
                }
            }
            if let Some(found) = find_title(children) {
                return Some(found);
            }
        }
    }
    None
}

/// Render an already-parsed node tree (shared by HTML and JSX conversion).
pub fn convert_nodes(nodes: &[Node], target: HtmlTarget, component_name: &str) -> String {
    convert_nodes_with_prelude(nodes, target, component_name, &[])
}

/// Like `convert_nodes`, with declaration lines (e.g. converted `useState`
/// hooks) emitted before the markup macro.
pub fn convert_nodes_with_prelude(
    nodes: &[Node],
    target: HtmlTarget,
    component_name: &str,
    prelude: &[String],
) -> String {
    convert_nodes_with_props_and_prelude(nodes, target, component_name, &[], prelude)
}

/// Like `convert_nodes_with_prelude`, with extracted component props emitted
/// into the target framework's component signature.
pub fn convert_nodes_with_props_and_prelude(
    nodes: &[Node],
    target: HtmlTarget,
    component_name: &str,
    props: &[ComponentProp],
    prelude: &[String],
) -> String {
    convert_nodes_with_context(nodes, target, component_name, props, prelude, None)
}

/// Like `convert_nodes_with_props_and_prelude`, with an optional `ConversionContext`
/// applying `[mappings.components]` and `[mappings.attributes]` before security filters.
pub fn convert_nodes_with_context(
    nodes: &[Node],
    target: HtmlTarget,
    component_name: &str,
    props: &[ComponentProp],
    prelude: &[String],
    ctx: Option<&mut ConversionContext<'_>>,
) -> String {
    convert_nodes_internal(
        nodes,
        target,
        component_name,
        props,
        prelude,
        ctx,
        ConvertHtmlOptions::default(),
    )
}

fn convert_nodes_internal(
    nodes: &[Node],
    target: HtmlTarget,
    component_name: &str,
    props: &[ComponentProp],
    prelude: &[String],
    mut ctx: Option<&mut ConversionContext<'_>>,
    opts: ConvertHtmlOptions,
) -> String {
    let component_name = sanitize_component_name(component_name);
    let has_children = nodes.iter().any(node_has_children);
    let mut seen_props: Vec<String> = Vec::new();
    let filtered_props: Vec<ComponentProp> = props
        .iter()
        .filter_map(|p| {
            let safe_name = sanitize_rust_ident(&p.name, "");
            if safe_name.is_empty()
                || (has_children && safe_name == "children")
                || seen_props.contains(&safe_name)
            {
                return None;
            }
            seen_props.push(safe_name.clone());
            let safe_type = if is_safe_rust_prop_type(&p.rust_type) {
                p.rust_type.trim().to_string()
            } else {
                "String".to_string()
            };
            Some(ComponentProp {
                name: safe_name,
                rust_type: safe_type,
                optional: p.optional,
            })
        })
        .collect();
    let prelude_text = if prelude.is_empty() {
        String::new()
    } else {
        let mut s = String::new();
        for line in prelude {
            s.push_str("    ");
            s.push_str(line);
            s.push('\n');
        }
        s
    };

    let base_indent = if opts.mode == ConvertHtmlMode::Snippet { 1 } else { 2 };
    let empty_pad = "    ".repeat(base_indent);

    match target {
        HtmlTarget::DioxusRsx => {
            let mut inner = String::new();
            for node in nodes {
                render_dioxus(node, base_indent, &mut inner, &mut ctx, opts.interactive);
            }
            if inner.is_empty() {
                inner.push_str(&format!("{empty_pad}// empty HTML input\n"));
            }
            if opts.mode == ConvertHtmlMode::Snippet {
                return format!("rsx! {{\n{inner}}}\n");
            }
            let mut param_parts: Vec<String> = filtered_props
                .iter()
                .map(|p| format!("{}: {}", p.name, p.rust_type))
                .collect();
            if has_children {
                param_parts.push("children: Element".to_string());
            }
            let params = param_parts.join(", ");
            format!(
                "use dioxus::prelude::*;\n\n#[component]\npub fn {component_name}({params}) -> Element {{\n{prelude_text}    rsx! {{\n{inner}    }}\n}}\n"
            )
        }
        HtmlTarget::LeptosView => {
            let leptos_signals = extract_leptos_signals(prelude);
            let mut inner = String::new();
            for node in nodes {
                render_xml_macro(node, base_indent, &mut inner, XmlTarget::Leptos, &leptos_signals, &mut ctx, opts.interactive);
            }
            if inner.is_empty() {
                inner.push_str(&format!("{empty_pad}// empty HTML input\n"));
            }
            if opts.mode == ConvertHtmlMode::Snippet {
                return format!("view! {{\n{inner}}}\n");
            }
            let mut param_parts: Vec<String> = filtered_props
                .iter()
                .map(|p| {
                    if p.optional {
                        format!("#[prop(optional)] {}: {}", p.name, p.rust_type)
                    } else {
                        format!("{}: {}", p.name, p.rust_type)
                    }
                })
                .collect();
            if has_children {
                param_parts.push("children: Children".to_string());
            }
            let params = param_parts.join(", ");
            format!(
                "use leptos::prelude::*;\n\n#[component]\npub fn {component_name}({params}) -> impl IntoView {{\n{prelude_text}    view! {{\n{inner}    }}\n}}\n"
            )
        }
        HtmlTarget::YewHtml => {
            let mut inner = String::new();
            for node in nodes {
                render_xml_macro(node, base_indent, &mut inner, XmlTarget::Yew, &[], &mut ctx, opts.interactive);
            }
            if inner.is_empty() {
                inner.push_str(&format!("{empty_pad}// empty HTML input\n"));
            }
            if opts.mode == ConvertHtmlMode::Snippet {
                return format!("html! {{\n{inner}}}\n");
            }
            if !filtered_props.is_empty() || has_children {
                let mut fields = String::new();
                let mut prop_bindings = String::new();
                for p in &filtered_props {
                    if p.optional {
                        fields.push_str("    #[prop_or_default]\n");
                    }
                    fields.push_str(&format!("    pub {}: {},\n", p.name, p.rust_type));
                    if matches!(p.rust_type.as_str(), "bool" | "f64") {
                        prop_bindings.push_str(&format!("    let {} = props.{};\n", p.name, p.name));
                    } else {
                        prop_bindings.push_str(&format!(
                            "    let {} = props.{}.clone();\n",
                            p.name, p.name
                        ));
                    }
                }
                if has_children {
                    fields.push_str("    #[prop_or_default]\n    pub children: Html,\n");
                }
                format!(
                    "use yew::prelude::*;\n\n#[derive(Properties, PartialEq)]\npub struct {component_name}Props {{\n{fields}}}\n\n#[function_component({component_name})]\npub fn {fn_name}(props: &{component_name}Props) -> Html {{\n{prop_bindings}{prelude_text}    html! {{\n{inner}    }}\n}}\n",
                    fn_name = to_snake_case(&component_name)
                )
            } else {
                format!(
                    "use yew::prelude::*;\n\n#[function_component({component_name})]\npub fn {fn_name}() -> Html {{\n{prelude_text}    html! {{\n{inner}    }}\n}}\n",
                    fn_name = to_snake_case(&component_name)
                )
            }
        }
        HtmlTarget::None => {
            "// Target framework does not use HTML-like macro syntax.\n".to_string()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum XmlTarget {
    Leptos,
    Yew,
}

fn sanitize_component_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        return "ConvertedPage".to_string();
    }
    let starts_digit = trimmed
        .chars()
        .next()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false);
    let candidate = if starts_digit {
        format!("C_{trimmed}")
    } else {
        trimmed
    };
    if safety::is_rust_keyword(&candidate) {
        format!("{candidate}Component")
    } else {
        candidate
    }
}

fn sanitize_comment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.trim().chars() {
        match c {
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => out.push(' '),
            c if crate::safety::is_control_or_bidi(c) => {}
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

/// Sanitize text placed inside a `/* ... */` block comment (neutralizes both `/*` and `*/`).
fn sanitize_block_comment(raw: &str) -> String {
    let mut s = sanitize_comment(raw);
    while s.contains("/*") || s.contains("*/") {
        s = s.replace("/*", "/ *").replace("*/", "* /");
    }
    s
}

fn extract_body_or_all(nodes: &[Node]) -> Vec<&Node> {
    for node in nodes {
        if let Node::Element { tag, children, .. } = node {
            if tag.eq_ignore_ascii_case("body") {
                return children.iter().collect();
            }
            if tag.eq_ignore_ascii_case("html") {
                let inner = extract_body_or_all(children);
                if !inner.is_empty() {
                    return inner;
                }
            }
        }
    }
    nodes.iter().collect()
}

fn escape_rust_string(s: &str) -> String {
    safety::escape_rust_str(s)
}

fn escape_dioxus_string(s: &str) -> String {
    safety::escape_rust_format_str(s)
}

pub(crate) fn to_snake_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let chars: Vec<char> = s.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                let prev = chars[i - 1];
                let next_is_lower = chars.get(i + 1).is_some_and(|c| c.is_ascii_lowercase());
                if prev != '_'
                    && (prev.is_ascii_lowercase() || prev.is_ascii_digit() || next_is_lower)
                {
                    out.push('_');
                }
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// Map a simple JS identifier/member expression (`item`, `item.name`,
/// `props.isOpen`) to Rust form with snake_case segments. None when the
/// expression is anything more complex.
pub(crate) fn rust_member_expr(expr: &str) -> Option<String> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return None;
    }
    if matches!(trimmed, "null" | "undefined" | "true" | "false" | "this") {
        return None;
    }
    let mut parts = Vec::new();
    for part in trimmed.split('.') {
        let part = part.trim();
        let mut chars = part.chars();
        let first = chars.next()?;
        if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
            return None;
        }
        if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
            return None;
        }
        let cleaned = part.replace('$', "_");
        let snake = to_snake_case(&cleaned);
        if safety::is_rust_keyword(&snake) {
            parts.push(format!("r#{snake}"));
        } else {
            parts.push(snake);
        }
    }
    Some(parts.join("."))
}

/// Map a JS condition to Rust when it is a simple form (identifier,
/// negation, comparison against a literal). Otherwise returns `true`
/// plus the original condition for a visible TODO comment.
fn rust_condition(cond: &str) -> (String, Option<String>) {
    let trimmed = cond.trim();
    if let Some(rest) = trimmed.strip_prefix('!') {
        if !rest.starts_with('=') {
            if let Some(expr) = rust_member_expr(rest) {
                return (format!("!{expr}"), None);
            }
        }
    }
    for (js_op, rust_op) in [
        ("===", "=="),
        ("!==", "!="),
        ("==", "=="),
        ("!=", "!="),
        (">=", ">="),
        ("<=", "<="),
        (">", ">"),
        ("<", "<"),
    ] {
        if let Some(idx) = trimmed.find(js_op) {
            let (lhs, rhs) = (&trimmed[..idx], &trimmed[idx + js_op.len()..]);
            if let (Some(l), Some(r)) = (rust_member_expr(lhs), rust_literal(rhs)) {
                return (format!("{l} {rust_op} {r}"), None);
            }
            if let (Some(l), Some(r)) = (rust_literal(lhs), rust_member_expr(rhs)) {
                return (format!("{l} {rust_op} {r}"), None);
            }
        }
    }
    if let Some(expr) = rust_member_expr(trimmed) {
        return (expr, None);
    }
    ("true".to_string(), Some(trimmed.to_string()))
}

fn node_has_children(node: &Node) -> bool {
    match node {
        Node::Children => true,
        Node::Element { children, .. } => children.iter().any(node_has_children),
        Node::Fragment(children) => children.iter().any(node_has_children),
        Node::Conditional { then, else_, .. } => {
            then.iter().any(node_has_children) || else_.iter().any(node_has_children)
        }
        Node::List { body, .. } => body.iter().any(node_has_children),
        Node::Text(_) | Node::Comment(_) | Node::Expr(_) => false,
    }
}

/// Parse a conditional-class sentinel payload into
/// (rust condition, then class, else class) when the condition maps to
/// simple Rust; None keeps the original expression as a TODO placeholder.
fn cond_class_parts(payload: &str) -> Option<(String, String, String)> {
    let mut fields = payload.split('\u{3}');
    let cond = fields.next()?;
    let then_class = fields.next()?;
    let else_class = fields.next()?;
    let (rust_cond, todo) = rust_condition(cond);
    if todo.is_some() {
        return None;
    }
    Some((
        rust_cond,
        then_class.to_string(),
        else_class.to_string(),
    ))
}

fn cond_class_original(payload: &str) -> &str {
    payload.split('\u{3}').nth(3).unwrap_or(payload)
}

/// Strip internal AST sentinel control bytes from untrusted source strings.
pub(crate) fn strip_internal_sentinels(s: &str) -> String {
    s.chars()
        .filter(|&c| !matches!(c, '\u{1}' | '\u{2}' | '\u{3}'))
        .collect()
}

/// Sanitize a candidate name into a guaranteed-valid Rust identifier
/// (or `fallback` if nothing usable remains).
pub(crate) fn sanitize_rust_ident(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    let base = trimmed.strip_prefix("r#").unwrap_or(trimmed);
    let mut cleaned = String::with_capacity(base.len());
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            cleaned.push(ch);
        } else if ch == '$' {
            cleaned.push('_');
        }
    }
    let cleaned = cleaned.trim_matches('_');
    if cleaned.is_empty() {
        return fallback.to_string();
    }
    let candidate = if cleaned.as_bytes()[0].is_ascii_digit() {
        format!("p_{cleaned}")
    } else {
        cleaned.to_string()
    };
    if safety::is_rust_keyword(&candidate) {
        format!("r#{candidate}")
    } else {
        candidate
    }
}

/// Verify that an expression is strictly a dot-separated chain of valid
/// Rust identifiers (optional `r#` prefix per segment). Prevents forged
/// sentinel payloads or library inputs from injecting arbitrary Rust code.
fn is_safe_rust_member_path(expr: &str) -> bool {
    let trimmed = expr.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return false;
    }
    let mut seg_count = 0usize;
    for seg in trimmed.split('.') {
        seg_count += 1;
        if seg_count > 8 {
            return false;
        }
        let ident = seg.strip_prefix("r#").unwrap_or(seg);
        let mut chars = ident.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if !(first.is_ascii_alphabetic() || first == '_') {
            return false;
        }
        if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return false;
        }
    }
    seg_count > 0
}

/// Verify that a generated component prop type contains only safe Rust
/// type-expression characters with balanced delimiters (`<>`, `()`).
fn is_safe_rust_prop_type(ty: &str) -> bool {
    let trimmed = ty.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return false;
    }
    let mut angle = 0isize;
    let mut paren = 0isize;
    for ch in trimmed.chars() {
        match ch {
            '<' => angle += 1,
            '>' => {
                angle -= 1;
                if angle < 0 {
                    return false;
                }
            }
            '(' => paren += 1,
            ')' => {
                paren -= 1;
                if paren < 0 {
                    return false;
                }
            }
            c if c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | ',' | ' ') => {}
            _ => return false,
        }
    }
    angle == 0 && paren == 0
}

/// Attributes whose static values are interpreted as navigable or loadable URLs.
fn is_url_attr(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "href"
            | "src"
            | "action"
            | "formaction"
            | "xlink:href"
            | "data"
            | "poster"
            | "srcset"
            | "background"
    )
}

fn is_bidi_or_zero_width(c: char) -> bool {
    crate::safety::is_bidi_or_zero_width(c)
}

/// Detect dangerous executable URL schemes (`javascript:`, `vbscript:`, and any
/// `data:` URL outside a strict safe raster image allowlist), ignoring embedded
/// whitespace, control, and Unicode BiDi/zero-width characters.
fn dangerous_url_scheme(val: &str) -> Option<&'static str> {
    let normalized: String = val
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace() && !is_bidi_or_zero_width(*c))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if normalized.starts_with("javascript:") {
        return Some("javascript:");
    }
    if normalized.starts_with("vbscript:") {
        return Some("vbscript:");
    }
    if normalized.starts_with("data:") {
        const SAFE_DATA_RASTER: &[&str] = &[
            "data:image/png;",
            "data:image/png,",
            "data:image/jpeg;",
            "data:image/jpeg,",
            "data:image/gif;",
            "data:image/gif,",
            "data:image/webp;",
            "data:image/webp,",
            "data:image/avif;",
            "data:image/avif,",
        ];
        if SAFE_DATA_RASTER.iter().any(|p| normalized.starts_with(p)) {
            return None;
        }
        const NAMED_DATA: &[&str] = &[
            "data:text/html",
            "data:image/svg+xml",
            "data:application/xhtml+xml",
        ];
        return NAMED_DATA
            .iter()
            .copied()
            .find(|prefix| normalized.starts_with(prefix))
            .or(Some("data:"));
    }
    None
}

/// A single image candidate extracted from an HTML `srcset` attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrcsetCandidate {
    pub url: String,
    pub descriptor: Option<String>,
}

/// Result of parsing an HTML `srcset` attribute with bounded caps and scheme filtering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrcsetParseResult {
    pub candidates: Vec<SrcsetCandidate>,
    pub opaque_spans: Vec<crate::safety::OpaqueSpan>,
    pub rejected_schemes: Vec<&'static str>,
}

fn is_ascii_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\x0C' | b'\r')
}

/// Validate a single `srcset` candidate URL against the strict `v0.3.1` allowlist:
/// only `http`, `https`, and same-origin relative paths are permitted; `javascript:`,
/// `data:`, `vbscript:`, protocol-relative `//`, and any other explicit URI scheme
/// are unconditionally rejected. Scans only a bounded prefix so oversized URLs stay O(1).
fn disallowed_srcset_scheme(url: &str) -> Option<&'static str> {
    const MAX_SCHEME_PREFIX_CHARS: usize = 64;
    let normalized: String = url
        .chars()
        .filter(|c| !c.is_control() && !c.is_whitespace() && !is_bidi_or_zero_width(*c))
        .take(MAX_SCHEME_PREFIX_CHARS)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if normalized.starts_with("javascript:") {
        return Some("javascript:");
    }
    if normalized.starts_with("vbscript:") {
        return Some("vbscript:");
    }
    if normalized.starts_with("data:") {
        const NAMED_DATA: &[&str] = &[
            "data:text/html",
            "data:image/svg+xml",
            "data:application/xhtml+xml",
        ];
        return NAMED_DATA
            .iter()
            .copied()
            .find(|prefix| normalized.starts_with(prefix))
            .or(Some("data:"));
    }
    if normalized.starts_with("//") {
        return Some("protocol-relative:");
    }
    if normalized.starts_with("http:") || normalized.starts_with("https:") {
        return None;
    }
    // Any colon before `/`, `?`, or `#` denotes an explicit URI scheme.
    for ch in normalized.chars() {
        match ch {
            ':' => return Some("disallowed-scheme:"),
            '/' | '?' | '#' => return None,
            _ => {}
        }
    }
    None
}

/// Parse an HTML `srcset` attribute in `O(n)` single-pass time using the HTML Living
/// Standard image candidate string algorithm (preserving embedded commas in URLs),
/// enforcing `MAX_SRCSET_CANDIDATES` (32) across all seen candidates,
/// `MAX_SRCSET_URL_BYTES` (2048), and `http`/`https`/relative scheme allowlisting.
pub fn parse_srcset(raw: &str) -> SrcsetParseResult {
    use crate::safety::{
        OpaqueSpan, OpaqueSpanKind, OpaqueSpanReason, MAX_SRCSET_CANDIDATES, MAX_SRCSET_URL_BYTES,
    };

    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut pos = 0;
    let mut seen_candidates: usize = 0;
    let mut candidates = Vec::new();
    let mut opaque_spans = Vec::new();
    let mut rejected_schemes = Vec::new();

    while pos < len {
        // 1. Skip leading ASCII whitespace and stray commas.
        while pos < len && (is_ascii_ws(bytes[pos]) || bytes[pos] == b',') {
            pos += 1;
        }
        if pos >= len {
            break;
        }
        if seen_candidates >= MAX_SRCSET_CANDIDATES {
            opaque_spans.push(OpaqueSpan {
                kind: OpaqueSpanKind::Srcset,
                byte_offset: pos,
                reason: OpaqueSpanReason::ItemCap,
            });
            break;
        }

        // 2. Collect URL up to next ASCII whitespace.
        let url_start = pos;
        while pos < len && !is_ascii_ws(bytes[pos]) {
            pos += 1;
        }
        let url_raw = &raw[url_start..pos];

        // Per HTML Living Standard: trailing commas terminate the URL with no descriptor.
        let (url_trimmed, descriptor) = if url_raw.ends_with(',') {
            (url_raw.trim_end_matches(','), None)
        } else {
            // Skip ASCII whitespace, then scan descriptor until `,` outside parens or EOF.
            while pos < len && is_ascii_ws(bytes[pos]) {
                pos += 1;
            }
            let desc_start = pos;
            let mut paren_depth: usize = 0;
            while pos < len {
                match bytes[pos] {
                    b'(' => {
                        paren_depth = paren_depth.saturating_add(1);
                        pos += 1;
                    }
                    b')' => {
                        paren_depth = paren_depth.saturating_sub(1);
                        pos += 1;
                    }
                    b',' if paren_depth == 0 => {
                        break;
                    }
                    _ => {
                        pos += 1;
                    }
                }
            }
            let desc = raw[desc_start..pos].trim();
            if pos < len && bytes[pos] == b',' {
                pos += 1;
            }
            let desc_opt = if desc.is_empty() {
                None
            } else {
                Some(desc.to_string())
            };
            (url_raw, desc_opt)
        };

        if url_trimmed.is_empty() {
            continue;
        }
        seen_candidates = seen_candidates.saturating_add(1);
        // Check scheme BEFORE byte-cap skip so oversized `javascript:` / `data:` URLs
        // cannot bypass scheme rejection.
        if let Some(scheme) = disallowed_srcset_scheme(url_trimmed) {
            rejected_schemes.push(scheme);
            continue;
        }
        if url_trimmed.len() > MAX_SRCSET_URL_BYTES {
            opaque_spans.push(OpaqueSpan {
                kind: OpaqueSpanKind::Srcset,
                byte_offset: url_start,
                reason: OpaqueSpanReason::ByteCap,
            });
            continue;
        }

        candidates.push(SrcsetCandidate {
            url: url_trimmed.to_string(),
            descriptor,
        });
    }

    SrcsetParseResult {
        candidates,
        opaque_spans,
        rejected_schemes,
    }
}

/// Check a URL-bearing HTML attribute value for dangerous schemes.
/// For `srcset`, uses the HTML Living Standard `srcset` tokenizer so embedded
/// URL commas parse intact, disallowed schemes (`javascript:`, `data:`,
/// `vbscript:`, `//`) are unconditionally rejected, and cap-exceeded `srcset`
/// attributes fail closed instead of allowing unvalidated trailing candidates.
fn dangerous_url_attr_scheme(attr: &str, val: &str) -> Option<&'static str> {
    if attr.eq_ignore_ascii_case("srcset") {
        let parsed = parse_srcset(val);
        if let Some(scheme) = parsed.rejected_schemes.into_iter().next() {
            return Some(scheme);
        }
        if !parsed.opaque_spans.is_empty() {
            return Some("srcset-cap-exceeded:");
        }
        None
    } else {
        dangerous_url_scheme(val)
    }
}

/// Attributes that inject raw unescaped HTML in JS frameworks and must be
/// flagged rather than forwarded verbatim.
fn is_raw_html_sink_attr(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "dangerouslysetinnerhtml"
            | "v-html"
            | "set:html"
            | "srcdoc"
            | "innerhtml"
            | "outerhtml"
            | "[innerhtml]"
            | "bind-innerhtml"
            | "x-html"
    )
}

/// Build a `format!("...", arg1, arg2)` Rust expression from a
/// `TEMPLATE_EXPR_SENTINEL` payload (`fmt\u{3}arg1\u{3}arg2...`).
fn template_format_expr(payload: &str) -> Option<String> {
    let mut parts = payload.split('\u{3}');
    let fmt = parts.next()?;
    let args: Vec<&str> = parts.collect();
    if args.is_empty() || args.len() > 16 || !args.iter().all(|a| is_safe_rust_member_path(a)) {
        return None;
    }
    Some(format!(
        "format!(\"{}\", {})",
        escape_rust_string(fmt),
        args.join(", ")
    ))
}

/// JS literal (string/number/bool) in Rust form.
pub(crate) fn rust_literal(expr: &str) -> Option<String> {
    let trimmed = expr.trim();
    match trimmed {
        "true" | "false" => return Some(trimmed.to_string()),
        _ => {}
    }
    if trimmed.parse::<f64>().is_ok()
        && trimmed
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
    {
        return Some(trimmed.to_string());
    }
    let mut chars = trimmed.chars();
    let quote = chars.next()?;
    if matches!(quote, '\'' | '"')
        && trimmed.len() >= 2
        && trimmed.ends_with(quote)
        && !trimmed[1..trimmed.len() - 1].contains(quote)
        && !trimmed.contains('\\')
    {
        let inner = &trimmed[1..trimmed.len() - 1];
        return Some(format!("\"{}\"", escape_rust_string(inner)));
    }
    None
}

/// Simple homogeneous JS array literal (`["a", "b"]`, `[1, 2]`, `[true, false]`)
/// mapped to a Rust `vec![...]` expression. Returns `None` for empty arrays
/// (handled separately as `Vec::new()`), nested/complex expressions, or mixed types.
pub(crate) fn rust_literal_array(expr: &str) -> Option<String> {
    let trimmed = expr.trim();
    let inner = trimmed.strip_prefix('[')?.strip_suffix(']')?.trim();
    if inner.is_empty() {
        return None;
    }
    let mut raw_items: Vec<&str> = Vec::new();
    let bytes = inner.as_bytes();
    let mut start = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                return None;
            }
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'\'' | b'"' => quote = Some(b),
                b'[' | b']' | b'{' | b'}' | b'(' | b')' => return None,
                b',' => {
                    raw_items.push(inner[start..i].trim());
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    if quote.is_some() {
        return None;
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        raw_items.push(tail);
    }
    if raw_items.is_empty() || raw_items.iter().any(|s| s.is_empty()) {
        return None;
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum LitKind {
        Str,
        Bool,
        Int,
        Float,
    }
    let mut kind: Option<LitKind> = None;
    let mut rust_items = Vec::with_capacity(raw_items.len());
    for item in raw_items {
        let lit = rust_literal(item)?;
        let item_kind = if lit.starts_with('"') {
            LitKind::Str
        } else if matches!(lit.as_str(), "true" | "false") {
            LitKind::Bool
        } else if lit.contains('.') || lit.contains('e') || lit.contains('E') {
            LitKind::Float
        } else {
            LitKind::Int
        };
        if let Some(prev) = kind {
            if prev != item_kind {
                return None;
            }
        } else {
            kind = Some(item_kind);
        }
        rust_items.push(lit);
    }
    Some(format!("vec![{}]", rust_items.join(", ")))
}

/// Extract Leptos read-signal identifiers declared in component prelude lines
/// (`let (<name>, <setter>) = signal(...);`).
fn extract_leptos_signals(prelude: &[String]) -> Vec<String> {
    let mut signals = Vec::new();
    for line in prelude {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("let (") {
            if let Some((first, after)) = rest.split_once(',') {
                if after.contains(") = signal(") {
                    let ident = first.trim();
                    if !ident.is_empty() && !signals.iter().any(|s| s == ident) {
                        signals.push(ident.to_string());
                    }
                }
            }
        }
    }
    signals
}

fn rewrite_leptos_signal_atom(atom: &str, signals: &[String]) -> String {
    let trimmed = atom.trim();
    let (neg, core) = match trimmed.strip_prefix('!') {
        Some(rest) => ("!", rest.trim()),
        None => ("", trimmed),
    };
    if signals.iter().any(|s| s == core) {
        return format!("{neg}{core}.get()");
    }
    if let Some((head, tail)) = core.split_once('.') {
        if signals.iter().any(|s| s == head) {
            return format!("{neg}{head}.get().{tail}");
        }
    }
    trimmed.to_string()
}

/// Rewrite a simple Rust condition expression so Leptos signal handles are read
/// via `.get()` inside `<Show when=move || ...>`.
fn apply_leptos_signal_reads(expr: &str, signals: &[String]) -> String {
    if signals.is_empty() {
        return expr.to_string();
    }
    for op in [" == ", " != ", " >= ", " <= ", " > ", " < "] {
        if let Some(idx) = expr.find(op) {
            let lhs = rewrite_leptos_signal_atom(&expr[..idx], signals);
            let rhs = rewrite_leptos_signal_atom(&expr[idx + op.len()..], signals);
            return format!("{lhs}{op}{rhs}");
        }
    }
    rewrite_leptos_signal_atom(expr, signals)
}

/// Format the `<For each=move || ...>` expression for Leptos, reading signal
/// handles with `.get()` while keeping plain props cloned.
fn leptos_for_each_expr(coll: &str, signals: &[String]) -> String {
    if signals.iter().any(|s| s == coll) {
        return format!("{coll}.get()");
    }
    if let Some((head, tail)) = coll.split_once('.') {
        if signals.iter().any(|s| s == head) {
            return format!("{head}.get().{tail}.clone()");
        }
    }
    format!("{coll}.clone()")
}

/// DOM event name for a JSX handler prop (`onClick` -> `click`), when the
/// prop is a known DOM event. Custom props (`onToggleTheme`) return None.
fn dom_event_name(attr: &str) -> Option<&'static str> {
    let rest = attr.strip_prefix("on")?;
    if rest.is_empty() || !rest.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        return None;
    }
    match rest {
        "Click" => Some("click"),
        "DoubleClick" => Some("dblclick"),
        "Change" => Some("change"),
        "Input" => Some("input"),
        "Submit" => Some("submit"),
        "KeyDown" => Some("keydown"),
        "KeyUp" => Some("keyup"),
        "KeyPress" => Some("keypress"),
        "MouseEnter" => Some("mouseenter"),
        "MouseLeave" => Some("mouseleave"),
        "MouseOver" => Some("mouseover"),
        "MouseOut" => Some("mouseout"),
        "MouseDown" => Some("mousedown"),
        "MouseUp" => Some("mouseup"),
        "MouseMove" => Some("mousemove"),
        "Focus" => Some("focus"),
        "Blur" => Some("blur"),
        "Scroll" => Some("scroll"),
        "Load" => Some("load"),
        "Error" => Some("error"),
        "ContextMenu" => Some("contextmenu"),
        "TouchStart" => Some("touchstart"),
        "TouchEnd" => Some("touchend"),
        "TouchMove" => Some("touchmove"),
        "PointerDown" => Some("pointerdown"),
        "PointerUp" => Some("pointerup"),
        "PointerMove" => Some("pointermove"),
        "DragStart" => Some("dragstart"),
        "DragEnter" => Some("dragenter"),
        "DragLeave" => Some("dragleave"),
        "Drag" => Some("drag"),
        "AnimationEnd" => Some("animationend"),
        "TransitionEnd" => Some("transitionend"),
        "DragEnd" => Some("dragend"),
        "DragOver" => Some("dragover"),
        "Drop" => Some("drop"),
        "Wheel" => Some("wheel"),
        "Resize" => Some("resize"),
        _ => None,
    }
}

fn dioxus_attr_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    match lower.as_str() {
        "for" => "r#for".to_string(),
        "type" => "r#type".to_string(),
        "async" => "r#async".to_string(),
        "loop" => "r#loop".to_string(),
        "match" => "r#match".to_string(),
        "class" => "class".to_string(),
        "viewbox" => "view_box".to_string(),
        "preserveaspectratio" => "preserve_aspect_ratio".to_string(),
        "textlength" => "text_length".to_string(),
        "lengthadjust" => "length_adjust".to_string(),
        "gradientunits" => "gradient_units".to_string(),
        "gradienttransform" => "gradient_transform".to_string(),
        "spreadmethod" => "spread_method".to_string(),
        "patternunits" => "pattern_units".to_string(),
        "clippathunits" => "clip_path_units".to_string(),
        "maskunits" => "mask_units".to_string(),
        "stroke-width" | "strokewidth" => "stroke_width".to_string(),
        "stroke-linecap" | "strokelinecap" => "stroke_linecap".to_string(),
        "stroke-linejoin" | "strokelinejoin" => "stroke_linejoin".to_string(),
        "stroke-dasharray" | "strokedasharray" => "stroke_dasharray".to_string(),
        "stroke-dashoffset" | "strokedashoffset" => "stroke_dashoffset".to_string(),
        "stroke-miterlimit" | "strokemiterlimit" => "stroke_miterlimit".to_string(),
        "stroke-opacity" | "strokeopacity" => "stroke_opacity".to_string(),
        "fill-opacity" | "fillopacity" => "fill_opacity".to_string(),
        "fill-rule" | "fillrule" => "fill_rule".to_string(),
        "clip-rule" | "cliprule" => "clip_rule".to_string(),
        "clip-path" | "clippath" => "clip_path".to_string(),
        "text-anchor" | "textanchor" => "text_anchor".to_string(),
        "dominant-baseline" | "dominantbaseline" => "dominant_baseline".to_string(),
        "stop-color" | "stopcolor" => "stop_color".to_string(),
        "stop-opacity" | "stopopacity" => "stop_opacity".to_string(),
        other if other.contains('-') || other.contains(':') || other.contains('.') => {
            format!("\"{}\"", escape_rust_string(other))
        }
        // Dogfood: camelCase props were flattened (currentTheme ->
        // currenttheme); keep word boundaries as snake_case instead.
        _ if name.chars().any(|c| c.is_ascii_uppercase()) => {
            sanitize_rust_ident(&to_snake_case(name), "attr")
        }
        other => sanitize_rust_ident(other, "attr"),
    }
}

/// Clone list body, injecting `key` into the root element (dioxus/yew) or
/// removing it (leptos, where the key lives on the `For` component).
fn list_body_with_key(body: &[Node], key: &Option<String>, inject: bool) -> Vec<Node> {
    let mut body = body.to_vec();
    if let Some(Node::Element { attrs, .. }) = body.first_mut() {
        attrs.retain(|(k, _)| k != "key");
        if inject {
            if let Some(key_expr) = key {
                attrs.insert(
                    0,
                    ("key".to_string(), Some(format!("{KEY_SENTINEL}{key_expr}"))),
                );
            }
        }
    }
    body
}

fn render_dioxus(node: &Node, indent: usize, out: &mut String, ctx: &mut Option<&mut ConversionContext<'_>>, interactive: bool) {
    let pad = "    ".repeat(indent);
    match node {
        Node::Text(t) => {
            let trimmed = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !trimmed.is_empty() {
                out.push_str(&format!("{pad}\"{}\"\n", escape_dioxus_string(&trimmed)));
            }
        }
        Node::Comment(c) => {
            let line = sanitize_comment(c);
            if !line.is_empty() {
                out.push_str(&format!("{pad}// {line}\n"));
            }
        }
        Node::Fragment(children) => {
            for ch in children {
                render_dioxus(ch, indent, out, ctx, interactive);
            }
        }
        Node::Expr(expr) => {
            if let Some(mapped) = rust_member_expr(expr) {
                out.push_str(&format!("{pad}\"{{{mapped}}}\"\n"));
            } else {
                out.push_str(&format!(
                    "{pad}\"{{{{rustport: {}}}}}\"\n",
                    escape_dioxus_string(&sanitize_comment(expr))
                ));
            }
        }
        Node::Children => {
            out.push_str(&format!("{pad}{{children}}\n"));
        }
        Node::Conditional { cond, then, else_ } => {
            let (rust_cond, todo) = rust_condition(cond);
            if let Some(original) = todo {
                out.push_str(&format!(
                    "{pad}// TODO port condition: {}\n",
                    sanitize_comment(&original)
                ));
            }
            out.push_str(&format!("{pad}if {rust_cond} {{\n"));
            for ch in then {
                render_dioxus(ch, indent + 1, out, ctx, interactive);
            }
            if else_.is_empty() {
                out.push_str(&format!("{pad}}}\n"));
            } else {
                out.push_str(&format!("{pad}}} else {{\n"));
                for ch in else_ {
                    render_dioxus(ch, indent + 1, out, ctx, interactive);
                }
                out.push_str(&format!("{pad}}}\n"));
            }
        }
        Node::List {
            collection,
            item,
            index,
            key,
            body,
        } => {
            let coll = match rust_member_expr(collection) {
                Some(mapped) => mapped,
                None => {
                    out.push_str(&format!(
                        "{pad}// TODO port list collection: {}\n",
                        sanitize_comment(collection)
                    ));
                    "items".to_string()
                }
            };
            let item_name = sanitize_rust_ident(&to_snake_case(item), "item");
            match index {
                Some(idx) => out.push_str(&format!(
                    "{pad}for ({}, {item_name}) in {coll}.into_iter().enumerate() {{\n",
                    sanitize_rust_ident(&to_snake_case(idx), "idx")
                )),
                None => out.push_str(&format!("{pad}for {item_name} in {coll} {{\n")),
            }
            for ch in list_body_with_key(body, key, true) {
                render_dioxus(&ch, indent + 1, out, ctx, interactive);
            }
            out.push_str(&format!("{pad}}}\n"));
        }
        Node::Element {
            tag,
            attrs,
            children,
            self_closing,
        } => {
            let original_tag = tag.as_str();
            let mapped_tag = ctx
                .as_deref_mut()
                .and_then(|c| c.resolve_web_component(original_tag));
            let effective_tag = mapped_tag.as_deref().unwrap_or(original_tag);
            let orig_is_component = original_tag
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase());
            let is_component = effective_tag
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase());
            let tag_ident = if effective_tag.contains('-') {
                format!("\"{}\"", effective_tag.to_ascii_lowercase())
            } else if is_component {
                // JSX component tag: keep case (member expressions collapse to last segment).
                effective_tag.rsplit('.').next().unwrap_or(effective_tag).to_string()
            } else {
                effective_tag.to_ascii_lowercase()
            };
            let wants_interactive_stub = interactive
                && !is_component
                && tag_ident == "button"
                && !attrs.iter().any(|(k, v)| {
                    is_on_event_attr(k)
                        || v.as_deref()
                            .is_some_and(|val| val.starts_with(HANDLER_SENTINEL))
                });
            if !*self_closing
                && attrs.is_empty()
                && !wants_interactive_stub
                && children.len() == 1
            {
                if let Node::Text(t) = &children[0] {
                    if !t.contains('\n') && !t.contains('\r') {
                        let trimmed = t.split_whitespace().collect::<Vec<_>>().join(" ");
                        if !trimmed.is_empty() {
                            let inline = format!(
                                "{pad}{tag_ident} {{ \"{}\" }}",
                                escape_dioxus_string(&trimmed)
                            );
                            if inline.len() <= 80 {
                                out.push_str(&inline);
                                out.push('\n');
                                return;
                            }
                        }
                    }
                }
            }
            out.push_str(&format!("{pad}{tag_ident} {{\n"));
            for (raw_k, v) in attrs {
                if let Some(spread) = v.as_deref().and_then(|val| val.strip_prefix(SPREAD_SENTINEL))
                {
                    out.push_str(&format!(
                        "{pad}    // TODO port spread props: {{...{}}}\n",
                        sanitize_comment(spread)
                    ));
                    continue;
                }
                if let Some(expr) =
                    v.as_deref().and_then(|val| val.strip_prefix(ATTR_EXPR_SENTINEL))
                {
                    out.push_str(&format!(
                        "{pad}    // TODO port attribute expression: {{{}}}\n",
                        sanitize_comment(expr)
                    ));
                    continue;
                }
                let mapped_attr = ctx
                    .as_deref_mut()
                    .and_then(|c| c.resolve_web_attr(original_tag, raw_k));
                if mapped_attr.as_deref() == Some("") {
                    continue;
                }
                let k: &str = mapped_attr.as_deref().unwrap_or(raw_k.as_str());
                if k == "ref" {
                    // Dioxus rsx has no ref attribute; surface it as a TODO.
                    let raw = v.clone().unwrap_or_default();
                    let val = raw.strip_prefix(REF_SENTINEL).unwrap_or(&raw);
                    out.push_str(&format!(
                        "{pad}    // TODO port ref manually (dioxus onmounted/use_signal): {}\n",
                        sanitize_comment(val)
                    ));
                    continue;
                }
                if let Some(payload) =
                    v.as_deref().and_then(|val| val.strip_prefix(COND_CLASS_SENTINEL))
                {
                    match cond_class_parts(payload) {
                        Some((rust_cond, then_class, else_class)) => {
                            out.push_str(&format!(
                                "{pad}    class: if {rust_cond} {{ \"{}\" }} else {{ \"{}\" }},\n",
                                escape_dioxus_string(&then_class),
                                escape_dioxus_string(&else_class)
                            ));
                        }
                        None => {
                            out.push_str(&format!(
                                "{pad}    // TODO port conditional class: {}\n",
                                sanitize_comment(cond_class_original(payload))
                            ));
                            out.push_str(&format!(
                                "{pad}    class: \"{{{{rustport: {}}}}}\",\n",
                                escape_dioxus_string(&sanitize_comment(
                                    cond_class_original(payload)
                                ))
                            ));
                        }
                    }
                    continue;
                }
                if let Some(val) = v {
                    if let Some(handler) = val.strip_prefix(HANDLER_SENTINEL) {
                        if !is_component {
                            if let Some(event) = dom_event_name(k) {
                                out.push_str(&format!(
                                    "{pad}    on{event}: move |_| {{ /* TODO port handler: {} */ }},\n",
                                    sanitize_block_comment(handler)
                                ));
                                continue;
                            }
                        }
                        // Component callback prop: keep as placeholder string.
                        let key = dioxus_attr_name(k);
                        out.push_str(&format!(
                            "{pad}    {key}: \"{{{{rustport: {}}}}}\",\n",
                            escape_dioxus_string(&sanitize_comment(handler))
                        ));
                        continue;
                    }
                    if let Some(key_expr) = val.strip_prefix(KEY_SENTINEL) {
                        match rust_member_expr(key_expr) {
                            Some(mapped) => {
                                out.push_str(&format!("{pad}    key: \"{{{mapped}}}\",\n"))
                            }
                            None => out.push_str(&format!(
                                "{pad}    key: \"{{{{rustport: {}}}}}\",\n",
                                escape_dioxus_string(&sanitize_comment(key_expr))
                            )),
                        }
                        continue;
                    }
                }
                if let Some(payload) =
                    v.as_deref().and_then(|val| val.strip_prefix(BOOL_EXPR_SENTINEL))
                {
                    let key = dioxus_attr_name(k);
                    let (rust_cond, todo) = rust_condition(payload);
                    if let Some(original) = todo {
                        out.push_str(&format!(
                            "{pad}    // TODO port boolean attribute {key}: {}\n",
                            sanitize_comment(&original)
                        ));
                        out.push_str(&format!(
                            "{pad}    {key}: \"{{{{rustport: {}}}}}\",\n",
                            escape_dioxus_string(&sanitize_comment(&original))
                        ));
                    } else {
                        out.push_str(&format!("{pad}    {key}: {rust_cond},\n"));
                    }
                    continue;
                }
                if let Some(payload) =
                    v.as_deref().and_then(|val| val.strip_prefix(TEMPLATE_EXPR_SENTINEL))
                {
                    let key = dioxus_attr_name(k);
                    if let Some(fmt_expr) = template_format_expr(payload) {
                        out.push_str(&format!("{pad}    {key}: {fmt_expr},\n"));
                        continue;
                    }
                }
                if is_raw_html_sink_attr(k) {
                    out.push_str(&format!(
                        "{pad}    // SECURITY: raw HTML sink ({}) requires sanitization before porting\n",
                        sanitize_comment(k)
                    ));
                    continue;
                }
                if let Some(mapped) =
                    v.as_deref().and_then(|val| val.strip_prefix(VALUE_EXPR_SENTINEL))
                {
                    if is_safe_rust_member_path(mapped) {
                        let key = dioxus_attr_name(k);
                        if mapped.contains('.') {
                            out.push_str(&format!(
                                "{pad}    {key}: format!(\"{{}}\", {mapped}),\n"
                            ));
                        } else {
                            out.push_str(&format!("{pad}    {key}: \"{{{mapped}}}\",\n"));
                        }
                        continue;
                    }
                }
                let key = dioxus_attr_name(k);
                match v {
                    Some(val) => {
                        if (!is_component || !orig_is_component) && is_url_attr(k) {
                            if let Some(scheme) = dangerous_url_attr_scheme(k, val) {
                                out.push_str(&format!(
                                    "{pad}    // SECURITY: blocked dangerous URL scheme ({scheme}) on {}\n",
                                    sanitize_comment(k)
                                ));
                                let safe_val = if k.eq_ignore_ascii_case("src")
                                    || k.eq_ignore_ascii_case("srcset")
                                {
                                    ""
                                } else {
                                    "#"
                                };
                                out.push_str(&format!("{pad}    {key}: \"{safe_val}\",\n"));
                                continue;
                            }
                        }
                        out.push_str(&format!(
                            "{pad}    {key}: \"{}\",\n",
                            escape_dioxus_string(val)
                        ));
                    }
                    None => {
                        out.push_str(&format!("{pad}    {key}: true,\n"));
                    }
                }
            }
            if wants_interactive_stub {
                let label = button_stub_label(children);
                out.push_str(&format!(
                    "{pad}    onclick: move |_| {{ /* TODO(rustport): wire {label} */ }},\n"
                ));
            }
            if !*self_closing {
                for ch in children {
                    render_dioxus(ch, indent + 1, out, ctx, interactive);
                }
            }
            out.push_str(&format!("{pad}}}\n"));
        }
    }
}

fn render_xml_macro(node: &Node, indent: usize, out: &mut String, target: XmlTarget, leptos_signals: &[String], ctx: &mut Option<&mut ConversionContext<'_>>, interactive: bool) {
    let pad = "    ".repeat(indent);
    match node {
        Node::Text(t) => {
            let trimmed = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !trimmed.is_empty() {
                let esc = escape_rust_string(&trimmed);
                if target == XmlTarget::Yew {
                    out.push_str(&format!("{pad}{{ \"{esc}\" }}\n"));
                } else {
                    out.push_str(&format!("{pad}\"{esc}\"\n"));
                }
            }
        }
        Node::Comment(c) => {
            let line = sanitize_comment(c);
            if !line.is_empty() {
                out.push_str(&format!("{pad}// {line}\n"));
            }
        }
        Node::Fragment(children) => {
            out.push_str(&format!("{pad}<>\n"));
            for ch in children {
                render_xml_macro(ch, indent + 1, out, target, leptos_signals, ctx, interactive);
            }
            out.push_str(&format!("{pad}</>\n"));
        }
        Node::Expr(expr) => {
            if let Some(mapped) = rust_member_expr(expr) {
                out.push_str(&format!("{pad}{{ {mapped} }}\n"));
            } else {
                let esc = escape_rust_string(&sanitize_comment(expr));
                if target == XmlTarget::Yew {
                    out.push_str(&format!("{pad}{{ \"{{rustport: {esc}}}\" }}\n"));
                } else {
                    out.push_str(&format!("{pad}\"{{rustport: {esc}}}\"\n"));
                }
            }
        }
        Node::Children => match target {
            XmlTarget::Leptos => out.push_str(&format!("{pad}{{children()}}\n")),
            XmlTarget::Yew => {
                out.push_str(&format!("{pad}{{ props.children.clone() }}\n"))
            }
        },
        Node::Conditional { cond, then, else_ } => {
            let (rust_cond, todo) = rust_condition(cond);
            if let Some(original) = todo {
                out.push_str(&format!(
                    "{pad}// TODO port condition: {}\n",
                    sanitize_comment(&original)
                ));
            }
            match target {
                XmlTarget::Leptos => {
                    let leptos_cond = apply_leptos_signal_reads(&rust_cond, leptos_signals);
                    if else_.is_empty() {
                        out.push_str(&format!("{pad}<Show when=move || {leptos_cond}>\n"));
                    } else {
                        out.push_str(&format!(
                            "{pad}<Show when=move || {leptos_cond} fallback=|| view! {{\n"
                        ));
                        for ch in else_ {
                            render_xml_macro(ch, indent + 2, out, target, leptos_signals, ctx, interactive);
                        }
                        out.push_str(&format!("{pad}    }}>\n"));
                    }
                    for ch in then {
                        render_xml_macro(ch, indent + 1, out, target, leptos_signals, ctx, interactive);
                    }
                    out.push_str(&format!("{pad}</Show>\n"));
                }
                XmlTarget::Yew => {
                    out.push_str(&format!("{pad}{{ if {rust_cond} {{\n"));
                    out.push_str(&format!("{pad}    html! {{\n"));
                    out.push_str(&format!("{pad}        <>\n"));
                    for ch in then {
                        render_xml_macro(ch, indent + 3, out, target, leptos_signals, ctx, interactive);
                    }
                    out.push_str(&format!("{pad}        </>\n"));
                    out.push_str(&format!("{pad}    }}\n"));
                    if else_.is_empty() {
                        out.push_str(&format!("{pad}}} else {{\n"));
                        out.push_str(&format!("{pad}    html! {{}}\n"));
                    } else {
                        out.push_str(&format!("{pad}}} else {{\n"));
                        out.push_str(&format!("{pad}    html! {{\n"));
                        out.push_str(&format!("{pad}        <>\n"));
                        for ch in else_ {
                            render_xml_macro(ch, indent + 3, out, target, leptos_signals, ctx, interactive);
                        }
                        out.push_str(&format!("{pad}        </>\n"));
                        out.push_str(&format!("{pad}    }}\n"));
                    }
                    out.push_str(&format!("{pad}}} }}\n"));
                }
            }
        }
        Node::List {
            collection,
            item,
            index,
            key,
            body,
        } => {
            let coll = match rust_member_expr(collection) {
                Some(mapped) => mapped,
                None => {
                    out.push_str(&format!(
                        "{pad}// TODO port list collection: {}\n",
                        sanitize_comment(collection)
                    ));
                    "items".to_string()
                }
            };
            let item_name = sanitize_rust_ident(&to_snake_case(item), "item");
            match target {
                XmlTarget::Leptos => {
                    if index.is_some() {
                        out.push_str(&format!(
                            "{pad}// TODO: map index is not exposed by leptos For children\n"
                        ));
                    }
                    let key_closure = match key {
                        Some(key_expr) => match rust_member_expr(key_expr) {
                            Some(mapped) => format!("|{item_name}| {mapped}.clone()"),
                            None => {
                                out.push_str(&format!(
                                    "{pad}// TODO port key: {}\n",
                                    sanitize_comment(key_expr)
                                ));
                                format!("|{item_name}| {item_name}.clone()")
                            }
                        },
                        None => {
                            out.push_str(&format!(
                                "{pad}// TODO: add a stable key for this list\n"
                            ));
                            format!("|{item_name}| {item_name}.clone()")
                        }
                    };
                    let each_expr = leptos_for_each_expr(&coll, leptos_signals);
                    out.push_str(&format!("{pad}<For\n"));
                    out.push_str(&format!("{pad}    each=move || {each_expr}\n"));
                    out.push_str(&format!("{pad}    key={key_closure}\n"));
                    out.push_str(&format!(
                        "{pad}    children=move |{item_name}| view! {{\n"
                    ));
                    for ch in list_body_with_key(body, key, false) {
                        render_xml_macro(&ch, indent + 2, out, target, leptos_signals, ctx, interactive);
                    }
                    out.push_str(&format!("{pad}    }}\n"));
                    out.push_str(&format!("{pad}/>\n"));
                }
                XmlTarget::Yew => {
                    let iter_expr = match index {
                        Some(idx) => format!(
                            "{coll}.iter().enumerate().map(|({}, {item_name})| html! {{",
                            sanitize_rust_ident(&to_snake_case(idx), "idx")
                        ),
                        None => format!("{coll}.iter().map(|{item_name}| html! {{"),
                    };
                    out.push_str(&format!("{pad}{{ for {iter_expr}\n"));
                    for ch in list_body_with_key(body, key, true) {
                        render_xml_macro(&ch, indent + 1, out, target, leptos_signals, ctx, interactive);
                    }
                    out.push_str(&format!("{pad}}}) }}\n"));
                }
            }
        }
        Node::Element {
            tag,
            attrs,
            children,
            self_closing,
        } => {
            let original_tag = tag.as_str();
            let mapped_tag = ctx
                .as_deref_mut()
                .and_then(|c| c.resolve_web_component(original_tag));
            let effective_tag = mapped_tag.as_deref().unwrap_or(original_tag);
            let orig_is_component = original_tag
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase());
            let is_component = effective_tag
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase());
            let tag_name = if is_component {
                effective_tag.rsplit('.').next().unwrap_or(effective_tag).to_string()
            } else {
                effective_tag.to_ascii_lowercase()
            };
            let is_void = !is_component && is_void_tag(&tag_name);
            let mut pre_comments: Vec<String> = Vec::new();
            let mut attr_str = String::new();
            for (raw_k, v) in attrs {
                if let Some(spread) = v.as_deref().and_then(|val| val.strip_prefix(SPREAD_SENTINEL))
                {
                    pre_comments.push(format!("TODO port spread props: {{...{spread}}}"));
                    continue;
                }
                if let Some(expr) =
                    v.as_deref().and_then(|val| val.strip_prefix(ATTR_EXPR_SENTINEL))
                {
                    pre_comments.push(format!("TODO port attribute expression: {{{expr}}}"));
                    continue;
                }
                let mapped_attr = ctx
                    .as_deref_mut()
                    .and_then(|c| c.resolve_web_attr(original_tag, raw_k));
                if mapped_attr.as_deref() == Some("") {
                    continue;
                }
                let k: &str = mapped_attr.as_deref().unwrap_or(raw_k.as_str());
                if k == "ref" {
                    let raw = v.clone().unwrap_or_default();
                    let val = raw.strip_prefix(REF_SENTINEL).unwrap_or(&raw);
                    match target {
                        XmlTarget::Leptos => {
                            pre_comments.push(format!(
                                "TODO port ref manually (leptos node_ref): {val}"
                            ));
                        }
                        XmlTarget::Yew => match rust_member_expr(val) {
                            Some(mapped) => {
                                attr_str.push_str(&format!(" ref={{{mapped}.clone()}}"));
                            }
                            None => {
                                pre_comments.push(format!(
                                    "TODO port ref manually (yew use_node_ref): {val}"
                                ));
                            }
                        },
                    }
                    continue;
                }
                if let Some(payload) =
                    v.as_deref().and_then(|val| val.strip_prefix(COND_CLASS_SENTINEL))
                {
                    match cond_class_parts(payload) {
                        Some((rust_cond, then_class, else_class)) => match target {
                            XmlTarget::Leptos => attr_str.push_str(&format!(
                                " class=move || if {rust_cond} {{ \"{}\" }} else {{ \"{}\" }}",
                                escape_rust_string(&then_class),
                                escape_rust_string(&else_class)
                            )),
                            XmlTarget::Yew => attr_str.push_str(&format!(
                                " class={{if {rust_cond} {{ \"{}\" }} else {{ \"{}\" }}}}",
                                escape_rust_string(&then_class),
                                escape_rust_string(&else_class)
                            )),
                        },
                        None => {
                            pre_comments.push(format!(
                                "TODO port conditional class: {}",
                                cond_class_original(payload)
                            ));
                            attr_str.push_str(&format!(
                                " class=\"{{rustport: {}}}\"",
                                escape_rust_string(&sanitize_comment(
                                    cond_class_original(payload)
                                ))
                            ));
                        }
                    }
                    continue;
                }
                if let Some(val) = v {
                    if let Some(handler) = val.strip_prefix(HANDLER_SENTINEL) {
                        if !is_component {
                            if let Some(event) = dom_event_name(k) {
                                match target {
                                    XmlTarget::Leptos => attr_str.push_str(&format!(
                                        " on:{event}=move |_| {{ /* TODO port handler: {} */ }}",
                                        sanitize_block_comment(handler)
                                    )),
                                    XmlTarget::Yew => attr_str.push_str(&format!(
                                        " on{event}={{Callback::from(move |_| {{ /* TODO port handler: {} */ }})}}",
                                        sanitize_block_comment(handler)
                                    )),
                                }
                                continue;
                            }
                        }
                        let name = xml_attr_name(k, is_component);
                        attr_str.push_str(&format!(
                            " {name}=\"{{rustport: {}}}\"",
                            escape_rust_string(&sanitize_comment(handler))
                        ));
                        continue;
                    }
                    if let Some(key_expr) = val.strip_prefix(KEY_SENTINEL) {
                        if target == XmlTarget::Leptos {
                            pre_comments.push(format!(
                                "TODO port key (leptos keys live on For): {key_expr}"
                            ));
                            continue;
                        }
                        match rust_member_expr(key_expr) {
                            Some(mapped) => {
                                attr_str.push_str(&format!(" key={{{mapped}.clone()}}"))
                            }
                            None => attr_str.push_str(&format!(
                                " key=\"{{rustport: {}}}\"",
                                escape_rust_string(&sanitize_comment(key_expr))
                            )),
                        }
                        continue;
                    }
                }
                if let Some(payload) =
                    v.as_deref().and_then(|val| val.strip_prefix(BOOL_EXPR_SENTINEL))
                {
                    let name = xml_attr_name(k, is_component);
                    let (rust_cond, todo) = rust_condition(payload);
                    if let Some(original) = todo {
                        pre_comments.push(format!("TODO port boolean attribute {name}: {original}"));
                        attr_str.push_str(&format!(
                            " {name}=\"{{rustport: {}}}\"",
                            escape_rust_string(&sanitize_comment(&original))
                        ));
                    } else {
                        match target {
                            XmlTarget::Leptos => {
                                attr_str.push_str(&format!(" {name}=move || {rust_cond}"));
                            }
                            XmlTarget::Yew => {
                                attr_str.push_str(&format!(" {name}={{{rust_cond}}}"));
                            }
                        }
                    }
                    continue;
                }
                if let Some(payload) =
                    v.as_deref().and_then(|val| val.strip_prefix(TEMPLATE_EXPR_SENTINEL))
                {
                    let name = xml_attr_name(k, is_component);
                    if let Some(fmt_expr) = template_format_expr(payload) {
                        match target {
                            XmlTarget::Leptos => {
                                attr_str.push_str(&format!(" {name}=move || {fmt_expr}"));
                            }
                            XmlTarget::Yew => {
                                attr_str.push_str(&format!(" {name}={{{fmt_expr}}}"));
                            }
                        }
                        continue;
                    }
                }
                if is_raw_html_sink_attr(k) {
                    pre_comments.push(format!(
                        "SECURITY: raw HTML sink ({}) requires sanitization before porting",
                        sanitize_comment(k)
                    ));
                    continue;
                }
                if let Some(mapped) =
                    v.as_deref().and_then(|val| val.strip_prefix(VALUE_EXPR_SENTINEL))
                {
                    if is_safe_rust_member_path(mapped) {
                        let name = xml_attr_name(k, is_component);
                        match target {
                            XmlTarget::Leptos => {
                                attr_str.push_str(&format!(" {name}=move || {mapped}.clone()"));
                            }
                            XmlTarget::Yew => {
                                attr_str.push_str(&format!(" {name}={{{mapped}.clone()}}"));
                            }
                        }
                        continue;
                    }
                }
                let name = xml_attr_name(k, is_component);
                match v {
                    Some(val) => {
                        if (!is_component || !orig_is_component) && is_url_attr(k) {
                            if let Some(scheme) = dangerous_url_attr_scheme(k, val) {
                                pre_comments.push(format!(
                                    "SECURITY: blocked dangerous URL scheme ({scheme}) on {}",
                                    sanitize_comment(k)
                                ));
                                let safe_val = if k.eq_ignore_ascii_case("src")
                                    || k.eq_ignore_ascii_case("srcset")
                                {
                                    ""
                                } else {
                                    "#"
                                };
                                attr_str.push_str(&format!(" {name}=\"{safe_val}\""));
                                continue;
                            }
                        }
                        attr_str.push_str(&format!(" {name}=\"{}\"", escape_rust_string(val)));
                    }
                    None => {
                        attr_str.push_str(&format!(" {name}"));
                    }
                }
            }
            if interactive
                && !is_component
                && tag_name == "button"
                && !attrs.iter().any(|(k, v)| {
                    is_on_event_attr(k)
                        || v.as_deref()
                            .is_some_and(|val| val.starts_with(HANDLER_SENTINEL))
                })
            {
                let label = button_stub_label(children);
                match target {
                    XmlTarget::Leptos => attr_str.push_str(&format!(
                        " on:click=move |_| {{ /* TODO(rustport): wire {label} */ }}"
                    )),
                    XmlTarget::Yew => attr_str.push_str(&format!(
                        " onclick={{Callback::from(|_| {{ /* TODO(rustport): wire {label} */ }})}}"
                    )),
                }
            }
            for comment in pre_comments {
                out.push_str(&format!("{pad}// {}\n", sanitize_comment(&comment)));
            }
            if *self_closing || is_void || children.is_empty() {
                if is_void {
                    out.push_str(&format!("{pad}<{tag_name}{attr_str} />\n"));
                } else {
                    out.push_str(&format!("{pad}<{tag_name}{attr_str}></{tag_name}>\n"));
                }
            } else {
                if children.len() == 1 {
                    if let Node::Text(t) = &children[0] {
                        if !t.contains('\n') && !t.contains('\r') {
                            let trimmed = t.split_whitespace().collect::<Vec<_>>().join(" ");
                            if !trimmed.is_empty() {
                                let esc = escape_rust_string(&trimmed);
                                let inline = match target {
                                    XmlTarget::Leptos => {
                                        format!("{pad}<{tag_name}{attr_str}>\"{esc}\"</{tag_name}>")
                                    }
                                    XmlTarget::Yew => {
                                        format!("{pad}<{tag_name}{attr_str}>{{ \"{esc}\" }}</{tag_name}>")
                                    }
                                };
                                if inline.len() <= 80 {
                                    out.push_str(&inline);
                                    out.push('\n');
                                    return;
                                }
                            }
                        }
                    }
                }
                out.push_str(&format!("{pad}<{tag_name}{attr_str}>\n"));
                for ch in children {
                    render_xml_macro(ch, indent + 1, out, target, leptos_signals, ctx, interactive);
                }
                out.push_str(&format!("{pad}</{tag_name}>\n"));
            }
        }
    }
}

/// Attribute name for leptos/yew macros. Component props become snake_case
/// (dogfood: currentTheme was flattened); element attributes keep their
/// HTML/SVG names.
fn xml_attr_name(name: &str, is_component: bool) -> String {
    if is_component
        && !name.contains('-')
        && !name.contains(':')
        && name.chars().any(|c| c.is_ascii_uppercase())
    {
        to_snake_case(name)
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_html_to_dioxus_rsx() {
        let html = r#"<!doctype html><html><body><div class="card"><h1>Hello</h1><input type="text" required /></div></body></html>"#;
        let out = convert_html(html, HtmlTarget::DioxusRsx, "Home");
        assert!(out.contains("rsx! {"));
        assert!(out.contains("class: \"card\""));
        assert!(out.contains("r#type: \"text\""));
        assert!(out.contains("required: true"));
        assert!(out.contains("\"Hello\""));
    }

    #[test]
    fn converts_html_to_leptos_and_yew() {
        let html = r#"<section><p>Hi</p><br></section>"#;
        let leptos = convert_html(html, HtmlTarget::LeptosView, "Demo");
        assert!(leptos.contains("view! {"));
        assert!(leptos.contains("<br />"));

        let yew = convert_html(html, HtmlTarget::YewHtml, "Demo");
        assert!(yew.contains("html! {"));
        assert!(yew.contains("{ \"Hi\" }"));
    }

    #[test]
    fn converts_dioxus_viewbox_and_yew_snake_case_fn() {
        let html = r#"<svg viewBox="0 0 24 24"><line x1="0" y1="0" x2="24" y2="24" /></svg>"#;
        let dioxus = convert_html(html, HtmlTarget::DioxusRsx, "BerandaPage");
        assert!(dioxus.contains("view_box: \"0 0 24 24\""));
        assert!(!dioxus.contains("viewbox:"));

        let yew = convert_html(html, HtmlTarget::YewHtml, "BerandaPage");
        assert!(yew.contains("#[function_component(BerandaPage)]"));
        assert!(yew.contains("pub fn beranda_page() -> Html"));
        assert_eq!(to_snake_case("HTMLView"), "html_view");
    }

    #[test]
    fn prevents_code_comment_and_format_injection() {
        let html = "<!-- hi\revil() --><div>{injected}</div>";
        let out = convert_html(html, HtmlTarget::DioxusRsx, "Bad() { panic!() }");
        assert!(out.contains("pub fn Badpanic() -> Element"));
        assert!(!out.contains('\r'));
        assert!(out.contains("// hi evil()"));
        assert!(out.contains("\"{{injected}}\""));
    }

    #[test]
    fn maps_additional_svg_attrs_for_dioxus() {
        let html = r#"<svg viewBox="0 0 10 10" preserveAspectRatio="xMidYMid meet"></svg>"#;
        let out = convert_html(html, HtmlTarget::DioxusRsx, "Icon");
        assert!(out.contains("view_box: \"0 0 10 10\""));
        assert!(out.contains("preserve_aspect_ratio: \"xMidYMid meet\""));
    }

    #[test]
    fn title_surfaces_as_comment_not_silent_drop() {
        let html = "<html><head><title>My Page</title></head><body><p>Hi</p></body></html>";
        let out = convert_html(html, HtmlTarget::DioxusRsx, "Home");
        assert!(out.contains("// document title (port to document head): My Page"), "{out}");
        assert!(out.contains("\"Hi\""), "{out}");
    }

    #[test]
    fn camel_case_props_become_snake_case_not_flattened() {
        assert_eq!(dioxus_attr_name("currentTheme"), "current_theme");
        assert_eq!(dioxus_attr_name("onToggleTheme"), "on_toggle_theme");
        assert_eq!(xml_attr_name("currentTheme", true), "current_theme");
        assert_eq!(xml_attr_name("viewBox", false), "viewBox");
    }

    #[test]
    fn rust_condition_maps_simple_forms_only() {
        assert_eq!(rust_condition("isMenuOpen"), ("is_menu_open".into(), None));
        assert_eq!(rust_condition("!ready"), ("!ready".into(), None));
        assert_eq!(
            rust_condition("currentTheme === 'dark'"),
            ("current_theme == \"dark\"".into(), None)
        );
        let (expr, todo) = rust_condition("items.length > 0 && ready");
        assert_eq!(expr, "true");
        assert!(todo.is_some());
    }

    #[test]
    fn blocks_sentinel_spoofing_in_html_and_direct_nodes() {
        let hostile_html = "<a href=\"\u{2}valexpr\u{2}panic!()\" class=\"\u{2}tplexpr\u{2}x\u{3}evil()\">hi</a>";
        for target in [
            HtmlTarget::DioxusRsx,
            HtmlTarget::LeptosView,
            HtmlTarget::YewHtml,
        ] {
            let out = convert_html(hostile_html, target, "Safe");
            assert!(!out.contains("panic!().clone()"), "{out}");
            assert!(!out.contains("format!(\"x\", evil())"), "{out}");
            assert!(!out.contains('\u{2}'), "{out}");
            assert!(!out.contains('\u{3}'), "{out}");
        }

        // Direct Node / ComponentProp API defense-in-depth
        let nodes = vec![
            Node::Expr("evil();".to_string()),
            Node::List {
                collection: "evil()".to_string(),
                item: "1bad$item".to_string(),
                index: Some("fn".to_string()),
                key: None,
                body: vec![Node::Element {
                    tag: "li".to_string(),
                    attrs: vec![
                        (
                            "href".to_string(),
                            Some(format!("{VALUE_EXPR_SENTINEL}panic!()")),
                        ),
                        (
                            "class".to_string(),
                            Some(format!("{TEMPLATE_EXPR_SENTINEL}a {{}}\u{3}evil()")),
                        ),
                    ],
                    children: vec![],
                    self_closing: false,
                }],
            },
        ];
        let bad_props = vec![ComponentProp {
            name: "x: String); evil(); //".to_string(),
            rust_type: "String { evil() }".to_string(),
            optional: false,
        }];
        for target in [
            HtmlTarget::DioxusRsx,
            HtmlTarget::LeptosView,
            HtmlTarget::YewHtml,
        ] {
            let out = convert_nodes_with_props_and_prelude(&nodes, target, "Safe", &bad_props, &[]);
            assert!(!out.contains("in evil()"), "{out}");
            assert!(!out.contains("evil().iter()"), "{out}");
            assert!(!out.contains("evil().clone()"), "{out}");
            assert!(!out.contains("format!(\"a {}\", evil())"), "{out}");
            assert!(!out.contains("String { evil() }"), "{out}");
            assert!(out.contains("p_1bad_item"), "{out}");
            assert!(out.contains("String"), "{out}");
        }
    }

    #[test]
    fn blocks_svg_xhtml_data_urls_unicode_bidi_and_additional_raw_html_sinks() {
        assert_eq!(
            dangerous_url_scheme("data:image/svg+xml,<svg/>"),
            Some("data:image/svg+xml")
        );
        assert_eq!(
            dangerous_url_scheme("data:application/xhtml+xml,<html/>"),
            Some("data:application/xhtml+xml")
        );
        assert_eq!(
            dangerous_url_scheme("\u{200B}\u{202E}JaVa\u{00A0}ScRiPt:void(0)"),
            Some("javascript:")
        );
        assert!(is_url_attr("poster"));
        assert!(is_url_attr("srcset"));
        assert!(is_url_attr("data"));
        assert!(is_raw_html_sink_attr("x-html"));
        assert!(is_raw_html_sink_attr("[innerHTML]"));
        assert!(is_raw_html_sink_attr("innerHTML"));
        let html = r#"<object data="data:image/svg+xml,<svg/>"></object><div x-html="raw"></div>"#;
        let out = convert_html(html, HtmlTarget::LeptosView, "SafeCheck");
        assert!(!out.contains("<svg/>"), "{out}");
        assert!(out.contains(r##"<object data="#">"##), "{out}");
        assert!(out.contains("SECURITY: blocked dangerous URL scheme (data:image/svg+xml)"), "{out}");
        assert!(out.contains("SECURITY: raw HTML sink (x-html)"), "{out}");

        // Strict data: allowlist (block active/unlisted subtypes, allow safe raster)
        assert_eq!(dangerous_url_scheme("data:text/ecmascript,alert(1)"), Some("data:"));
        assert_eq!(dangerous_url_scheme("data:image/png;base64,iVBORw0KGgo="), None);
        assert_eq!(dangerous_url_scheme("data:image/png+xml,<svg/>"), Some("data:"));

        // Multi-candidate srcset bypass prevention
        assert_eq!(
            dangerous_url_attr_scheme("srcset", "safe.png 1x, javascript:alert(1) 2x"),
            Some("javascript:")
        );
        assert_eq!(
            dangerous_url_attr_scheme("srcset", "safe.png 1x, data:image/svg+xml;base64,PHN2Zy8+ 2x"),
            Some("data:image/svg+xml")
        );
        assert_eq!(
            dangerous_url_attr_scheme("srcset", "safe.png 1x, data:image/png;base64,iVBORw0KGgo= 2x"),
            Some("data:")
        );
        let srcset_html = r#"<img srcset="safe.png 1x, javascript:alert(1) 2x" />"#;
        let srcset_out = convert_html(srcset_html, HtmlTarget::LeptosView, "SrcsetCheck");
        assert!(!srcset_out.contains("javascript:alert"), "{srcset_out}");
        assert!(srcset_out.contains("SECURITY: blocked dangerous URL scheme (javascript:) on srcset"), "{srcset_out}");
    }

    #[test]
    fn neutralizes_dangerous_url_schemes_and_flags_raw_html_sinks() {
        let html = concat!(
            "<a href=\"javascript:alert(1)\">x</a>",
            "<a href=\"  JaVa\tScRiPt:alert(2)\">y</a>",
            "<iframe src=\"vbscript:msgbox(1)\"></iframe>",
            "<form action=\"data:text/html,<script>alert(1)</script>\"></form>",
            "<div v-html=\"raw\" set:html=\"raw2\" dangerouslySetInnerHTML=\"raw3\"></div>",
            "<a href=\"https://example.com\">ok</a>",
            "<img src=\"data:image/png;base64,AAAA\" />"
        );
        for target in [
            HtmlTarget::DioxusRsx,
            HtmlTarget::LeptosView,
            HtmlTarget::YewHtml,
        ] {
            let out = convert_html(html, target, "Safe");
            assert!(!out.to_ascii_lowercase().contains("alert(1)"), "{out}");
            assert!(!out.to_ascii_lowercase().contains("alert(2)"), "{out}");
            assert!(!out.to_ascii_lowercase().contains("msgbox(1)"), "{out}");
            assert!(out.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{out}");
            assert!(out.contains("SECURITY: blocked dangerous URL scheme (vbscript:)"), "{out}");
            assert!(out.contains("SECURITY: blocked dangerous URL scheme (data:text/html)"), "{out}");
            assert!(out.contains("SECURITY: raw HTML sink (v-html)"), "{out}");
            assert!(out.contains("SECURITY: raw HTML sink (set:html)"), "{out}");
            assert!(out.contains("SECURITY: raw HTML sink (dangerouslySetInnerHTML)"), "{out}");
            assert!(out.contains("https://example.com"), "{out}");
            assert!(out.contains("data:image/png;base64,AAAA"), "{out}");
        }
    }

    #[test]
    fn srcset_tokenizer_preserves_embedded_commas_and_enforces_caps_and_schemes() {
        // Embedded commas inside CDN URLs stay intact.
        let cdn = "https://cdn.example.com/w_400,q_80/hero.jpg 1x, https://cdn.example.com/w_800,q_80/hero.jpg 2x";
        let res = parse_srcset(cdn);
        assert!(res.rejected_schemes.is_empty());
        assert!(res.opaque_spans.is_empty());
        assert_eq!(res.candidates.len(), 2);
        assert_eq!(res.candidates[0].url, "https://cdn.example.com/w_400,q_80/hero.jpg");
        assert_eq!(res.candidates[0].descriptor.as_deref(), Some("1x"));
        assert_eq!(res.candidates[1].url, "https://cdn.example.com/w_800,q_80/hero.jpg");
        assert_eq!(res.candidates[1].descriptor.as_deref(), Some("2x"));

        // Relative paths and trailing-comma bare URLs work.
        let rel = "/img/a,1.png, ./img/b.png 2x";
        let rel_res = parse_srcset(rel);
        assert_eq!(rel_res.candidates.len(), 2);
        assert_eq!(rel_res.candidates[0].url, "/img/a,1.png");
        assert_eq!(rel_res.candidates[0].descriptor, None);
        assert_eq!(rel_res.candidates[1].url, "./img/b.png");
        assert_eq!(rel_res.candidates[1].descriptor.as_deref(), Some("2x"));

        // Reject javascript:, data:, vbscript: unconditionally in srcset.
        let bad = "javascript:alert(1) 1x, data:image/png;base64,AAAA 2x, vbscript:msgbox(1) 3x, https://ok.example/a.jpg 4x";
        let bad_res = parse_srcset(bad);
        assert_eq!(bad_res.candidates.len(), 1);
        assert_eq!(bad_res.candidates[0].url, "https://ok.example/a.jpg");
        assert_eq!(bad_res.rejected_schemes, vec!["javascript:", "data:", "vbscript:"]);

        // 32-candidate cap emits OpaqueSpan::ItemCap and stops cleanly.
        let many: String = (0..40)
            .map(|i| format!("https://cdn.example.com/img_{i}.jpg {}w", (i + 1) * 100))
            .collect::<Vec<_>>()
            .join(", ");
        let many_res = parse_srcset(&many);
        assert_eq!(many_res.candidates.len(), crate::safety::MAX_SRCSET_CANDIDATES);
        assert_eq!(many_res.opaque_spans.len(), 1);
        assert_eq!(many_res.opaque_spans[0].kind, crate::safety::OpaqueSpanKind::Srcset);
        assert_eq!(many_res.opaque_spans[0].reason, crate::safety::OpaqueSpanReason::ItemCap);

        // 2048-byte URL cap emits OpaqueSpan::ByteCap and skips oversized URL.
        let huge_url = format!("https://cdn.example.com/{}.jpg 1x, /ok.jpg 2x", "a".repeat(2100));
        let huge_res = parse_srcset(&huge_url);
        assert_eq!(huge_res.candidates.len(), 1);
        assert_eq!(huge_res.candidates[0].url, "/ok.jpg");
        assert_eq!(huge_res.opaque_spans.len(), 1);
        assert_eq!(huge_res.opaque_spans[0].reason, crate::safety::OpaqueSpanReason::ByteCap);
        // Oversized srcset fails closed in dangerous_url_attr_scheme.
        assert_eq!(
            dangerous_url_attr_scheme("srcset", &huge_url),
            Some("srcset-cap-exceeded:")
        );

        // Cap bypass guard: >32 valid candidates followed by javascript: fails closed.
        let cap_bypass = format!("{many}, javascript:alert(1) 99x");
        assert_eq!(
            dangerous_url_attr_scheme("srcset", &cap_bypass),
            Some("srcset-cap-exceeded:")
        );

        // Byte-cap bypass guard: oversized javascript:/data: URLs are still rejected by scheme.
        let huge_js = format!("javascript:alert(1)//{} 1x", "a".repeat(2100));
        assert_eq!(
            dangerous_url_attr_scheme("srcset", &huge_js),
            Some("javascript:")
        );
        let huge_data = format!("data:text/html,{} 1x", "a".repeat(2100));
        assert_eq!(
            dangerous_url_attr_scheme("srcset", &huge_data),
            Some("data:text/html")
        );

        // Unbounded allocation guard: 1000 rejected entries stop at 32 seen candidates.
        let flood = "javascript:a, ".repeat(1000);
        let flood_res = parse_srcset(&flood);
        assert!(flood_res.candidates.is_empty());
        assert_eq!(flood_res.rejected_schemes.len(), crate::safety::MAX_SRCSET_CANDIDATES);
        assert_eq!(flood_res.opaque_spans.len(), 1);
        assert_eq!(flood_res.opaque_spans[0].reason, crate::safety::OpaqueSpanReason::ItemCap);

        // Protocol-relative URLs are rejected in srcset.
        assert_eq!(
            dangerous_url_attr_scheme("srcset", "//evil.example/a.png 1x"),
            Some("protocol-relative:")
        );
    }

    #[test]
    fn rust_literal_array_maps_homogeneous_literals_and_rejects_mixed_or_nested() {
        assert_eq!(
            rust_literal_array(r#"["v0.3.1-beta03", 'v0.3.0']"#),
            Some(r#"vec!["v0.3.1-beta03", "v0.3.0"]"#.to_string())
        );
        assert_eq!(
            rust_literal_array("[1, 2, 3,]"),
            Some("vec![1, 2, 3]".to_string())
        );
        assert_eq!(
            rust_literal_array("[true, false]"),
            Some("vec![true, false]".to_string())
        );
        assert_eq!(rust_literal_array("[]"), None);
        assert_eq!(rust_literal_array(r#"["a", 1]"#), None);
        assert_eq!(rust_literal_array("[1, 2.5]"), None);
        assert_eq!(rust_literal_array("[[1], [2]]"), None);
        assert_eq!(rust_literal_array("[foo()]"), None);
    }

    #[test]
    fn leptos_show_and_for_read_signals_with_get_while_props_stay_plain() {
        let nodes = vec![
            Node::Conditional {
                cond: "showDrafts".to_string(),
                then: vec![Node::Text("Visible".to_string())],
                else_: vec![],
            },
            Node::Conditional {
                cond: "isAdmin".to_string(),
                then: vec![Node::Text("Admin".to_string())],
                else_: vec![],
            },
            Node::List {
                collection: "releases".to_string(),
                item: "rel".to_string(),
                index: None,
                key: Some("rel".to_string()),
                body: vec![Node::Expr("rel".to_string())],
            },
            Node::List {
                collection: "propItems".to_string(),
                item: "item".to_string(),
                index: None,
                key: Some("item".to_string()),
                body: vec![Node::Expr("item".to_string())],
            },
        ];
        let prelude = vec![
            "let (show_drafts, set_show_drafts) = signal(true);".to_string(),
            r#"let (releases, set_releases) = signal(vec!["a", "b"]);"#.to_string(),
        ];
        let out = convert_nodes_with_props_and_prelude(
            &nodes,
            HtmlTarget::LeptosView,
            "Demo",
            &[],
            &prelude,
        );
        assert!(out.contains("<Show when=move || show_drafts.get()>"), "{out}");
        assert!(out.contains("<Show when=move || is_admin>"), "{out}");
        assert!(out.contains("each=move || releases.get()"), "{out}");
        assert!(out.contains("each=move || prop_items.clone()"), "{out}");
    }

    #[test]
    fn custom_mappings_rewrite_before_url_and_raw_html_sanitization_and_stateless_ignores_rules() {
        let cfg = crate::config::parse_config(
            r#"
config_version = 2
[mappings.components]
UiLink = "a"
[mappings.attributes]
"UiLink.goTo" = "href"
"UiLink.variant" = ""
"Card.rawBody" = "dangerouslySetInnerHTML"
"#,
        )
        .unwrap();

        let html = r#"<UiLink goTo="javascript:alert(1)" variant="ghost">Go</UiLink><Card rawBody="<img onerror=alert(1)>">Hi</Card>"#;
        // Stateless convert_html does not load or apply mappings.
        let stateless = convert_html(html, HtmlTarget::DioxusRsx, "Page");
        assert!(stateless.contains("UiLink {"));

        // With ConversionContext, tag rewrites recompute is_component and attribute rewrites run before sanitization.
        for target in [HtmlTarget::DioxusRsx, HtmlTarget::LeptosView, HtmlTarget::YewHtml] {
            let mut stats = crate::config::MappingStats::default();
            let mut ctx = crate::config::ConversionContext {
                rules: &cfg.mappings,
                stats: Some(&mut stats),
            };
            let out = convert_html_with_context(html, target, "Page", Some(&mut ctx));
            assert!(!out.contains("UiLink"), "UiLink should be rewritten to a: {out}");
            assert!(!out.contains("variant"), "dropped attribute should not appear: {out}");
            assert!(
                out.contains("SECURITY: blocked dangerous URL scheme (javascript:) on href"),
                "expected blocked javascript URL for {target:?}: {out}"
            );
            assert!(
                out.contains("SECURITY: raw HTML sink (dangerouslySetInnerHTML)"),
                "expected blocked raw HTML sink for {target:?}: {out}"
            );
            assert_eq!(stats.applied.components, 1);
            assert_eq!(stats.applied.attributes, 3);
            assert_eq!(stats.applied.total(), 4);
            assert_eq!(stats.unmapped_counts.get("Card").copied(), Some(1));
        }
    }

    #[test]
    fn v034_goldfish_hardening_utf8_attr_nested_comment_sentinels_and_lowercase_remap() {
        // 1. Multi-byte UTF-8 attribute names starting with 1-byte or 3-byte char must never panic
        let hostile_attrs = "<button aé=\"1\" €a=\"2\">Save /* \u{202E}evil */</button>";
        let leptos = convert_html_with_options(
            hostile_attrs,
            HtmlTarget::LeptosView,
            "Btn",
            ConvertHtmlOptions {
                mode: ConvertHtmlMode::Snippet,
                interactive: true,
            },
        );
        // Nested /* and BiDi override must be neutralized inside the block comment
        assert!(leptos.contains("on:click=move |_| { /* TODO(rustport): wire "), "{leptos}");
        assert!(!leptos.contains('\u{202E}'), "{leptos}");
        assert!(!leptos.contains("wire Save /*"), "nested /* must be neutralized:\n{leptos}");
        let warns = analyze_html_warnings(hostile_attrs, None);
        assert!(warns.len() <= MAX_HTML_WARNINGS);

        // 2. Raw HTML entrypoints strip internal sentinels before parsing
        let spoofed = format!(
            "<div a=\"{SPREAD_SENTINEL}evil\" b=\"{ATTR_EXPR_SENTINEL}evil\">ok</div>"
        );
        let dioxus = convert_html_with_options(
            &spoofed,
            HtmlTarget::DioxusRsx,
            "Safe",
            ConvertHtmlOptions::default(),
        );
        assert!(
            !dioxus.contains("TODO port spread props") && !dioxus.contains("TODO port attribute expression"),
            "raw HTML must not spoof internal sentinels:\n{dioxus}"
        );

        // 3. Lowercase HTML tag remapped to PascalCase component still neutralizes javascript: URLs
        let mut rules = crate::config::MappingRules::default();
        rules
            .components
            .insert("a".to_string(), "CustomLink".to_string());
        let mut ctx = ConversionContext { rules: &rules, stats: None };
        let mapped = convert_html_with_context(
            "<a href=\"javascript:alert(1)\">Click</a>",
            HtmlTarget::LeptosView,
            "Nav",
            Some(&mut ctx),
        );
        assert!(mapped.contains("<CustomLink"), "{mapped}");
        assert!(
            !mapped.contains("javascript:alert"),
            "lowercase->PascalCase remap must still block javascript: URLs:\n{mapped}"
        );
    }

    #[test]
    fn convert_html_snippet_inline_leaves_interactive_and_warnings_on_sidebar_fixture() {
        let sidebar = r#"<aside class="nada-sidebar"><nav><button class="sb-item active" type="button">Home</button><button class="sb-item" type="button">Settings</button></nav><div class="sb-footer">v1</div></aside>"#;

        // 1. Leptos snippet mode: raw view! block + compact inline leaf, no wrapper
        let leptos_snip = convert_html_with_options(
            sidebar,
            HtmlTarget::LeptosView,
            "Sidebar",
            ConvertHtmlOptions {
                mode: ConvertHtmlMode::Snippet,
                interactive: false,
            },
        );
        assert!(leptos_snip.starts_with("view! {\n"), "{leptos_snip}");
        assert!(!leptos_snip.contains("use leptos::prelude::*;"), "{leptos_snip}");
        assert!(!leptos_snip.contains("#[component]"), "{leptos_snip}");
        assert!(
            leptos_snip.contains("<button class=\"sb-item\" type=\"button\">\"Settings\"</button>"),
            "short single-text leaf should render inline: {leptos_snip}"
        );
        assert!(!leptos_snip.contains("on:click"), "default interactive=false must not inject click stub: {leptos_snip}");

        // 2. Leptos default component mode preserves wrapper
        let leptos_comp = convert_html_with_options(
            sidebar,
            HtmlTarget::LeptosView,
            "Sidebar",
            ConvertHtmlOptions::default(),
        );
        assert!(leptos_comp.contains("use leptos::prelude::*;"), "{leptos_comp}");
        assert!(leptos_comp.contains("#[component]\npub fn Sidebar() -> impl IntoView"), "{leptos_comp}");

        // 3. Interactive stubs across Leptos, Dioxus, and Yew
        let leptos_int = convert_html_with_options(
            sidebar,
            HtmlTarget::LeptosView,
            "Sidebar",
            ConvertHtmlOptions {
                mode: ConvertHtmlMode::Snippet,
                interactive: true,
            },
        );
        assert!(leptos_int.contains("on:click=move |_| { /* TODO(rustport): wire Home */ }"), "{leptos_int}");

        let dioxus_int = convert_html_with_options(
            sidebar,
            HtmlTarget::DioxusRsx,
            "Sidebar",
            ConvertHtmlOptions {
                mode: ConvertHtmlMode::Snippet,
                interactive: true,
            },
        );
        assert!(dioxus_int.starts_with("rsx! {\n"), "{dioxus_int}");
        assert!(dioxus_int.contains("onclick: move |_| { /* TODO(rustport): wire Home */ },"), "{dioxus_int}");

        let yew_int = convert_html_with_options(
            sidebar,
            HtmlTarget::YewHtml,
            "Sidebar",
            ConvertHtmlOptions {
                mode: ConvertHtmlMode::Snippet,
                interactive: true,
            },
        );
        assert!(yew_int.starts_with("html! {\n"), "{yew_int}");
        assert!(yew_int.contains("onclick={Callback::from(|_| { /* TODO(rustport): wire Home */ })}"), "{yew_int}");

        // 4. Deterministic warnings including known_classes check
        let known = vec!["nada-sidebar".to_string(), "sb-item".to_string()];
        let warnings = analyze_html_warnings(sidebar, Some(&known));
        assert!(warnings.iter().any(|w| w.contains("<aside>") && w.contains("aria-label")), "{warnings:?}");
        assert!(warnings.iter().any(|w| w.contains("2 unwired interactive element(s)")), "{warnings:?}");
        assert!(warnings.iter().any(|w| w.contains("static CSS class 'active'")), "{warnings:?}");
        assert!(
            warnings.iter().any(|w| w.contains("undefined class(es)") && w.contains("active") && w.contains("sb-footer")),
            "{warnings:?}"
        );
    }

    #[test]
    fn analyze_html_warnings_strips_forged_sentinels_and_sanitizes_bidi_class_tokens() {
        let forged = format!(
            "<button data-x=\"{HANDLER_SENTINEL}fake\" class=\"ok\u{202E}bad\">Save</button>"
        );
        let warnings = analyze_html_warnings(&forged, Some(&[]));
        assert!(
            warnings.iter().any(|w| w.contains("1 unwired interactive element(s)")),
            "forged sentinel must not suppress unwired interactive warning: {warnings:?}"
        );
        let css_warn = warnings
            .iter()
            .find(|w| w.contains("undefined class(es)"))
            .expect("expected undefined class warning");
        assert!(
            !css_warn.contains('\u{202E}'),
            "BiDi override must be stripped from class warning: {css_warn:?}"
        );
        assert!(css_warn.contains("okbad"), "{css_warn}");
    }
}
