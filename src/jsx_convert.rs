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
        if c == '/' && regex_allowed(prev_significant, &last_word) {
            if let Some(end) = skip_regex(&chars, pos) {
                pos = end;
                prev_significant = Some('/');
                last_word.clear();
                continue;
            }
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
    if matches!(last_word, "return" | "yield" | "await") {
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

/// Conservative regex-vs-division heuristic: a `/` opens a regex literal only
/// where a value cannot precede it (after operators/openers/keywords), never
/// after an identifier, number, string, `)` or `]`. Ambiguous cases such as
/// `a / b / c` stay division; `return /re/` is treated as regex.
fn regex_allowed(prev: Option<char>, last_word: &str) -> bool {
    if matches!(
        last_word,
        "return" | "typeof" | "case" | "in" | "of" | "new" | "delete" | "void" | "yield"
            | "await" | "else" | "do"
    ) {
        return true;
    }
    match prev {
        None => true,
        Some(c) => matches!(
            c,
            // '<' and '>' excluded: `</tag>` inside captured expressions must
            // never be mistaken for a regex start.
            '(' | ',' | '=' | ':' | '[' | '!' | '&' | '|' | '?' | '{' | '}' | ';' | '+' | '-'
                | '*' | '%' | '^' | '~'
        ),
    }
}

/// Skip a regex literal starting at `/`, including character classes and
/// flags. Returns None when no closing `/` exists on the same line.
fn skip_regex(chars: &[char], mut pos: usize) -> Option<usize> {
    pos += 1;
    let mut in_class = false;
    while pos < chars.len() {
        match chars[pos] {
            '\\' => pos += 2,
            '[' => {
                in_class = true;
                pos += 1;
            }
            ']' => {
                in_class = false;
                pos += 1;
            }
            '/' if !in_class => {
                pos += 1;
                while pos < chars.len() && chars[pos].is_ascii_alphabetic() {
                    pos += 1;
                }
                return Some(pos);
            }
            '\n' => return None,
            _ => pos += 1,
        }
    }
    None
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
        let mut prev_significant: Option<char> = Some('{');
        let mut last_word = String::new();
        while self.pos < self.chars.len() {
            let cur = self.chars[self.pos];
            if cur == '/'
                && !matches!(self.chars.get(self.pos + 1), Some('/') | Some('*'))
                && regex_allowed(prev_significant, &last_word)
            {
                if let Some(end) = skip_regex(self.chars, self.pos) {
                    self.pos = end;
                    prev_significant = Some('/');
                    last_word.clear();
                    continue;
                }
            }
            match cur {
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
            if cur.is_ascii_alphanumeric() || cur == '_' || cur == '$' {
                last_word.push(cur);
            } else if !cur.is_whitespace() {
                last_word.clear();
            }
            if !cur.is_whitespace() {
                prev_significant = Some(cur);
            }
            self.pos += 1;
        }
        None
    }

    fn parse_element(&mut self) -> Option<Node> {
        if self.peek() != Some('<') {
            return None;
        }
        if self.depth >= MAX_JSX_DEPTH {
            self.skip_balanced_element();
            return Some(Node::Comment(
                "nesting depth limit reached; subtree truncated for safety".to_string(),
            ));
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
            if self.starts_with("//") {
                while self.peek().is_some_and(|c| c != '\n') {
                    self.pos += 1;
                }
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
            match value {
                // disabled={false} / ={null} / ={undefined}: attribute absent.
                Some(ref v) if v == "\u{1}omit" => {}
                // disabled={true}: plain boolean attribute.
                Some(ref v) if v == "\u{1}bool" => attrs.push((map_attr_name(&raw_name), None)),
                other => attrs.push((map_attr_name(&raw_name), other)),
            }
        }

        let is_component = tag.chars().next().is_some_and(|c| c.is_ascii_uppercase());
        let lower = tag.to_ascii_lowercase();
        if self_closing || (!is_component && is_void_tag(&lower)) {
            if !self_closing {
                // Explicitly closed void tag (<br></br>): consume its own
                // closing tag so the wrapper element is not dropped.
                self.consume_explicit_close(&tag);
            }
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

    /// Consume `</tag>` (allowing whitespace) when it directly follows.
    fn consume_explicit_close(&mut self, tag: &str) {
        if !self.starts_with("</") {
            return;
        }
        let saved = self.pos;
        self.pos += 2;
        self.skip_ws();
        let name = self.read_tag_name();
        self.skip_ws();
        if name == tag && self.peek() == Some('>') {
            self.pos += 1;
        } else {
            self.pos = saved;
        }
    }

    /// Skip one balanced element subtree (depth-cap truncation path).
    fn skip_balanced_element(&mut self) {
        let mut depth = 0usize;
        while self.pos < self.chars.len() {
            if self.starts_with("</") {
                depth = depth.saturating_sub(1);
                while self.peek().is_some_and(|c| c != '>') {
                    self.pos += 1;
                }
                self.pos += 1;
                if depth == 0 {
                    return;
                }
                continue;
            }
            if self.peek() == Some('<') && is_jsx_start(self.chars, self.pos) {
                // Scan to the end of the opening tag, respecting quotes/exprs.
                let mut self_closing = false;
                self.pos += 1;
                while self.pos < self.chars.len() {
                    match self.chars[self.pos] {
                        '"' | '\'' => {
                            self.pos = skip_quoted(self.chars, self.pos, self.chars[self.pos]);
                            continue;
                        }
                        '{' => {
                            let _ = self.capture_expr();
                            continue;
                        }
                        '/' if self.chars.get(self.pos + 1) == Some(&'>') => {
                            self_closing = true;
                            self.pos += 2;
                            break;
                        }
                        '>' => {
                            self.pos += 1;
                            break;
                        }
                        _ => self.pos += 1,
                    }
                }
                if !self_closing {
                    depth += 1;
                } else if depth == 0 {
                    return;
                }
                continue;
            }
            if self.peek() == Some('{') {
                let _ = self.capture_expr();
                continue;
            }
            self.pos += 1;
        }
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
        // SVG camelCase attributes map to their kebab-case SVG names.
        "strokeWidth" => "stroke-width".to_string(),
        "strokeLinecap" => "stroke-linecap".to_string(),
        "strokeLinejoin" => "stroke-linejoin".to_string(),
        "strokeDasharray" => "stroke-dasharray".to_string(),
        "strokeDashoffset" => "stroke-dashoffset".to_string(),
        "strokeMiterlimit" => "stroke-miterlimit".to_string(),
        "strokeOpacity" => "stroke-opacity".to_string(),
        "fillOpacity" => "fill-opacity".to_string(),
        "fillRule" => "fill-rule".to_string(),
        "clipRule" => "clip-rule".to_string(),
        "clipPath" => "clip-path".to_string(),
        "textAnchor" => "text-anchor".to_string(),
        "dominantBaseline" => "dominant-baseline".to_string(),
        "stopColor" => "stop-color".to_string(),
        "stopOpacity" => "stop-opacity".to_string(),
        "floodColor" => "flood-color".to_string(),
        "floodOpacity" => "flood-opacity".to_string(),
        "lightingColor" => "lighting-color".to_string(),
        "markerStart" => "marker-start".to_string(),
        "markerMid" => "marker-mid".to_string(),
        "markerEnd" => "marker-end".to_string(),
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
    match trimmed {
        // Sentinels consumed by the attribute loop in parse_element.
        "false" | "null" | "undefined" => return "\u{1}omit".to_string(),
        "true" => return "\u{1}bool".to_string(),
        _ => {}
    }
    if trimmed.parse::<f64>().is_ok() {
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
    #[test]
    fn explicitly_closed_void_tags_keep_wrapper() {
        for void in ["br", "input", "img", "hr"] {
            let src = format!("const A = () => (<div><{void}></{void}><p>x</p></div>);");
            let out = convert_jsx(&src, HtmlTarget::DioxusRsx, "A");
            assert!(out.contains("div {"), "{void}: {out}");
            assert!(out.contains(&format!("{void} {{")), "{void}: {out}");
            assert!(out.contains("\"x\""), "{void}: {out}");
        }
    }

    #[test]
    fn regex_literals_are_opaque() {
        let src = r#"const re = /"/; const A = () => <p>ok</p>;"#;
        let out = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(out.contains("\"ok\""), "{out}");
        let src2 = "const A = () => (<div>{x.replace(/}/g,'')}<p>y</p></div>);";
        let out2 = convert_jsx(src2, HtmlTarget::DioxusRsx, "A");
        assert!(out2.contains("div {"), "{out2}");
        assert!(out2.contains("\"y\""), "{out2}");
        // Division must not be eaten as regex.
        let src3 = "const q = a / b / c; const A = () => <p>d</p>;";
        assert!(convert_jsx(src3, HtmlTarget::DioxusRsx, "A").contains("\"d\""));
    }

    #[test]
    fn line_comment_yield_await_and_boolean_attrs() {
        let src = "const A = () => (<div // note\n className=\"x\">hi</div>);";
        let out = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(out.contains("class: \"x\""), "{out}");
        let gen = "function* g() { yield <p>y</p>; }";
        assert!(convert_jsx(gen, HtmlTarget::DioxusRsx, "G").contains("\"y\""));
        let aw = "async function f() { const el = await <p>a</p>; }";
        assert!(convert_jsx(aw, HtmlTarget::DioxusRsx, "F").contains("\"a\""));
        let dis = "const A = () => <button disabled={false} hidden={true}>Go</button>;";
        let out = convert_jsx(dis, HtmlTarget::DioxusRsx, "A");
        assert!(!out.contains("disabled"), "{out}");
        assert!(out.contains("hidden: true"), "{out}");
    }

    #[test]
    fn svg_camel_case_attrs_preserved_as_kebab() {
        let src = "const A = () => (<svg viewBox=\"0 0 1 1\"><line strokeWidth={2} strokeLinecap=\"round\" /></svg>);";
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "A");
        assert!(leptos.contains("stroke-width="), "{leptos}");
        assert!(leptos.contains("stroke-linecap=\"round\""), "{leptos}");
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(dioxus.contains("stroke_width:"), "{dioxus}");
    }

    #[test]
    fn depth_cap_surfaces_as_comment_not_silent_truncation() {
        let open = "<div>".repeat(200);
        let close = "</div>".repeat(200);
        let src = format!("const A = () => ({open}deep{close});");
        let out = convert_jsx(&src, HtmlTarget::DioxusRsx, "A");
        assert!(out.contains("nesting depth limit reached"), "{out}");
        assert!(out.contains("div {"), "{out}");
    }

    #[test]
    fn mutated_jsx_never_panics_seeded_lcg() {
        // Deterministic mutations (truncation, byte flips, fragment
        // insertion) of realistic JSX seeds; conversion must always
        // terminate with output, never panic or hang.
        let seeds = [
            "export function App() { const [n, setN] = useState(0); return (<main className=\"board\"><h1>{n}</h1><button onClick={() => setN(n + 1)}>+1</button>{items.map((i) => <li key={i.id}>{i.name}</li>)}</main>); }",
            "const re = /\"/; const A = () => <div title={re.source}>{x.replace(/}/g, '')}<Widget {...props} /></div>;",
            "const A = () => (<><svg viewBox=\"0 0 24 24\"><line strokeWidth={2} /></svg>{cond ? <p>yes</p> : <p>no</p>}</>);",
            "function* g() { yield <p>y</p>; } const B = async () => await <span>{`tpl ${v}`}</span>;",
        ];
        let fragments = [
            "<div>", "</div>", "{", "}", "{{", "}}", "<", ">", "/", "\"",
            "'", "`", "${", "/*", "*/", "//", "<Widget>", "</Widget>",
            "className=", "onClick={() => {}}", "{...spread}", "<br></br>",
            "\u{1f600}", "=>", "?", ":", "(", ")", "[", "]", "=", "\\",
        ];
        let targets = [
            HtmlTarget::DioxusRsx,
            HtmlTarget::LeptosView,
            HtmlTarget::YewHtml,
        ];
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        for case in 0..2400 {
            let seed = seeds[next() % seeds.len()];
            let mut input = seed.to_string();
            match next() % 3 {
                0 => {
                    // Truncate at a char boundary.
                    let cut = next() % (input.len() + 1);
                    while !input.is_char_boundary(cut) && cut > 0 {
                        input.truncate(cut - 1);
                        break;
                    }
                    input.truncate(cut.min(input.len()));
                }
                1 => {
                    // Insert fragments at char boundaries.
                    for _ in 0..(next() % 6 + 1) {
                        let mut pos = next() % (input.len() + 1);
                        while pos > 0 && !input.is_char_boundary(pos) {
                            pos -= 1;
                        }
                        input.insert_str(pos, fragments[next() % fragments.len()]);
                    }
                }
                _ => {
                    // Replace a slice with a fragment.
                    if !input.is_empty() {
                        let mut start = next() % input.len();
                        while start > 0 && !input.is_char_boundary(start) {
                            start -= 1;
                        }
                        let mut end = (start + next() % 24).min(input.len());
                        while end > start && !input.is_char_boundary(end) {
                            end -= 1;
                        }
                        input.replace_range(start..end, fragments[next() % fragments.len()]);
                    }
                }
            }
            let out = convert_jsx(&input, targets[case % targets.len()], "Fuzz");
            assert!(!out.is_empty(), "empty output for case {case}: {input:?}");
        }
    }
}
