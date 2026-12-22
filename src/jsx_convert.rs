//! JSX/TSX extraction and conversion to Rust UI macros (Dioxus RSX, Leptos view!, Yew html!).
//!
//! This is a deterministic, std-only markup extractor, not a JavaScript parser.
//! It finds JSX returned from components or assigned to variables, builds the
//! shared [`Node`] tree, and renders through `html_convert`. JavaScript
//! expressions are never evaluated. Common patterns are mapped semantically
//! (`useState`, event handlers, `.map` lists, `&&`/ternary conditionals,
//! identifier children); anything else becomes a clearly-marked placeholder
//! so a human or agent ports the logic separately.

use crate::frameworks::HtmlTarget;
use crate::html_convert;
use crate::html_parser::{is_void_tag, Node};

const MAX_JSX_DEPTH: usize = 128;
const MAX_PLACEHOLDER_CHARS: usize = 80;

/// Convert JSX/TSX source into a Rust component for `target`.
pub fn convert_jsx(source: &str, target: HtmlTarget, component_name: &str) -> String {
    let roots = extract_jsx_roots(source);
    let prelude = extract_use_state_prelude(source, target);
    if roots.is_empty() {
        let note = vec![Node::Comment(
            "no JSX found in source; port this component manually".to_string(),
        )];
        return html_convert::convert_nodes_with_prelude(&note, target, component_name, &prelude);
    }
    html_convert::convert_nodes_with_prelude(&roots, target, component_name, &prelude)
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
                        Some(attr_expr_value_for(&raw_name, &expr))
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
        "autoPlay" => "autoplay".to_string(),
        "playsInline" => "playsinline".to_string(),
        "referrerPolicy" => "referrerpolicy".to_string(),
        "fetchPriority" => "fetchpriority".to_string(),
        "inputMode" => "inputmode".to_string(),
        "enterKeyHint" => "enterkeyhint".to_string(),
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
    collapse_expr_cap(expr, MAX_PLACEHOLDER_CHARS)
}

