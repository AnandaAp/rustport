//! Pure-Rust HTML -> Rust UI markup converter (Dioxus RSX, Leptos view!, Yew html!).

use crate::frameworks::HtmlTarget;
use crate::html_parser::{is_void_tag, parse_nodes, Node};
use crate::safety;

pub fn convert_html(html: &str, target: HtmlTarget, component_name: &str) -> String {
    let nodes = parse_nodes(html);
    let body_nodes: Vec<Node> = extract_body_or_all(&nodes).into_iter().cloned().collect();
    convert_nodes(&body_nodes, target, component_name)
}

/// Render an already-parsed node tree (shared by HTML and JSX conversion).
pub fn convert_nodes(nodes: &[Node], target: HtmlTarget, component_name: &str) -> String {
    let component_name = sanitize_component_name(component_name);
    let body_nodes: Vec<&Node> = nodes.iter().collect();

    match target {
        HtmlTarget::DioxusRsx => {
            let mut inner = String::new();
            for node in body_nodes {
                render_dioxus(node, 2, &mut inner);
            }
            if inner.is_empty() {
                inner.push_str("        // empty HTML input\n");
            }
            format!(
                "use dioxus::prelude::*;\n\n#[component]\npub fn {component_name}() -> Element {{\n    rsx! {{\n{inner}    }}\n}}\n"
            )
        }
        HtmlTarget::LeptosView => {
            let mut inner = String::new();
            for node in body_nodes {
                render_xml_macro(node, 2, &mut inner, false);
            }
            if inner.is_empty() {
                inner.push_str("        // empty HTML input\n");
            }
            format!(
                "use leptos::prelude::*;\n\n#[component]\npub fn {component_name}() -> impl IntoView {{\n    view! {{\n{inner}    }}\n}}\n"
            )
        }
        HtmlTarget::YewHtml => {
            let mut inner = String::new();
            for node in body_nodes {
                render_xml_macro(node, 2, &mut inner, true);
            }
            if inner.is_empty() {
                inner.push_str("        // empty HTML input\n");
            }
            format!(
                "use yew::prelude::*;\n\n#[function_component({component_name})]\npub fn {fn_name}() -> Html {{\n    html! {{\n{inner}    }}\n}}\n",
                fn_name = to_snake_case(&component_name)
            )
        }
        HtmlTarget::None => {
            "// Target framework does not use HTML-like macro syntax.\n".to_string()
        }
    }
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
    raw.trim()
        .chars()
        .map(|c| match c {
            '\n' | '\r' | '\u{2028}' | '\u{2029}' => ' ',
            c if (c as u32) < 0x20 => ' ',
            c => c,
        })
        .collect::<String>()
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

fn to_snake_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let chars: Vec<char> = s.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                let prev = chars[i - 1];
                let next_is_lower = chars.get(i + 1).is_some_and(|c| c.is_ascii_lowercase());
                if prev != '_' && (prev.is_ascii_lowercase() || prev.is_ascii_digit() || next_is_lower)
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
        other if other.contains('-') => format!("\"{other}\""),
        other => other.to_string(),
    }
}

fn render_dioxus(node: &Node, indent: usize, out: &mut String) {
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
                render_dioxus(ch, indent, out);
            }
        }
        Node::Element {
            tag,
            attrs,
            children,
            self_closing,
        } => {
            let tag_ident = if tag.contains('-') {
                format!("\"{}\"", tag.to_ascii_lowercase())
            } else if tag.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                // JSX component tag: keep case (member expressions collapse to last segment).
                tag.rsplit('.').next().unwrap_or(tag).to_string()
            } else {
                tag.to_ascii_lowercase()
            };
            out.push_str(&format!("{pad}{tag_ident} {{\n"));
            for (k, v) in attrs {
                let key = dioxus_attr_name(k);
                match v {
                    Some(val) => {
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
            if !*self_closing {
                for ch in children {
                    render_dioxus(ch, indent + 1, out);
                }
            }
            out.push_str(&format!("{pad}}}\n"));
        }
    }
}

fn render_xml_macro(node: &Node, indent: usize, out: &mut String, quote_text: bool) {
    let pad = "    ".repeat(indent);
    match node {
        Node::Text(t) => {
            let trimmed = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if !trimmed.is_empty() {
                let esc = escape_rust_string(&trimmed);
                if quote_text {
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
                render_xml_macro(ch, indent + 1, out, quote_text);
            }
            out.push_str(&format!("{pad}</>\n"));
        }
        Node::Element {
            tag,
            attrs,
            children,
            self_closing,
        } => {
            let is_component = tag.chars().next().is_some_and(|c| c.is_ascii_uppercase());
            let tag_name = if is_component {
                tag.rsplit('.').next().unwrap_or(tag).to_string()
            } else {
                tag.to_ascii_lowercase()
            };
            let is_void = !is_component && is_void_tag(&tag_name);
            let mut attr_str = String::new();
            for (k, v) in attrs {
                match v {
                    Some(val) => {
                        attr_str.push_str(&format!(" {k}=\"{}\"", escape_rust_string(val)));
                    }
                    None => {
                        attr_str.push_str(&format!(" {k}"));
                    }
                }
            }
            if *self_closing || is_void || children.is_empty() {
                if is_void {
                    out.push_str(&format!("{pad}<{tag_name}{attr_str} />\n"));
                } else {
                    out.push_str(&format!("{pad}<{tag_name}{attr_str}></{tag_name}>\n"));
                }
            } else {
                out.push_str(&format!("{pad}<{tag_name}{attr_str}>\n"));
                for ch in children {
                    render_xml_macro(ch, indent + 1, out, quote_text);
                }
                out.push_str(&format!("{pad}</{tag_name}>\n"));
            }
        }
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
}
