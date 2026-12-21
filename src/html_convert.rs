//! Pure-Rust HTML -> Rust UI markup converter (Dioxus RSX, Leptos view!, Yew html!).

use crate::frameworks::HtmlTarget;
use crate::safety;

#[derive(Debug, Clone)]
enum Node {
    Element {
        tag: String,
        attrs: Vec<(String, Option<String>)>,
        children: Vec<Node>,
        self_closing: bool,
    },
    Text(String),
    Comment(String),
}

pub fn convert_html(html: &str, target: HtmlTarget, component_name: &str) -> String {
    let component_name = sanitize_component_name(component_name);
    let nodes = parse_nodes(html);
    let body_nodes = extract_body_or_all(&nodes);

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

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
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
        Node::Element {
            tag,
            attrs,
            children,
            self_closing,
        } => {
            let tag_ident = if tag.contains('-') {
                format!("\"{}\"", tag.to_ascii_lowercase())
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
        Node::Element {
            tag,
            attrs,
            children,
            self_closing,
        } => {
            let tag_name = tag.to_ascii_lowercase();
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
            if *self_closing || is_void_tag(&tag_name) || children.is_empty() {
                if is_void_tag(&tag_name) {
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

fn parse_nodes(input: &str) -> Vec<Node> {
    let mut parser = Parser {
        chars: input.chars().collect(),
        pos: 0,
    };
    parser.parse_children(None)
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn eof(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn starts_with(&self, s: &str) -> bool {
        let target: Vec<char> = s.chars().collect();
        if self.pos + target.len() > self.chars.len() {
            return false;
        }
        self.chars[self.pos..self.pos + target.len()] == target[..]
    }

    fn starts_with_ignore_case(&self, s: &str) -> bool {
        let target: Vec<char> = s.chars().collect();
        if self.pos + target.len() > self.chars.len() {
            return false;
        }
        for (i, ch) in target.iter().enumerate() {
            if !self.chars[self.pos + i].eq_ignore_ascii_case(ch) {
                return false;
            }
        }
        true
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn read_until(&mut self, needle: &str) -> String {
        let mut out = String::new();
        while !self.eof() && !self.starts_with(needle) {
            out.push(self.chars[self.pos]);
            self.pos += 1;
        }
        if self.starts_with(needle) {
            self.pos += needle.chars().count();
        }
        out
    }

    fn read_name(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':' || c == '.' {
                out.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        out
    }

    fn parse_children(&mut self, closing_tag: Option<&str>) -> Vec<Node> {
        let mut nodes = Vec::new();
        while !self.eof() {
            if self.starts_with("<!--") {
                self.pos += 4;
                let comment = self.read_until("-->");
                nodes.push(Node::Comment(comment));
                continue;
            }
            if self.starts_with_ignore_case("<!doctype") {
                let _ = self.read_until(">");
                continue;
            }
            if self.starts_with("</") {
                if let Some(expected) = closing_tag {
                    let save = self.pos;
                    self.pos += 2;
                    self.skip_ws();
                    let name = self.read_name();
                    let _ = self.read_until(">");
                    if name.eq_ignore_ascii_case(expected) {
                        return nodes;
                    }
                    // Mismatched closing tag — backtrack only if not expected.
                    let _ = save;
                    continue;
                } else {
                    let _ = self.read_until(">");
                    continue;
                }
            }
            if self.peek() == Some('<') {
                if let Some(el) = self.parse_element() {
                    nodes.push(el);
                    continue;
                }
            }
            let mut text = String::new();
            while !self.eof() && self.peek() != Some('<') {
                text.push(self.chars[self.pos]);
                self.pos += 1;
            }
            if !text.trim().is_empty() {
                nodes.push(Node::Text(text));
            }
        }
        nodes
    }

    fn parse_element(&mut self) -> Option<Node> {
        if self.peek() != Some('<') {
            return None;
        }
        self.pos += 1;
        let tag = self.read_name();
        if tag.is_empty() {
            return None;
        }

        let mut attrs = Vec::new();
        let mut self_closing = false;

        loop {
            self.skip_ws();
            if self.eof() {
                break;
            }
            if self.starts_with("/>") {
                self.pos += 2;
                self_closing = true;
                break;
            }
            if self.peek() == Some('>') {
                self.pos += 1;
                break;
            }
            let name = self.read_name();
            if name.is_empty() {
                self.pos += 1;
                continue;
            }
            self.skip_ws();
            let val = if self.peek() == Some('=') {
                self.pos += 1;
                self.skip_ws();
                Some(self.parse_attr_value())
            } else {
                None
            };
            attrs.push((name, val));
        }

        let lower = tag.to_ascii_lowercase();
        let void = is_void_tag(&lower);
        let children = if self_closing || void {
            Vec::new()
        } else if lower == "script" || lower == "style" {
            let close = format!("</{lower}");
            let mut raw = String::new();
            while !self.eof() && !self.starts_with_ignore_case(&close) {
                raw.push(self.chars[self.pos]);
                self.pos += 1;
            }
            if !self.eof() {
                let _ = self.read_until(">");
            }
            vec![Node::Comment(format!(
                "inline <{lower}> skipped ({} chars) — port manually",
                raw.len()
            ))]
        } else {
            self.parse_children(Some(&tag))
        };

        Some(Node::Element {
            tag,
            attrs,
            children,
            self_closing: self_closing || void,
        })
    }

    fn parse_attr_value(&mut self) -> String {
        match self.peek() {
            Some('"') => {
                self.pos += 1;
                self.read_until("\"")
            }
            Some('\'') => {
                self.pos += 1;
                self.read_until("'")
            }
            _ => {
                let mut out = String::new();
                while let Some(c) = self.peek() {
                    if c.is_whitespace() || c == '>' || c == '/' {
                        break;
                    }
                    out.push(c);
                    self.pos += 1;
                }
                out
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
}
