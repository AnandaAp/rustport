//! JSX/TSX extraction and conversion to Rust UI macros (Dioxus RSX, Leptos view!, Yew html!).
//!
//! This is a deterministic, std-only markup extractor, not a JavaScript parser.
//! It finds JSX returned from components or assigned to variables, builds the
//! shared [`Node`] tree, and renders through `html_convert`. JavaScript
//! expressions are never evaluated: `{expr}` children become clearly-marked
//! placeholder comments and expression attributes become placeholder strings,
//! so a human or agent ports the logic separately.

use crate::frameworks::HtmlTarget;
use crate::html_convert;
use crate::html_parser::{is_void_tag, Node};

const MAX_JSX_DEPTH: usize = 128;
const MAX_PLACEHOLDER_CHARS: usize = 80;

/// Convert JSX/TSX source into a Rust component for `target`.
pub fn convert_jsx(source: &str, target: HtmlTarget, component_name: &str) -> String {
    let roots = extract_jsx_roots(source);
    if roots.is_empty() {
        let note = vec![Node::Comment(
            "no JSX found in source; port this component manually".to_string(),
        )];
        return html_convert::convert_nodes(&note, target, component_name);
    }
    html_convert::convert_nodes(&roots, target, component_name)
}

/// Extract every top-level JSX root anchored in expression position
/// (`return <...>`, `=> <...>`, `= <...>`, ternary/logical branches, ...).
/// Multiple roots are wrapped in a single fragment node.
pub fn extract_jsx_roots(source: &str) -> Vec<Node> {
    let chars: Vec<char> = source.chars().collect();
    let mut pos = 0usize;
    let mut roots: Vec<Node> = Vec::new();
    let mut prev_significant: Option<char> = None;
    let mut last_word = String::new();

    while pos < chars.len() {
        let c = chars[pos];
        // Skip JS strings, template literals, and comments so markup inside
        // them is never mistaken for JSX.
        if c == '\'' || c == '"' {
            pos = skip_quoted(&chars, pos, c);
            prev_significant = Some(c);
            last_word.clear();
            continue;
        }
        if c == '`' {
            pos = skip_template(&chars, pos);
            prev_significant = Some('`');
            last_word.clear();
            continue;
        }
        if c == '/' && chars.get(pos + 1) == Some(&'/') {
            while pos < chars.len() && chars[pos] != '\n' {
                pos += 1;
            }
            continue;
        }
        if c == '/' && chars.get(pos + 1) == Some(&'*') {
            pos = skip_block_comment(&chars, pos);
            continue;
        }
        if c == '<' && is_jsx_start(&chars, pos) && in_expression_position(prev_significant, &last_word)
        {
            let mut parser = JsxParser {
                chars: &chars,
                pos,
                depth: 0,
            };
            if let Some(node) = parser.parse_element() {
                roots.push(node);
                pos = parser.pos;
                prev_significant = Some('>');
                last_word.clear();
                continue;
            }
        }
        if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
            last_word.push(c);
        } else if !c.is_whitespace() {
            last_word.clear();
        }
        if !c.is_whitespace() {
            prev_significant = Some(c);
        }
        pos += 1;
    }

    if roots.len() > 1 {
        vec![Node::Fragment(roots)]
    } else {
        roots
    }
}

fn is_jsx_start(chars: &[char], pos: usize) -> bool {
    match chars.get(pos + 1) {
        Some('>') => true, // fragment <>
        Some(c) => c.is_ascii_alphabetic(),
        None => false,
    }
}

fn in_expression_position(prev: Option<char>, last_word: &str) -> bool {
    if last_word == "return" {
        return true;
    }
    match prev {
        None => true,
        Some(c) => matches!(c, '(' | '=' | '?' | ':' | ',' | '[' | '{' | '&' | '|' | '!' | ';' | '>'),
    }
}

fn skip_quoted(chars: &[char], mut pos: usize, quote: char) -> usize {
    pos += 1;
    while pos < chars.len() {
        match chars[pos] {
            '\\' => pos += 2,
            c if c == quote => return pos + 1,
            '\n' => return pos, // unterminated string; resync at newline
            _ => pos += 1,
        }
    }
    pos
}

fn skip_template(chars: &[char], mut pos: usize) -> usize {
    pos += 1;
    while pos < chars.len() {
        match chars[pos] {
            '\\' => pos += 2,
            '`' => return pos + 1,
            '$' if chars.get(pos + 1) == Some(&'{') => {
                pos += 2;
                let mut depth = 1usize;
                while pos < chars.len() && depth > 0 {
                    match chars[pos] {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        '\'' | '"' => {
                            pos = skip_quoted(chars, pos, chars[pos]);
                            continue;
                        }
                        '`' => {
                            pos = skip_template(chars, pos);
                            continue;
                        }
                        _ => {}
                    }
                    pos += 1;
                }
            }
            _ => pos += 1,
        }
    }
    pos
}