fn collapse_expr_cap(expr: &str, cap: usize) -> String {
    let collapsed = expr.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > cap {
        let truncated: String = collapsed.chars().take(cap).collect();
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

/// Attribute expression value, with semantic sentinels for `key={...}` and
/// event handlers `onClick={...}` so renderers can emit target syntax.
fn attr_expr_value_for(raw_name: &str, expr: &str) -> String {
    let trimmed = expr.trim();
    if raw_name == "key" {
        return format!("{}{}", html_convert::KEY_SENTINEL, collapse_expr(trimmed));
    }
    let is_handler_name = raw_name.len() > 2
        && raw_name.starts_with("on")
        && raw_name[2..].chars().next().is_some_and(|c| c.is_ascii_uppercase());
    if is_handler_name
        && string_literal(expr).is_none()
        && !matches!(trimmed, "true" | "false" | "null" | "undefined")
    {
        return format!(
            "{}{}",
            html_convert::HANDLER_SENTINEL,
            collapse_expr_cap(trimmed, 160)
        );
    }
    attr_expr_value(expr)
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
    if let Some(node) = map_expr_node(trimmed) {
        return Some(node);
    }
    if let Some(node) = conditional_expr_node(trimmed) {
        return Some(node);
    }
    // Simple identifier/member children render as target expressions;
    // `children` stays a placeholder (it is a prop, not a value).
    if trimmed != "children" && html_convert::rust_member_expr(trimmed).is_some() {
        return Some(Node::Expr(trimmed.to_string()));
    }
    Some(Node::Comment(format!(
        "rustport-expr: {}",
        collapse_expr(expr)
    )))
}

/// Find `needle` at nesting depth 0, skipping strings/templates/comments.
/// Returns the char index of the match start.
fn find_top_level(chars: &[char], needle: &str) -> Option<usize> {
    let needle_chars: Vec<char> = needle.chars().collect();
    let mut pos = 0usize;
    let mut depth = 0isize;
    while pos < chars.len() {
        match chars[pos] {
            '\'' | '"' => {
                pos = skip_quoted(chars, pos, chars[pos]);
                continue;
            }
            '`' => {
                pos = skip_template(chars, pos);
                continue;
            }
            '/' if chars.get(pos + 1) == Some(&'/') => {
                while pos < chars.len() && chars[pos] != '\n' {
                    pos += 1;
                }
                continue;
            }
            '/' if chars.get(pos + 1) == Some(&'*') => {
                pos = skip_block_comment(chars, pos);
                continue;
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 && chars[pos..].starts_with(&needle_chars) {
            // `?.` and `??` are not ternary markers.
            if needle == "?"
                && matches!(chars.get(pos + 1), Some('.') | Some('?'))
            {
                pos += 1;
                continue;
            }
            return Some(pos);
        }
        pos += 1;
    }
    None
}

fn slice_str(chars: &[char], start: usize, end: usize) -> String {
    chars[start..end].iter().collect()
}

/// Strip one pair of parentheses wrapping the whole expression.
fn strip_outer_parens(text: &str) -> &str {
    let trimmed = text.trim();
    if !trimmed.starts_with('(') || !trimmed.ends_with(')') {
        return trimmed;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut depth = 0isize;
    let mut pos = 0usize;
    while pos < chars.len() {
        match chars[pos] {
            '\'' | '"' => {
                pos = skip_quoted(&chars, pos, chars[pos]);
                continue;
            }
            '`' => {
                pos = skip_template(&chars, pos);
                continue;
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 && pos != chars.len() - 1 {
                    return trimmed;
                }
            }
            _ => {}
        }
        pos += 1;
    }
    if depth == 0 {
        trimmed[1..trimmed.len() - 1].trim()
    } else {
        trimmed
    }
}

/// Parse a JSX fragment (element, fragment, string literal, or null/false)
/// from an expression branch. None when it is anything else.
fn parse_jsx_fragment(text: &str) -> Option<Vec<Node>> {
    let trimmed = strip_outer_parens(text);
    match trimmed {
        "null" | "false" | "undefined" | "" => return Some(Vec::new()),
        _ => {}
    }
    if let Some(literal) = string_literal(trimmed) {
        return Some(vec![Node::Text(literal)]);
    }
    if !trimmed.starts_with('<') {
        return None;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut parser = JsxParser {
        chars: &chars,
        pos: 0,
        depth: 0,
    };
    let node = parser.parse_element()?;
    let rest: String = chars[parser.pos..].iter().collect();
    if !rest.trim().is_empty() {
        return None;
    }
    Some(vec![node])
}

/// `{items.map((item, i) => <li key={item.id}>{item.name}</li>)}`
fn map_expr_node(expr: &str) -> Option<Node> {
    let chars: Vec<char> = expr.chars().collect();
    let map_idx = find_top_level(&chars, ".map(")?;
    let collection = slice_str(&chars, 0, map_idx);
    let collection = collection.trim();
    // Only simple collections map semantically; chained calls stay placeholders.
    html_convert::rust_member_expr(collection)?;
    let inner_start = map_idx + ".map(".len();
    // The map call must close at the very end of the expression.
    let inner = slice_str(&chars, inner_start, chars.len());
    let inner = inner.trim().strip_suffix(')')?;
    let inner_chars: Vec<char> = inner.chars().collect();
    let arrow_idx = find_top_level(&inner_chars, "=>")?;
    let params = slice_str(&inner_chars, 0, arrow_idx);
    let body = slice_str(&inner_chars, arrow_idx + 2, inner_chars.len());
    let params = strip_outer_parens(params.trim());
    let mut param_parts = params.split(',').map(|p| {
        // Drop TS type annotations: `item: Item` -> `item`.
        p.split(':').next().unwrap_or("").trim().to_string()
    });
    let item = param_parts.next()?;
    let index = param_parts.next().filter(|s| !s.is_empty());
    if param_parts.next().is_some() {
        return None;
    }
    let valid_ident = |s: &str| {
        !s.is_empty()
            && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
    };
    if !valid_ident(&item) || index.as_deref().is_some_and(|i| !valid_ident(i)) {
        return None;
    }
    let body_trimmed = body.trim();
    let body_nodes = if body_trimmed.starts_with('{') {
        // Block body: only a single `return <...>;` maps semantically.
        let block = body_trimmed.strip_prefix('{')?.strip_suffix('}')?;
        let ret = block.trim().strip_prefix("return")?;
        if !ret.starts_with(|c: char| c.is_whitespace() || c == '(') {
            return None;
        }
        parse_jsx_fragment(ret.trim().trim_end_matches(';'))?
    } else {
        parse_jsx_fragment(body_trimmed)?
    };
    if body_nodes.is_empty() {
        return None;
    }
    // Key comes from the root element's key attribute, when present.
    let mut key = None;
    if let Some(Node::Element { attrs, .. }) = body_nodes.first() {
        for (name, value) in attrs {
            if name == "key" {
                if let Some(val) = value {
                    key = val
                        .strip_prefix(html_convert::KEY_SENTINEL)
                        .map(|s| s.to_string())
                        .or_else(|| Some(val.clone()));
                }
            }
        }
    }
    Some(Node::List {
        collection: collection.to_string(),
        item,
        index,
        key,
        body: body_nodes,
    })
}

/// `{cond && <X/>}` and `{cond ? <X/> : <Y/>}`.
fn conditional_expr_node(expr: &str) -> Option<Node> {
    let chars: Vec<char> = expr.chars().collect();
    // Chained conditions (`a && b && <X/>`): split at the last top-level
    // `&&` whose right side parses as JSX.
    let mut search_from = 0usize;
    let mut and_positions = Vec::new();
    while let Some(rel) = find_top_level(&chars[search_from..], "&&") {
        and_positions.push(search_from + rel);
        search_from += rel + 2;
    }
    for idx in and_positions.iter().rev() {
        let cond = slice_str(&chars, 0, *idx);
        let branch = slice_str(&chars, idx + 2, chars.len());
        if let Some(then) = parse_jsx_fragment(&branch) {
            if !then.is_empty() {
                return Some(Node::Conditional {
                    cond: cond.trim().to_string(),
                    then,
                    else_: Vec::new(),
                });
            }
        }
    }
    let q_idx = find_top_level(&chars, "?")?;
    // Find the matching ':' accounting for nested ternaries.
    let mut depth = 0isize;
    let mut nested_q = 0isize;
    let mut pos = q_idx + 1;
    let mut colon_idx = None;
    while pos < chars.len() {
        match chars[pos] {
            '\'' | '"' => {
                pos = skip_quoted(&chars, pos, chars[pos]);
                continue;
            }
            '`' => {
                pos = skip_template(&chars, pos);
                continue;
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '?' if depth == 0
                && !matches!(chars.get(pos + 1), Some('.') | Some('?')) =>
            {
                nested_q += 1;
            }
            ':' if depth == 0 => {
                if nested_q == 0 {
                    colon_idx = Some(pos);
                    break;
                }
                nested_q -= 1;
            }
            _ => {}
        }
        pos += 1;
    }
    let colon_idx = colon_idx?;
    let cond = slice_str(&chars, 0, q_idx);
    let then_text = slice_str(&chars, q_idx + 1, colon_idx);
    let else_text = slice_str(&chars, colon_idx + 1, chars.len());
    let then = parse_jsx_fragment(&then_text)?;
    let else_ = parse_jsx_fragment(&else_text)?;
    if then.is_empty() && else_.is_empty() {
        return None;
    }
    Some(Node::Conditional {
        cond: cond.trim().to_string(),
        then,
        else_,
    })
}

/// Extract `const [x, setX] = useState(init)` declarations and render them
/// as target state declarations. Simple inits carry over verbatim; complex
/// inits become a TODO comment plus a unit placeholder.
fn extract_use_state_prelude(source: &str, target: HtmlTarget) -> Vec<String> {
    let chars: Vec<char> = source.chars().collect();
    let mut lines: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut pos = 0usize;
    while pos < chars.len() && seen.len() < 64 {
        match chars[pos] {
            '\'' | '"' => {
                pos = skip_quoted(&chars, pos, chars[pos]);
                continue;
            }
            '`' => {
                pos = skip_template(&chars, pos);
                continue;
            }
            '/' if chars.get(pos + 1) == Some(&'/') => {
                while pos < chars.len() && chars[pos] != '\n' {
                    pos += 1;
                }
                continue;
            }
            '/' if chars.get(pos + 1) == Some(&'*') => {
                pos = skip_block_comment(&chars, pos);
                continue;
            }
            _ => {}
        }
        if !chars[pos..].starts_with(&['u', 's', 'e', 'S', 't', 'a', 't', 'e']) {
            pos += 1;
            continue;
        }
        // Word boundaries on both sides.
        let before_ok = pos == 0
            || !(chars[pos - 1].is_ascii_alphanumeric() || chars[pos - 1] == '_');
        let after = pos + "useState".len();
        let after_ok = chars
            .get(after)
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || *c == '_'));
        if !before_ok || !after_ok {
            pos += 1;
            continue;
        }
        // Destructure pattern before: `const [x, setX] =` (allow React. prefix).
        let Some((var, setter)) = destructure_before(&chars, pos) else {
            pos = after;
            continue;
        };
        // Optional generic <T> then '(' init ')'.
        let mut p = after;
        while chars.get(p).is_some_and(|c| c.is_whitespace()) {
            p += 1;
        }
        if chars.get(p) == Some(&'<') {
            let mut depth = 0isize;
            while p < chars.len() {
                match chars[p] {
                    '<' => depth += 1,
                    '>' => {
                        depth -= 1;
                        if depth == 0 {
                            p += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                p += 1;
            }
            while chars.get(p).is_some_and(|c| c.is_whitespace()) {
                p += 1;
            }
        }
        if chars.get(p) != Some(&'(') {
            pos = after;
            continue;
        }
        let Some((init, end)) = capture_balanced(&chars, p, '(', ')') else {
            break;
        };
        pos = end;
        let var_snake = html_convert::to_snake_case(&var);
        if seen.contains(&var_snake) {
            continue;
        }
        seen.push(var_snake.clone());
        let setter_snake = html_convert::to_snake_case(&setter);
        let init_trimmed = init.trim();
        let simple_init = if init_trimmed.is_empty() {
            Some("()".to_string())
        } else if matches!(init_trimmed, "null" | "undefined") {
            Some("None".to_string())
        } else if init_trimmed == "[]" {
            Some("Vec::new()".to_string())
        } else {
            html_convert::rust_literal(init_trimmed)
                .or_else(|| html_convert::rust_member_expr(init_trimmed))
        };
        let init_expr = match &simple_init {
            Some(expr) => expr.clone(),
            None => {
                lines.push(format!(
                    "// TODO port useState initializer for {var_snake}: {}",
                    collapse_expr_cap(init_trimmed, 120)
                ));
                "()".to_string()
            }
        };
        match target {
            HtmlTarget::DioxusRsx => {
                lines.push(format!("let mut {var_snake} = use_signal(|| {init_expr});"));
                lines.push(format!(
                    "// setter {setter_snake}: assign via {var_snake}.set(value)"
                ));
            }
            HtmlTarget::LeptosView => {
                lines.push(format!(
                    "let ({var_snake}, {setter_snake}) = signal({init_expr});"
                ));
            }
            HtmlTarget::YewHtml => {
                lines.push(format!("let {var_snake} = use_state(|| {init_expr});"));
                lines.push(format!(
                    "// setter {setter_snake}: assign via {var_snake}.set(value)"
                ));
            }
            HtmlTarget::None => {}
        }
    }
    lines
}

/// Look backwards from a `useState` occurrence for `[var, setter] =`.
fn destructure_before(chars: &[char], use_state_pos: usize) -> Option<(String, String)> {
    // Allow `React.useState`: step over an optional member prefix.
    let mut end = use_state_pos;
    if end > 0 && chars[end - 1] == '.' {
        end -= 1;
        while end > 0
            && (chars[end - 1].is_ascii_alphanumeric() || chars[end - 1] == '_')
        {
            end -= 1;
        }
    }
    let before: String = chars[..end].iter().collect();
    let before = before.trim_end();
    let before = before.strip_suffix('=')?.trim_end();
    // Reject `==` / `=>` / `<=` etc: char before '=' must not be an operator.
    if before.ends_with(['=', '<', '>', '!']) {
        return None;
    }
    let before = before.strip_suffix(']')?;
    let open = before.rfind('[')?;
    let inner = &before[open + 1..];
    let mut parts = inner.split(',').map(|p| p.trim().to_string());
    let var = parts.next()?;
    let setter = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let valid = |s: &str| {
        !s.is_empty()
            && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
    };
    if valid(&var) && valid(&setter) {
        Some((var, setter))
    } else {
        None
    }
}

/// Capture balanced `open...close` starting at `start`; returns inner text
/// and the index just past the closing delimiter.
fn capture_balanced(
    chars: &[char],
    start: usize,
    open: char,
    close: char,
) -> Option<(String, usize)> {
    if chars.get(start) != Some(&open) {
        return None;
    }
    let mut depth = 0isize;
    let mut pos = start;
    while pos < chars.len() {
        match chars[pos] {
            '\'' | '"' => {
                pos = skip_quoted(chars, pos, chars[pos]);
                continue;
            }
            '`' => {
                pos = skip_template(chars, pos);
                continue;
            }
            '/' if chars.get(pos + 1) == Some(&'/') => {
                while pos < chars.len() && chars[pos] != '\n' {
                    pos += 1;
                }
                continue;
            }
            '/' if chars.get(pos + 1) == Some(&'*') => {
                pos = skip_block_comment(chars, pos);
                continue;
            }
            c if c == open => depth += 1,
            c if c == close => {
                depth -= 1;
                if depth == 0 {
                    return Some((slice_str(chars, start + 1, pos), pos + 1));
                }
            }
            _ => {}
        }
        pos += 1;
    }
    None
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
        assert!(out.contains("\"{count}\""), "{out}");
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
        assert!(out.contains("on:click=move |_|"), "{out}");
        assert!(out.contains("TODO port handler: () => go()"), "{out}");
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
    fn map_expression_becomes_iterator_rendering() {
        let src = "const A = () => (<ul>{items.map(i => <li key={i.id}>{i.name}</li>)}</ul>);";
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(dioxus.contains("for i in items {"), "{dioxus}");
        assert!(dioxus.contains("key: \"{i.id}\""), "{dioxus}");
        assert!(dioxus.contains("\"{i.name}\""), "{dioxus}");
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "A");
        assert!(leptos.contains("<For"), "{leptos}");
        assert!(leptos.contains("each=move || items.clone()"), "{leptos}");
        assert!(leptos.contains("key=|i| i.id.clone()"), "{leptos}");
        let yew = convert_jsx(src, HtmlTarget::YewHtml, "A");
        assert!(yew.contains("{ for items.iter().map(|i| html! {"), "{yew}");
        assert!(yew.contains("key={i.id.clone()}"), "{yew}");
    }

    #[test]
    fn use_state_maps_per_target() {
        let src = "export function Counter() { const [count, setCount] = useState(0); const [name, setName] = useState('hi'); return <p>{count}</p>; }";
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "Counter");
        assert!(dioxus.contains("let mut count = use_signal(|| 0);"), "{dioxus}");
        assert!(dioxus.contains("let mut name = use_signal(|| \"hi\");"), "{dioxus}");
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "Counter");
        assert!(leptos.contains("let (count, set_count) = signal(0);"), "{leptos}");
        let yew = convert_jsx(src, HtmlTarget::YewHtml, "Counter");
        assert!(yew.contains("let count = use_state(|| 0);"), "{yew}");
    }

    #[test]
    fn use_state_complex_init_becomes_todo() {
        let src = "const A = () => { const [items, setItems] = useState(() => load()); return <p>x</p>; };";
        let out = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(out.contains("// TODO port useState initializer for items:"), "{out}");
        assert!(out.contains("let mut items = use_signal(|| ());"), "{out}");
    }

    #[test]
    fn handlers_map_per_target_and_props_stay_placeholders() {
        let src = "const A = () => (<div><button onClick={() => go()}>Go</button><Widget onSelect={pick} /></div>);";
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(dioxus.contains("onclick: move |_| { /* TODO port handler: () => go() */ }"), "{dioxus}");
        assert!(dioxus.contains("on_select:"), "{dioxus}");
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "A");
        assert!(leptos.contains("on:click=move |_|"), "{leptos}");
        let yew = convert_jsx(src, HtmlTarget::YewHtml, "A");
        assert!(yew.contains("onclick={Callback::from(move |_|"), "{yew}");
    }

    #[test]
    fn conditionals_map_per_target() {
        let src = "const A = () => (<div>{isOpen && <nav>Menu</nav>}{dark ? <p>Dark</p> : <p>Light</p>}</div>);";
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(dioxus.contains("if is_open {"), "{dioxus}");
        assert!(dioxus.contains("if dark {"), "{dioxus}");
        assert!(dioxus.contains("} else {"), "{dioxus}");
        assert!(dioxus.contains("\"Menu\""), "{dioxus}");
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "A");
        assert!(leptos.contains("<Show when=move || is_open>"), "{leptos}");
        assert!(leptos.contains("fallback=|| view! {"), "{leptos}");
        let yew = convert_jsx(src, HtmlTarget::YewHtml, "A");
        assert!(yew.contains("{ if is_open {"), "{yew}");
        assert!(yew.contains("{ if dark {"), "{yew}");
    }

    #[test]
    fn complex_condition_keeps_structure_with_todo() {
        let src = "const A = () => (<div>{items.length > 0 && ready && <p>Yes</p>}</div>);";
        let out = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(out.contains("// TODO port condition:"), "{out}");
        assert!(out.contains("if true {"), "{out}");
        assert!(out.contains("\"Yes\""), "{out}");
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