fn skip_block_comment(chars: &[char], mut pos: usize) -> usize {
    pos += 2;
    while pos + 1 < chars.len() {
        if chars[pos] == '*' && chars[pos + 1] == '/' {
            return pos + 2;
        }
        pos += 1;
    }
    chars.len()
}

struct JsxParser<'a> {
    chars: &'a [char],
    pos: usize,
    depth: usize,
}

impl<'a> JsxParser<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn starts_with(&self, s: &str) -> bool {
        let mut idx = self.pos;
        for ch in s.chars() {
            match self.chars.get(idx) {
                Some(&c) if c == ch => idx += 1,
                _ => return false,
            }
        }
        true
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|c| c.is_whitespace()) {
            self.pos += 1;
        }
    }

    fn read_tag_name(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                out.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        out
    }

    fn read_attr_name(&mut self) -> String {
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

    /// Capture a balanced `{...}` expression; returns the inner text.
    fn capture_expr(&mut self) -> Option<String> {
        if self.peek() != Some('{') {
            return None;
        }
        self.pos += 1;
        let start = self.pos;
        let mut depth = 1usize;
        while self.pos < self.chars.len() {
            match self.chars[self.pos] {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        let inner: String = self.chars[start..self.pos].iter().collect();
                        self.pos += 1;
                        return Some(inner);
                    }
                }
                '\'' | '"' => {
                    self.pos = skip_quoted(self.chars, self.pos, self.chars[self.pos]);
                    continue;
                }
                '`' => {
                    self.pos = skip_template(self.chars, self.pos);
                    continue;
                }
                '/' if self.chars.get(self.pos + 1) == Some(&'/') => {
                    while self.pos < self.chars.len() && self.chars[self.pos] != '\n' {
                        self.pos += 1;
                    }
                    continue;
                }
                '/' if self.chars.get(self.pos + 1) == Some(&'*') => {
                    self.pos = skip_block_comment(self.chars, self.pos);
                    continue;
                }
                _ => {}
            }
            self.pos += 1;
        }
        None
    }

    fn parse_element(&mut self) -> Option<Node> {
        if self.peek() != Some('<') || self.depth >= MAX_JSX_DEPTH {
            return None;
        }
        self.pos += 1;

        // Fragment <>
        if self.peek() == Some('>') {
            self.pos += 1;
            self.depth += 1;
            let children = self.parse_children()?;
            self.depth -= 1;
            if !self.starts_with("</>") {
                return None;
            }
            self.pos += 3;
            return Some(Node::Fragment(children));
        }

        let tag = self.read_tag_name();
        if tag.is_empty() || !tag.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            return None;
        }

        let mut attrs: Vec<(String, Option<String>)> = Vec::new();
        let mut self_closing = false;
        loop {
            self.skip_ws();
            if self.starts_with("/*") {
                self.pos = skip_block_comment(self.chars, self.pos);
                continue;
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
            if self.peek() == Some('{') {
                // Spread attribute {...props}
                let expr = self.capture_expr()?;
                let trimmed = expr.trim();
                if let Some(rest) = trimmed.strip_prefix("...") {
                    attrs.push((
                        "data-rustport-spread".to_string(),
                        Some(placeholder(rest)),
                    ));
                }
                continue;
            }
            let raw_name = self.read_attr_name();
            if raw_name.is_empty() {
                return None;
            }
            self.skip_ws();
            let value = if self.peek() == Some('=') {
                self.pos += 1;
                self.skip_ws();
                match self.peek() {
                    Some(q @ ('"' | '\'')) => {
                        self.pos += 1;
                        let start = self.pos;
                        while self.peek().is_some_and(|c| c != q) {
                            self.pos += 1;
                        }
                        let raw: String = self.chars[start..self.pos].iter().collect();
                        if self.peek() == Some(q) {
                            self.pos += 1;
                        }
                        Some(decode_entities(&raw))
                    }
                    Some('{') => {
                        let expr = self.capture_expr()?;
                        Some(attr_expr_value(&expr))
                    }
                    _ => return None,
                }
            } else {
                None
            };
            attrs.push((map_attr_name(&raw_name), value));
        }

        let is_component = tag.chars().next().is_some_and(|c| c.is_ascii_uppercase());
        let lower = tag.to_ascii_lowercase();
        if self_closing || (!is_component && is_void_tag(&lower)) {
            return Some(Node::Element {
                tag,
                attrs,
                children: Vec::new(),
                self_closing: true,
            });
        }

        self.depth += 1;
        let children = self.parse_children()?;
        self.depth -= 1;

        // Require the matching closing tag; unbalanced markup is not JSX
        // (this also rejects generics and type casts like <string>value).
        if !self.starts_with("</") {
            return None;
        }
        self.pos += 2;
        let close_name = self.read_tag_name();
        self.skip_ws();
        if close_name != tag || self.peek() != Some('>') {
            return None;
        }
        self.pos += 1;

        Some(Node::Element {
            tag,
            attrs,
            children,
            self_closing: false,
        })
    }

    fn parse_children(&mut self) -> Option<Vec<Node>> {
        let mut nodes = Vec::new();
        loop {
            if self.pos >= self.chars.len() {
                return None; // EOF before closing tag: unbalanced
            }
            if self.starts_with("</") {
                return Some(nodes);
            }
            match self.peek() {
                Some('{') => {
                    let expr = self.capture_expr()?;
                    if let Some(node) = expr_child_node(&expr) {
                        nodes.push(node);
                    }
                }
                Some('<') if is_jsx_start(self.chars, self.pos) => {
                    let child = self.parse_element()?;
                    nodes.push(child);
                }
                _ => {
                    let start = self.pos;
                    while self.pos < self.chars.len()
                        && self.chars[self.pos] != '{'
                        && !(self.chars[self.pos] == '<'
                            && (is_jsx_start(self.chars, self.pos)
                                || self.starts_with("</")))
                    {
                        self.pos += 1;
                    }
                    if self.pos == start {
                        self.pos += 1; // stray '<' treated as text progress guard
                    }
                    let raw: String = self.chars[start..self.pos].iter().collect();
                    let text = decode_entities(&raw);
                    if !text.trim().is_empty() {
                        nodes.push(Node::Text(text));
                    }
                }
            }
        }
    }
}

fn map_attr_name(name: &str) -> String {
    match name {
        "className" => "class".to_string(),
        "htmlFor" => "for".to_string(),
        "tabIndex" => "tabindex".to_string(),
        "readOnly" => "readonly".to_string(),
        "maxLength" => "maxlength".to_string(),
        "minLength" => "minlength".to_string(),
        "colSpan" => "colspan".to_string(),
        "rowSpan" => "rowspan".to_string(),
        "crossOrigin" => "crossorigin".to_string(),
        "autoFocus" => "autofocus".to_string(),
        "autoComplete" => "autocomplete".to_string(),
        "encType" => "enctype".to_string(),
        "srcSet" => "srcset".to_string(),
        "dateTime" => "datetime".to_string(),
        other => other.to_string(),
    }
}

/// Collapse whitespace and truncate an expression for placeholder display.
fn collapse_expr(expr: &str) -> String {
    let collapsed = expr.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > MAX_PLACEHOLDER_CHARS {
        let truncated: String = collapsed.chars().take(MAX_PLACEHOLDER_CHARS).collect();
        format!("{truncated}...")
    } else {
        collapsed
    }
}

fn placeholder(expr: &str) -> String {
    format!("{{rustport: {}}}", collapse_expr(expr))
}

/// If `expr` is a plain string/template literal, return its text.
fn string_literal(expr: &str) -> Option<String> {
    let trimmed = expr.trim();
    let mut chars = trimmed.chars();
    let quote = chars.next()?;
    if !matches!(quote, '"' | '\'' | '`') || !trimmed.ends_with(quote) || trimmed.len() < 2 {
        return None;
    }
    let inner = &trimmed[quote.len_utf8()..trimmed.len() - quote.len_utf8()];
    if quote == '`' && inner.contains("${") {
        return None;
    }
    if inner.contains(quote) {
        return None;
    }
    Some(decode_entities(inner))
}

fn attr_expr_value(expr: &str) -> String {
    if let Some(literal) = string_literal(expr) {
        return literal;
    }
    let trimmed = expr.trim();
    if matches!(trimmed, "true" | "false" | "null" | "undefined")
        || trimmed.parse::<f64>().is_ok()
    {
        return trimmed.to_string();
    }
    placeholder(expr)
}

fn expr_child_node(expr: &str) -> Option<Node> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return None;
    }
    // {/* comment */} containers are dropped.
    if trimmed.starts_with("/*") && trimmed.ends_with("*/") {
        return None;
    }
    if let Some(literal) = string_literal(expr) {
        if literal.trim().is_empty() {
            return None;
        }
        return Some(Node::Text(literal));
    }
    if trimmed.parse::<f64>().is_ok() {
        return Some(Node::Text(trimmed.to_string()));
    }
    Some(Node::Comment(format!(
        "rustport-expr: {}",
        collapse_expr(expr)
    )))
}

fn decode_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let tail = &rest[idx..];
        let end = tail.find(';').filter(|&e| e <= 10);
        let decoded = end.and_then(|e| {
            let entity = &tail[1..e];
            let ch = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{00a0}'),
                _ => entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| {
                        entity
                            .strip_prefix('#')
                            .and_then(|dec| dec.parse::<u32>().ok())
                    })
                    .and_then(char::from_u32),
            };
            ch.map(|c| (c, e + 1))
        });
        match decoded {
            Some((ch, consumed)) => {
                out.push(ch);
                rest = &tail[consumed..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_returned_jsx_and_maps_react_attrs() {
        let src = r#"
            export function App() {
                const count = 1;
                return (
                    <div className="card" id="main">
                        <label htmlFor="email">Email</label>
                        <input id="email" type="text" required />
                        <p>{count} items</p>
                    </div>
                );
            }
        "#;
        let out = convert_jsx(src, HtmlTarget::DioxusRsx, "App");
        assert!(out.contains("class: \"card\""), "{out}");
        assert!(out.contains("r#for: \"email\""), "{out}");
        assert!(out.contains("required: true"), "{out}");
        assert!(out.contains("// rustport-expr: count"), "{out}");
        assert!(out.contains("\"items\""), "{out}");
    }

    #[test]
    fn handles_fragments_self_closing_and_components() {
        let src = "const el = (<><Header title=\"Hi\" /><br /><Footer /></>);";
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "Page");
        assert!(leptos.contains("<>"), "{leptos}");
        assert!(leptos.contains("<Header title=\"Hi\"></Header>"), "{leptos}");
        assert!(leptos.contains("<br />"), "{leptos}");
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "Page");
        assert!(dioxus.contains("Header {"), "{dioxus}");
    }

    #[test]
    fn expression_attrs_and_spread_become_placeholders() {
        let src = "export const A = () => <button onClick={() => go()} {...props} style={{ color: 'red' }}>Go</button>;";
        let out = convert_jsx(src, HtmlTarget::LeptosView, "A");
        assert!(out.contains("data-rustport-spread=\"{rustport: props}\""), "{out}");
        assert!(out.contains("rustport:"), "{out}");
        assert!(out.contains("onClick=\"{rustport:"), "{out}");
    }

    #[test]
    fn drops_jsx_comments_and_keeps_string_children() {
        let src = "const A = () => (<div>{/* hidden */}{'hello'} {42}</div>);";
        let out = convert_jsx(src, HtmlTarget::YewHtml, "A");
        assert!(!out.contains("hidden"), "{out}");
        assert!(out.contains("{ \"hello\" }"), "{out}");
        assert!(out.contains("{ \"42\" }"), "{out}");
    }

    #[test]
    fn ignores_generics_comparisons_and_strings() {
        let src = r#"
            const [v, setV] = useState<string>("");
            const s = "<div>not jsx</div>";
            if (a < b) { run(); }
            export const A = () => <p>real</p>;
        "#;
        let roots = extract_jsx_roots(src);
        assert_eq!(roots.len(), 1);
        let out = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(out.contains("\"real\""), "{out}");
        assert!(!out.contains("not jsx"), "{out}");
    }

    #[test]
    fn no_jsx_produces_manual_port_note() {
        let out = convert_jsx("export const x = 1;", HtmlTarget::DioxusRsx, "Empty");
        assert!(out.contains("no JSX found"), "{out}");
    }

    #[test]
    fn nested_map_expression_is_placeholder_not_code() {
        let src = "const A = () => (<ul>{items.map(i => <li key={i.id}>{i.name}</li>)}</ul>);";
        let out = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(out.contains("// rustport-expr: items.map"), "{out}");
        assert!(!out.contains("li {"), "{out}");
    }

    #[test]
    fn pascal_case_components_matching_void_tags_keep_children() {
        let src = r#"
            export const Nav = () => (
                <nav>
                    <Link href="/about">About</Link>
                    <Meta>Info</Meta>
                </nav>
            );
        "#;
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "Nav");
        assert!(dioxus.contains("Link {"), "{dioxus}");
        assert!(dioxus.contains("\"About\""), "{dioxus}");
        assert!(dioxus.contains("Meta {"), "{dioxus}");
        assert!(dioxus.contains("\"Info\""), "{dioxus}");

        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "Nav");
        assert!(leptos.contains("<Link href=\"/about\">"), "{leptos}");
        assert!(leptos.contains("</Link>"), "{leptos}");
    }

    #[test]
    fn backtick_concatenation_is_placeholder_not_literal() {
        let src = "const A = () => <div>{`a` + `b`}</div>;";
        let out = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(out.contains("// rustport-expr: `a` + `b`"), "{out}");
    }
}
