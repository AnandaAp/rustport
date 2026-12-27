//! JSX/TSX extraction and conversion to Rust UI macros (Dioxus RSX, Leptos view!, Yew html!).
//!
//! This is a deterministic, std-only markup extractor, not a JavaScript parser.
//! It finds JSX returned from components or assigned to variables, builds the
//! shared [`Node`] tree, and renders through `html_convert`. JavaScript
//! expressions are never evaluated. Common patterns are mapped semantically
//! (`useState`, `useEffect`, `useRef`, event handlers, `.map` lists,
//! `&&`/ternary conditionals, `{children}`, spread props, conditional
//! classes, identifier children); anything else becomes a clearly-marked
//! placeholder so a human or agent ports the logic separately.

use crate::config::ConversionContext;
use crate::frameworks::HtmlTarget;
use crate::html_convert;
use crate::html_parser::{is_void_tag, Node};

const MAX_JSX_DEPTH: usize = crate::safety::MAX_NESTING_DEPTH;
const MAX_PLACEHOLDER_CHARS: usize = 80;

/// Convert JSX/TSX source into a Rust component for `target`.
pub fn convert_jsx(source: &str, target: HtmlTarget, component_name: &str) -> String {
    convert_jsx_with_context(source, target, component_name, None)
}

/// Convert JSX/TSX source into a Rust component with an optional `ConversionContext`.
pub fn convert_jsx_with_context(
    source: &str,
    target: HtmlTarget,
    component_name: &str,
    ctx: Option<&mut ConversionContext<'_>>,
) -> String {
    let roots = extract_jsx_roots(source);
    let props = extract_component_props(source, target);
    let prelude = extract_hook_prelude(source, target);
    if roots.is_empty() {
        let note = vec![Node::Comment(
            "no JSX found in source; port this component manually".to_string(),
        )];
        return html_convert::convert_nodes_with_context(
            &note,
            target,
            component_name,
            &props,
            &prelude,
            ctx,
        );
    }
    html_convert::convert_nodes_with_context(
        &roots,
        target,
        component_name,
        &props,
        &prelude,
        ctx,
    )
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
                // Spread attribute {...props} (or a stray expression
                // container): keep it visible as a TODO, never drop it.
                let expr = self.capture_expr()?;
                let trimmed = expr.trim();
                if let Some(rest) = trimmed.strip_prefix("...") {
                    attrs.push((
                        "data-rustport-spread".to_string(),
                        Some(format!(
                            "{}{}",
                            html_convert::SPREAD_SENTINEL,
                            collapse_expr(rest)
                        )),
                    ));
                } else if !trimmed.is_empty()
                    && !(trimmed.starts_with("/*") && trimmed.ends_with("*/"))
                {
                    attrs.push((
                        "data-rustport-attr-expr".to_string(),
                        Some(format!(
                            "{}{}",
                            html_convert::ATTR_EXPR_SENTINEL,
                            collapse_expr(trimmed)
                        )),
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
                        Some(html_convert::strip_internal_sentinels(&decode_entities(&raw)))
                    }
                    Some('{') => {
                        let expr = self.capture_expr()?;
                        Some(attr_expr_value_for(
                            &raw_name,
                            &expr,
                            tag.chars().next().is_some_and(|c| c.is_ascii_uppercase()),
                        ))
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
    Some(html_convert::strip_internal_sentinels(&decode_entities(inner)))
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

/// Attribute expression value, with semantic sentinels for `key={...}`,
/// `ref={...}`, conditional classes, and event handlers `onClick={...}`
/// so renderers can emit target syntax.
fn attr_expr_value_for(raw_name: &str, expr: &str, is_component: bool) -> String {
    let trimmed = expr.trim();
    if raw_name == "key" {
        return format!("{}{}", html_convert::KEY_SENTINEL, collapse_expr(trimmed));
    }
    if raw_name == "ref" {
        return format!("{}{}", html_convert::REF_SENTINEL, collapse_expr(trimmed));
    }
    if !is_component && matches!(raw_name, "className" | "class") {
        if let Some(payload) = conditional_class_payload(trimmed) {
            return format!("{}{}", html_convert::COND_CLASS_SENTINEL, payload);
        }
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
    if let Some(payload) = template_literal_payload(trimmed) {
        return format!("{}{}", html_convert::TEMPLATE_EXPR_SENTINEL, payload);
    }
    if !is_component
        && is_html_boolean_attr(raw_name)
        && string_literal(expr).is_none()
        && !matches!(trimmed, "true" | "false" | "null" | "undefined")
    {
        return format!(
            "{}{}",
            html_convert::BOOL_EXPR_SENTINEL,
            collapse_expr_cap(trimmed, 160)
        );
    }
    if !is_component && is_html_value_attr(raw_name) {
        if let Some(mapped) = html_convert::rust_member_expr(trimmed) {
            return format!("{}{}", html_convert::VALUE_EXPR_SENTINEL, mapped);
        }
    }
    attr_expr_value(expr)
}

fn is_html_value_attr(raw_name: &str) -> bool {
    matches!(
        raw_name,
        "value"
            | "defaultValue"
            | "href"
            | "src"
            | "alt"
            | "title"
            | "placeholder"
            | "name"
            | "id"
            | "type"
            | "role"
            | "aria-label"
            | "ariaLabel"
            | "target"
            | "rel"
            | "action"
            | "method"
            | "htmlFor"
            | "for"
    )
}

fn is_html_boolean_attr(raw_name: &str) -> bool {
    matches!(
        raw_name,
        "checked"
            | "disabled"
            | "hidden"
            | "selected"
            | "readonly"
            | "readOnly"
            | "required"
            | "open"
            | "multiple"
            | "autofocus"
            | "autoFocus"
            | "autoplay"
            | "autoPlay"
            | "controls"
            | "loop"
            | "muted"
            | "novalidate"
            | "noValidate"
            | "reversed"
            | "allowfullscreen"
            | "allowFullScreen"
    )
}

/// Convert a simple template literal (`` `base ${extra}` ``,
/// `` `item-${item.id}` ``) into a `TEMPLATE_EXPR_SENTINEL` payload when
/// every `${...}` interpolation is a simple identifier or member path.
/// Complex interpolations return None so they remain visible placeholders.
fn template_literal_payload(expr: &str) -> Option<String> {
    let trimmed = expr.trim();
    if trimmed.len() < 5 || !trimmed.starts_with('`') || !trimmed.ends_with('`') {
        return None;
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    if !inner.contains("${") {
        return None;
    }
    let chars: Vec<char> = inner.chars().collect();
    let mut fmt = String::new();
    let mut args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            let next = chars[i + 1];
            match next {
                'n' => fmt.push('\n'),
                't' => fmt.push('\t'),
                'r' => fmt.push('\r'),
                other => {
                    if other == '{' || other == '}' {
                        fmt.push(other);
                    }
                    fmt.push(other);
                }
            }
            i += 2;
            continue;
        }
        if c == '$' && chars.get(i + 1) == Some(&'{') {
            let start = i + 2;
            let mut j = start;
            let mut depth = 1usize;
            while j < chars.len() && depth > 0 {
                match chars[j] {
                    '\'' | '"' => {
                        j = skip_quoted(&chars, j, chars[j]);
                        continue;
                    }
                    '`' => {
                        j = skip_template(&chars, j);
                        continue;
                    }
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                if depth > 0 {
                    j += 1;
                }
            }
            if depth != 0 {
                return None;
            }
            let expr_str = slice_str(&chars, start, j);
            let mapped = html_convert::rust_member_expr(&expr_str)?;
            fmt.push_str("{}");
            args.push(mapped);
            i = j + 1;
            continue;
        }
        if c == '`' {
            return None;
        }
        if (c as u32) < 0x20 && c != '\n' && c != '\t' {
            return None;
        }
        if c == '{' || c == '}' {
            fmt.push(c);
        }
        fmt.push(c);
        i += 1;
    }
    if args.is_empty() || args.len() > 16 {
        return None;
    }
    Some(format!("{fmt}\u{3}{}", args.join("\u{3}")))
}

/// Split `cond ? then : else` at the top level, accounting for nested
/// ternaries. None when the expression is not a ternary.
fn ternary_parts(expr: &str) -> Option<(String, String, String)> {
    let chars: Vec<char> = expr.chars().collect();
    let q_idx = find_top_level(&chars, "?")?;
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
            '?' if depth == 0 && !matches!(chars.get(pos + 1), Some('.') | Some('?')) => {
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
    Some((
        slice_str(&chars, 0, q_idx).trim().to_string(),
        slice_str(&chars, q_idx + 1, colon_idx).trim().to_string(),
        slice_str(&chars, colon_idx + 1, chars.len())
            .trim()
            .to_string(),
    ))
}

/// `cond ? "a" : "b"` / `cond && "a"` class expressions as a sentinel
/// payload (condition, then-class, else-class, original). Branches must be
/// plain string literals; anything else stays a visible placeholder.
fn conditional_class_payload(expr: &str) -> Option<String> {
    let clean = |s: &str| s.chars().filter(|c| (*c as u32) >= 0x20).collect::<String>();
    if let Some((cond, then, else_)) = ternary_parts(strip_outer_parens(expr)) {
        let then_class = string_literal(&then)?;
        let else_class = string_literal(&else_)?;
        return Some(format!(
            "{}\u{3}{}\u{3}{}\u{3}{}",
            clean(&cond),
            clean(&then_class),
            clean(&else_class),
            collapse_expr_cap(expr, 160)
        ));
    }
    // cond && "a": split at the last top-level && whose right side is a
    // string literal (chained conditions keep the whole left side).
    let chars: Vec<char> = expr.chars().collect();
    let mut positions = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel) = find_top_level(&chars[search_from..], "&&") {
        positions.push(search_from + rel);
        search_from += rel + 2;
    }
    for idx in positions.iter().rev() {
        let cond = slice_str(&chars, 0, *idx);
        let branch = slice_str(&chars, idx + 2, chars.len());
        if let Some(class) = string_literal(branch.trim()) {
            return Some(format!(
                "{}\u{3}{}\u{3}\u{3}{}",
                clean(cond.trim()),
                clean(&class),
                collapse_expr_cap(expr, 160)
            ));
        }
    }
    None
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
    // {children} / {props.children} render through the target children
    // prop; the component signature gains a children parameter.
    if matches!(trimmed, "children" | "props.children") {
        return Some(Node::Children);
    }
    // Simple identifier/member children render as target expressions.
    if html_convert::rust_member_expr(trimmed).is_some() {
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
    let start = start.min(chars.len());
    let end = end.min(chars.len());
    if start >= end {
        return String::new();
    }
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

/// All converted hook declarations (`useState`, `useEffect`, `useRef`) in
/// source order, rendered as target prelude lines before the markup macro.
const MAX_EXTRACTED_PROPS: usize = 32;

/// Extract destructured React/TSX component props and simple TypeScript
/// types (`string`, `boolean`, `number`, callbacks, optional `?`) into
/// Rust component signature parameters.
fn extract_component_props(source: &str, target: HtmlTarget) -> Vec<html_convert::ComponentProp> {
    let type_defs = collect_ts_prop_types(source);
    let Some((bindings, inline_type, type_ref)) = find_destructured_component_params(source) else {
        return Vec::new();
    };
    let resolved_fields: Vec<(String, String, bool)> = if let Some(inline) = inline_type {
        parse_ts_object_fields(&inline)
    } else if let Some(ref name) = type_ref {
        type_defs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, fields)| fields.clone())
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let mut props: Vec<html_convert::ComponentProp> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (raw_name, default_expr) in bindings {
        if props.len() >= MAX_EXTRACTED_PROPS {
            break;
        }
        if raw_name == "children" || raw_name.is_empty() {
            continue;
        }
        let cleaned = raw_name.replace('$', "_");
        let snake = html_convert::to_snake_case(&cleaned);
        let rust_name = html_convert::sanitize_rust_ident(&snake, "");
        if rust_name.is_empty() {
            continue;
        }
        if seen.contains(&rust_name) {
            continue;
        }
        seen.push(rust_name.clone());

        let field = resolved_fields.iter().find(|(k, _, _)| k == &raw_name);
        let (base_type, is_opt) = match field {
            Some((_, ts_type, opt)) => map_ts_type_to_rust(ts_type, *opt, target),
            None => match default_expr.as_deref() {
                Some(def) => (infer_rust_type_from_default(def), true),
                None => ("String".to_string(), false),
            },
        };
        let optional = is_opt || default_expr.is_some();
        let rust_type = if optional
            && !base_type.starts_with("Option<")
            && !base_type.starts_with("EventHandler<")
            && !base_type.starts_with("Callback<")
        {
            format!("Option<{base_type}>")
        } else {
            base_type
        };
        props.push(html_convert::ComponentProp {
            name: rust_name,
            rust_type,
            optional,
        });
    }
    props
}

fn infer_rust_type_from_default(default_expr: &str) -> String {
    let trimmed = default_expr.trim();
    if trimmed == "true" || trimmed == "false" {
        return "bool".to_string();
    }
    if trimmed.parse::<f64>().is_ok()
        && trimmed
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
    {
        return "f64".to_string();
    }
    "String".to_string()
}

fn map_ts_type_to_rust(ts_type: &str, optional: bool, target: HtmlTarget) -> (String, bool) {
    let mut t = ts_type.trim().to_string();
    let mut is_opt = optional;
    if t.contains('|') {
        let parts: Vec<&str> = t.split('|').map(|p| p.trim()).collect();
        let mut non_null: Vec<&str> = Vec::new();
        for p in parts {
            if matches!(p, "null" | "undefined") {
                is_opt = true;
            } else if !p.is_empty() {
                non_null.push(p);
            }
        }
        if non_null.len() == 1 {
            t = non_null[0].to_string();
        }
    }
    if t.contains("=>") {
        let cb = match target {
            HtmlTarget::DioxusRsx => "EventHandler<()>".to_string(),
            HtmlTarget::LeptosView | HtmlTarget::YewHtml => "Callback<()>".to_string(),
            HtmlTarget::None => "String".to_string(),
        };
        return (cb, is_opt);
    }
    if matches!(
        t.as_str(),
        "React.ReactNode" | "ReactNode" | "JSX.Element" | "React.JSX.Element"
    ) {
        let node_ty = match target {
            HtmlTarget::DioxusRsx => "Element",
            HtmlTarget::LeptosView => "Children",
            HtmlTarget::YewHtml => "Html",
            HtmlTarget::None => "String",
        };
        return (node_ty.to_string(), is_opt);
    }
    if let Some(elem) = t.strip_suffix("[]") {
        let inner = match elem.trim() {
            "string" => "String",
            "boolean" => "bool",
            "number" => "f64",
            _ => "String",
        };
        return (format!("Vec<{inner}>"), is_opt);
    }
    if let Some(rest) = t.strip_prefix("Array<").and_then(|s| s.strip_suffix('>')) {
        let inner = match rest.trim() {
            "string" => "String",
            "boolean" => "bool",
            "number" => "f64",
            _ => "String",
        };
        return (format!("Vec<{inner}>"), is_opt);
    }
    let mapped = match t.as_str() {
        "string" => "String",
        "boolean" => "bool",
        "number" => "f64",
        _ => "String",
    };
    (mapped.to_string(), is_opt)
}

/// Collect top-level `interface Name { ... }` and `type Name = { ... }` definitions.
type TsField = (String, String, bool);
type TsTypeDef = (String, Vec<TsField>);

fn collect_ts_prop_types(source: &str) -> Vec<TsTypeDef> {
    let chars: Vec<char> = source.chars().collect();
    let mut pos = 0usize;
    let mut defs = Vec::new();
    while pos < chars.len() {
        let c = chars[pos];
        if c == '\'' || c == '"' {
            pos = skip_quoted(&chars, pos, c);
            continue;
        }
        if c == '`' {
            pos = skip_template(&chars, pos);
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
        if matches_keyword_at(&chars, pos, "interface") || matches_keyword_at(&chars, pos, "type") {
            let is_interface = chars[pos] == 'i';
            let mut p = pos + if is_interface { 9 } else { 4 };
            p = skip_ws(&chars, p);
            let (name, next_p) = read_ident(&chars, p);
            p = skip_ws(&chars, next_p);
            if !name.is_empty() {
                if !is_interface {
                    if chars.get(p) == Some(&'=') {
                        p = skip_ws(&chars, p + 1);
                    } else {
                        pos += 1;
                        continue;
                    }
                }
                if chars.get(p) == Some(&'{') {
                    if let Some((body, end_p)) = capture_balanced(&chars, p, '{', '}') {
                        defs.push((name, parse_ts_object_fields(&body)));
                        pos = end_p;
                        continue;
                    }
                }
            }
        }
        pos += 1;
    }
    defs
}

fn parse_ts_object_fields(body: &str) -> Vec<(String, String, bool)> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut depth = 0isize;
    let mut in_quote: Option<char> = None;
    for ch in body.chars() {
        if let Some(q) = in_quote {
            current.push(ch);
            if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                in_quote = Some(ch);
                current.push(ch);
            }
            '(' | '{' | '[' | '<' => {
                depth += 1;
                current.push(ch);
            }
            ')' | '}' | ']' | '>' => {
                depth = (depth - 1).max(0);
                current.push(ch);
            }
            ';' | ',' | '\n' if depth == 0 => {
                if let Some(entry) = parse_ts_field_entry(&current) {
                    fields.push(entry);
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if let Some(entry) = parse_ts_field_entry(&current) {
        fields.push(entry);
    }
    fields
}

fn parse_ts_field_entry(raw: &str) -> Option<(String, String, bool)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("/*") {
        return None;
    }
    let trimmed = trimmed.strip_prefix("readonly ").unwrap_or(trimmed).trim();
    let colon = trimmed.find(':')?;
    let lhs = trimmed[..colon].trim();
    let rhs = trimmed[colon + 1..].trim();
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    let (name, optional) = match lhs.strip_suffix('?') {
        Some(n) => (n.trim(), true),
        None => (lhs, false),
    };
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
    {
        return None;
    }
    Some((name.to_string(), rhs.to_string(), optional))
}

#[allow(clippy::type_complexity)]
fn find_destructured_component_params(
    source: &str,
) -> Option<(Vec<(String, Option<String>)>, Option<String>, Option<String>)> {
    let chars: Vec<char> = source.chars().collect();
    let mut pos = 0usize;
    while pos < chars.len() {
        let c = chars[pos];
        if c == '\'' || c == '"' {
            pos = skip_quoted(&chars, pos, c);
            continue;
        }
        if c == '`' {
            pos = skip_template(&chars, pos);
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
        if matches_keyword_at(&chars, pos, "function") {
            let p = skip_ws(&chars, pos + 8);
            let (name, mut p) = read_ident(&chars, p);
            if name.chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                p = skip_ws(&chars, p);
                if chars.get(p) == Some(&'<') {
                    if let Some((_, after_gen)) = capture_balanced(&chars, p, '<', '>') {
                        p = skip_ws(&chars, after_gen);
                    }
                }
                if chars.get(p) == Some(&'(') {
                    if let Some((params_inner, _)) = capture_balanced(&chars, p, '(', ')') {
                        if let Some(parsed) = parse_destructured_param_list(&params_inner, None) {
                            return Some(parsed);
                        }
                    }
                }
            }
        }
        if matches_keyword_at(&chars, pos, "const") {
            let p = skip_ws(&chars, pos + 5);
            let (name, mut p) = read_ident(&chars, p);
            if name.chars().next().is_some_and(|ch| ch.is_ascii_uppercase()) {
                p = skip_ws(&chars, p);
                let mut fc_type_ref: Option<String> = None;
                if chars.get(p) == Some(&':') {
                    let ann_start = p + 1;
                    while p < chars.len() && chars[p] != '=' && chars[p] != '\n' {
                        p += 1;
                    }
                    let ann = slice_str(&chars, ann_start, p);
                    if let (Some(lt), Some(gt)) = (ann.find('<'), ann.rfind('>')) {
                        if lt < gt {
                            let inner = ann[lt + 1..gt].trim();
                            if !inner.is_empty()
                                && inner
                                    .chars()
                                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
                            {
                                fc_type_ref = Some(inner.to_string());
                            }
                        }
                    }
                }
                if chars.get(p) == Some(&'=') {
                    p = skip_ws(&chars, p + 1);
                    if matches_keyword_at(&chars, p, "async") {
                        p = skip_ws(&chars, p + 5);
                    }
                    if chars.get(p) == Some(&'(') {
                        if let Some((params_inner, after_paren)) =
                            capture_balanced(&chars, p, '(', ')')
                        {
                            let mut check = skip_ws(&chars, after_paren);
                            if chars.get(check) == Some(&':') {
                                while check + 1 < chars.len()
                                    && !(chars[check] == '=' && chars[check + 1] == '>')
                                    && chars[check] != '{'
                                {
                                    check += 1;
                                }
                            }
                            if chars.get(check) == Some(&'=') && chars.get(check + 1) == Some(&'>')
                            {
                                if let Some(parsed) =
                                    parse_destructured_param_list(&params_inner, fc_type_ref)
                                {
                                    return Some(parsed);
                                }
                            }
                        }
                    }
                }
            }
        }
        pos += 1;
    }
    None
}

#[allow(clippy::type_complexity)]
fn parse_destructured_param_list(
    params_inner: &str,
    fallback_type_ref: Option<String>,
) -> Option<(Vec<(String, Option<String>)>, Option<String>, Option<String>)> {
    let chars: Vec<char> = params_inner.chars().collect();
    let p = skip_ws(&chars, 0);
    if chars.get(p) != Some(&'{') {
        return None;
    }
    let (brace_body, after_brace) = capture_balanced(&chars, p, '{', '}')?;
    let bindings = parse_destructured_bindings(&brace_body);
    if bindings.is_empty() {
        return None;
    }
    let rest_pos = skip_ws(&chars, after_brace);
    let mut inline_type: Option<String> = None;
    let mut type_ref: Option<String> = fallback_type_ref;
    if chars.get(rest_pos) == Some(&':') {
        let t_pos = skip_ws(&chars, rest_pos + 1);
        if chars.get(t_pos) == Some(&'{') {
            if let Some((inline_body, _)) = capture_balanced(&chars, t_pos, '{', '}') {
                inline_type = Some(inline_body);
                type_ref = None;
            }
        } else {
            let (ident, _) = read_ident(&chars, t_pos);
            if !ident.is_empty() {
                type_ref = Some(ident);
            }
        }
    }
    Some((bindings, inline_type, type_ref))
}

fn parse_destructured_bindings(body: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    for raw_item in split_top_level_commas(body) {
        let item = raw_item.trim();
        if item.is_empty() || item.starts_with("...") {
            continue;
        }
        let (lhs, default_expr) = match item.find('=') {
            Some(eq) => (item[..eq].trim(), Some(item[eq + 1..].trim().to_string())),
            None => (item, None),
        };
        let prop_name = match lhs.find(':') {
            Some(colon) => lhs[..colon].trim(),
            None => lhs,
        };
        if !prop_name.is_empty()
            && prop_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        {
            out.push((prop_name.to_string(), default_expr));
        }
    }
    out
}

fn matches_keyword_at(chars: &[char], pos: usize, kw: &str) -> bool {
    let kw_chars: Vec<char> = kw.chars().collect();
    if pos + kw_chars.len() > chars.len() {
        return false;
    }
    if pos > 0
        && (chars[pos - 1].is_ascii_alphanumeric()
            || chars[pos - 1] == '_'
            || chars[pos - 1] == '$')
    {
        return false;
    }
    for (i, ch) in kw_chars.iter().enumerate() {
        if chars[pos + i] != *ch {
            return false;
        }
    }
    let after = pos + kw_chars.len();
    !(after < chars.len()
        && (chars[after].is_ascii_alphanumeric() || chars[after] == '_' || chars[after] == '$'))
}

fn skip_ws(chars: &[char], mut pos: usize) -> usize {
    while pos < chars.len() && chars[pos].is_whitespace() {
        pos += 1;
    }
    pos
}

fn read_ident(chars: &[char], pos: usize) -> (String, usize) {
    let mut end = pos;
    while end < chars.len()
        && (chars[end].is_ascii_alphanumeric() || chars[end] == '_' || chars[end] == '$')
    {
        end += 1;
    }
    (slice_str(chars, pos, end), end)
}

fn extract_hook_prelude(source: &str, target: HtmlTarget) -> Vec<String> {
    let mut positioned: Vec<(usize, String)> = Vec::new();
    for (pos, line) in extract_use_state_prelude(source, target) {
        positioned.push((pos, line));
    }
    positioned.extend(extract_use_effect_prelude(source, target));
    positioned.extend(extract_use_ref_prelude(source, target));
    positioned.extend(extract_memo_callback_prelude(source, target, "useMemo"));
    positioned.extend(extract_memo_callback_prelude(source, target, "useCallback"));
    positioned.extend(extract_use_context_prelude(source, target));
    positioned.sort_by_key(|(pos, _)| *pos);
    positioned.into_iter().map(|(_, line)| line).collect()
}

fn extract_memo_callback_prelude(
    source: &str,
    target: HtmlTarget,
    hook_name: &str,
) -> Vec<(usize, String)> {
    let hint = match (hook_name, target) {
        ("useMemo", HtmlTarget::DioxusRsx) => "dioxus use_memo",
        ("useMemo", HtmlTarget::LeptosView) => "leptos Memo::new",
        ("useMemo", HtmlTarget::YewHtml) => "yew use_memo",
        ("useCallback", HtmlTarget::DioxusRsx) => "dioxus use_callback",
        ("useCallback", HtmlTarget::LeptosView) => "leptos Callback::new",
        ("useCallback", HtmlTarget::YewHtml) => "yew use_callback",
        _ => return Vec::new(),
    };
    scan_hook_calls(source, hook_name)
        .into_iter()
        .map(|call| {
            let args = split_top_level_commas(&call.args);
            let deps_tag = match args.get(1).map(|s| s.trim()) {
                Some(d) if !d.is_empty() => collapse_expr_cap(d, 64),
                _ => "no-deps".to_string(),
            };
            let summary = collapse_expr_cap(&call.args, 120);
            (
                call.pos,
                format!("// TODO(rustport): hook {hook_name} [{deps_tag}] ({hint}): {summary}"),
            )
        })
        .collect()
}

fn extract_use_context_prelude(source: &str, target: HtmlTarget) -> Vec<(usize, String)> {
    let hint = match target {
        HtmlTarget::DioxusRsx => "dioxus use_context",
        HtmlTarget::LeptosView => "leptos use_context",
        HtmlTarget::YewHtml => "yew use_context",
        HtmlTarget::None => return Vec::new(),
    };
    scan_hook_calls(source, "useContext")
        .into_iter()
        .map(|call| {
            let ctx = collapse_expr_cap(call.args.trim(), 64);
            let ctx_tag = if ctx.is_empty() { "unknown" } else { &ctx };
            (
                call.pos,
                format!("// TODO(rustport): hook useContext [{ctx_tag}] ({hint})"),
            )
        })
        .collect()
}

fn skip_ws_and_comments(chars: &[char], mut p: usize) -> usize {
    loop {
        p = skip_ws(chars, p);
        if p + 1 < chars.len() && chars[p] == '/' && chars[p + 1] == '/' {
            while p < chars.len() && chars[p] != '\n' {
                p += 1;
            }
            continue;
        }
        if p + 1 < chars.len() && chars[p] == '/' && chars[p + 1] == '*' {
            p = skip_block_comment(chars, p);
            continue;
        }
        break;
    }
    p
}

/// Detect a top-level `return () => ...` / `return x => ...` / `return function ...` cleanup
/// inside a `useEffect` body using bounded brace-depth scanning that skips strings,
/// templates, comments, and regex literals.
fn has_top_level_cleanup_return(body: &str) -> bool {
    let chars: Vec<char> = body.chars().collect();
    let mut pos = 0usize;
    let mut depth = 0usize;
    let mut prev_sig: Option<char> = None;
    let mut last_word = String::new();

    while pos < chars.len() {
        let c = chars[pos];
        if c == '\'' || c == '"' {
            pos = skip_quoted(&chars, pos, c);
            prev_sig = Some(c);
            last_word.clear();
            continue;
        }
        if c == '`' {
            pos = skip_template(&chars, pos);
            prev_sig = Some('`');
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
        if c == '/' && regex_allowed(prev_sig, &last_word) {
            if let Some(end) = skip_regex(&chars, pos) {
                pos = end;
                prev_sig = Some('/');
                last_word.clear();
                continue;
            }
        }
        match c {
            '{' => {
                depth = depth.saturating_add(1);
                prev_sig = Some(c);
                last_word.clear();
                pos += 1;
                continue;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                prev_sig = Some(c);
                last_word.clear();
                pos += 1;
                continue;
            }
            _ => {}
        }
        if depth == 0 && matches_keyword_at(&chars, pos, "return") {
            let mut p = skip_ws_and_comments(&chars, pos + 6);
            if matches_keyword_at(&chars, p, "async") {
                p = skip_ws_and_comments(&chars, p + 5);
            }
            if matches_keyword_at(&chars, p, "function") {
                return true;
            }
            if chars.get(p) == Some(&'(') {
                if let Some((_, after_paren)) = capture_balanced(&chars, p, '(', ')') {
                    let check = skip_ws_and_comments(&chars, after_paren);
                    if chars.get(check) == Some(&'=') && chars.get(check + 1) == Some(&'>') {
                        return true;
                    }
                }
            } else if chars
                .get(p)
                .map(|ch| ch.is_ascii_alphabetic() || *ch == '_' || *ch == '$')
                .unwrap_or(false)
            {
                let mut end = p + 1;
                while end < chars.len()
                    && (chars[end].is_ascii_alphanumeric() || chars[end] == '_' || chars[end] == '$')
                {
                    end += 1;
                }
                let check = skip_ws_and_comments(&chars, end);
                if chars.get(check) == Some(&'=') && chars.get(check + 1) == Some(&'>') {
                    return true;
                }
            }
        }
        if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
            last_word.push(c);
        } else if !c.is_whitespace() {
            last_word.clear();
        }
        if !c.is_whitespace() {
            prev_sig = Some(c);
        }
        pos += 1;
    }
    false
}

/// One `name<generic>(args)` hook call site found outside strings/comments.
struct HookCall {
    pos: usize,
    generic: Option<String>,
    args: String,
}

/// Find every `name(...)` / `React.name<T>(...)` call, skipping strings,
/// templates, and comments. Import lists (`{ useEffect }`) and function
/// declarations (`function useEffect(`) are not calls.
fn scan_hook_calls(source: &str, name: &str) -> Vec<HookCall> {
    let chars: Vec<char> = source.chars().collect();
    let name_chars: Vec<char> = name.chars().collect();
    let mut calls = Vec::new();
    let mut pos = 0usize;
    while pos < chars.len() && calls.len() < 64 {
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
        if !chars[pos..].starts_with(&name_chars) {
            pos += 1;
            continue;
        }
        let before_ok = pos == 0
            || !(chars[pos - 1].is_ascii_alphanumeric() || chars[pos - 1] == '_');
        let after = pos + name_chars.len();
        let after_ok = chars
            .get(after)
            .map_or(true, |c| !(c.is_ascii_alphanumeric() || *c == '_'));
        if !before_ok || !after_ok {
            pos += 1;
            continue;
        }
        // `function useEffect(` declares a hook; it is not a call site.
        let before: String = chars[..pos].iter().collect();
        if before.trim_end().ends_with("function") {
            pos = after;
            continue;
        }
        let mut p = after;
        while chars.get(p).is_some_and(|c| c.is_whitespace()) {
            p += 1;
        }
        let mut generic = None;
        if chars.get(p) == Some(&'<') {
            let start = p;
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
            generic = Some(slice_str(&chars, start + 1, p.saturating_sub(1)));
            while chars.get(p).is_some_and(|c| c.is_whitespace()) {
                p += 1;
            }
        }
        if chars.get(p) != Some(&'(') {
            pos = after;
            continue;
        }
        let Some((args, end)) = capture_balanced(&chars, p, '(', ')') else {
            break;
        };
        calls.push(HookCall {
            pos,
            generic,
            args,
        });
        pos = end;
    }
    calls
}

/// Split call arguments at top-level commas (nesting/string/comment aware).
fn split_top_level_commas(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut parts = Vec::new();
    let mut depth = 0isize;
    let mut start = 0usize;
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
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(slice_str(&chars, start, pos));
                start = pos + 1;
            }
            _ => {}
        }
        pos += 1;
    }
    parts.push(slice_str(&chars, start, chars.len()));
    parts
}

/// Variable assigned from a hook call: `const inputRef = useRef(...)`.
fn assignment_before(source: &str, hook_pos: usize) -> Option<String> {
    let chars: Vec<char> = source.chars().collect();
    let mut end = hook_pos.min(chars.len());
    if end > 0 && chars[end - 1] == '.' {
        end -= 1;
        while end > 0 && (chars[end - 1].is_ascii_alphanumeric() || chars[end - 1] == '_') {
            end -= 1;
        }
    }
    let before: String = chars[..end].iter().collect();
    let before = before.trim_end().strip_suffix('=')?.trim_end();
    if before.ends_with(['=', '<', '>', '!']) {
        return None;
    }
    let ident: String = before
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let first = ident.chars().next()?;
    if first.is_ascii_alphabetic() || first == '_' || first == '$' {
        Some(ident)
    } else {
        None
    }
}

/// Effect callback body text: arrow block/expression, function body, or the
/// callback reference itself. Empty means a trivial no-op effect.
fn effect_body(callback: &str) -> String {
    let trimmed = callback.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if let Some(arrow) = find_top_level(&chars, "=>") {
        let body = slice_str(&chars, arrow + 2, chars.len());
        let body = body.trim();
        if let Some(block) = body.strip_prefix('{').and_then(|b| b.strip_suffix('}')) {
            return block.trim().to_string();
        }
        return body.to_string();
    }
    if trimmed.starts_with("function") {
        if let Some(open) = trimmed.find('{') {
            if let Some(block) = trimmed[open + 1..].strip_suffix('}') {
                return block.trim().to_string();
            }
        }
    }
    trimmed.to_string()
}

/// `useEffect(fn, deps)` -> dioxus `use_effect`, leptos `Effect::new`, yew
/// `use_effect`/`use_effect_with`. A non-trivial body is carried verbatim
/// (collapsed) in a TODO comment; deps are mapped for yew when they are
/// simple identifiers and named in a comment otherwise. Nothing is dropped.
fn extract_use_effect_prelude(source: &str, target: HtmlTarget) -> Vec<(usize, String)> {
    let mut lines = Vec::new();
    for call in scan_hook_calls(source, "useEffect") {
        let args = split_top_level_commas(&call.args);
        let callback = args.first().map(|s| s.trim()).unwrap_or("");
        let deps = args.get(1).map(|s| s.trim().to_string());
        let body = effect_body(callback);
        let todo = if body.trim_matches(';').trim().is_empty() {
            String::new()
        } else {
            format!(
                " /* TODO port useEffect body: {} */ ",
                collapse_expr_cap(&body, 200).replace("*/", "* /")
            )
        };
        let has_cleanup = has_top_level_cleanup_return(&body);
        let is_empty_deps_array = deps
            .as_deref()
            .and_then(|d| d.strip_prefix('[').and_then(|s| s.strip_suffix(']')))
            .map(|inner| inner.trim().is_empty())
            .unwrap_or(false);
        let deps_are_opaque = match deps.as_deref() {
            None => false,
            Some(_) if is_empty_deps_array => false,
            Some(other) => {
                if let Some(inner) = other.strip_prefix('[').and_then(|d| d.strip_suffix(']')) {
                    let parts = split_top_level_commas(inner);
                    let total = parts.iter().filter(|d| !d.trim().is_empty()).count();
                    let valid = parts
                        .iter()
                        .filter_map(|d| html_convert::rust_member_expr(d.trim()))
                        .count();
                    total == 0 || valid != total
                } else {
                    true
                }
            }
        };
        let deps_note = match deps.as_deref() {
            None => Some(
                "// TODO(rustport): hook useEffect [every-render] (omitted dependency array)"
                    .to_string(),
            ),
            Some(_) if is_empty_deps_array => {
                Some("// useEffect deps: [] (run once on mount)".to_string())
            }
            Some(other) if deps_are_opaque => Some(format!(
                "// TODO(rustport): hook useEffect [opaque-deps: {}]",
                collapse_expr_cap(other, 120)
            )),
            Some(other) => Some(format!(
                "// useEffect deps: {}",
                collapse_expr_cap(other, 120)
            )),
        };
        if has_cleanup && target != HtmlTarget::None {
            lines.push((
                call.pos,
                "// TODO(rustport): cleanup detected in useEffect (port teardown manually)"
                    .to_string(),
            ));
        }
        match target {
            HtmlTarget::DioxusRsx => {
                if let Some(note) = &deps_note {
                    lines.push((
                        call.pos,
                        format!("{note} (dioxus tracks signals read inside)"),
                    ));
                }
                lines.push((call.pos, format!("use_effect(move || {{{todo}}});")));
            }
            HtmlTarget::LeptosView => {
                if let Some(note) = &deps_note {
                    lines.push((
                        call.pos,
                        format!("{note} (leptos tracks signals read inside)"),
                    ));
                }
                lines.push((call.pos, format!("Effect::new(move |_| {{{todo}}});")));
            }
            HtmlTarget::YewHtml => match deps.as_deref() {
                None => {
                    if let Some(note) = &deps_note {
                        lines.push((call.pos, note.clone()));
                    }
                    lines.push((call.pos, format!("use_effect(move || {{{todo}}});")));
                }
                Some(_) if is_empty_deps_array => {
                    lines.push((
                        call.pos,
                        format!("use_effect_with((), move |_| {{{todo}}});"),
                    ));
                }
                Some(other) => {
                    let inner = other
                        .strip_prefix('[')
                        .and_then(|d| d.strip_suffix(']'))
                        .unwrap_or("");
                    let idents: Vec<String> = split_top_level_commas(inner)
                        .iter()
                        .filter_map(|d| html_convert::rust_member_expr(d.trim()))
                        .collect();
                    let total = split_top_level_commas(inner)
                        .iter()
                        .filter(|d| !d.trim().is_empty())
                        .count();
                    if !idents.is_empty() && idents.len() == total {
                        let dep_expr = if idents.len() == 1 {
                            format!("{}.clone()", idents[0])
                        } else {
                            format!(
                                "({})",
                                idents
                                    .iter()
                                    .map(|i| format!("{i}.clone()"))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        };
                        lines.push((
                            call.pos,
                            format!("use_effect_with({dep_expr}, move |_| {{{todo}}});"),
                        ));
                    } else {
                        if let Some(note) = &deps_note {
                            lines.push((
                                call.pos,
                                format!("{note} (TODO map deps to use_effect_with argument)"),
                            ));
                        }
                        lines.push((
                            call.pos,
                            format!("use_effect_with((), move |_| {{{todo}}});"),
                        ));
                    }
                }
            },
            HtmlTarget::None => {}
        }
    }
    lines
}

/// `const x = useRef<T>(init)` -> honest typed placeholder per target:
/// dioxus `use_signal` (no DOM ref in rsx), leptos `NodeRef` comment with a
/// typed placeholder, yew `use_node_ref`. The React type and initial value
/// are named in the comment so nothing is dropped silently.
fn extract_use_ref_prelude(source: &str, target: HtmlTarget) -> Vec<(usize, String)> {
    let mut lines = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for call in scan_hook_calls(source, "useRef") {
        let init = call.args.trim();
        let init_note = if init.is_empty() {
            "no initial value".to_string()
        } else {
            format!("initial: {}", collapse_expr_cap(init, 80))
        };
        let type_note = match &call.generic {
            Some(generic) if !generic.trim().is_empty() => {
                format!(", React type: {}", collapse_expr_cap(generic, 80))
            }
            _ => String::new(),
        };
        let Some(var) = assignment_before(source, call.pos) else {
            lines.push((
                call.pos,
                format!("// TODO port useRef without assignment ({init_note}{type_note})"),
            ));
            continue;
        };
        let var_snake = html_convert::to_snake_case(&var);
        if seen.contains(&var_snake) {
            continue;
        }
        seen.push(var_snake.clone());
        match target {
            HtmlTarget::DioxusRsx => lines.push((
                call.pos,
                format!(
                    "let {var_snake} = use_signal(|| None::<()>); // TODO port useRef: dioxus rsx has no DOM ref, wire onmounted/web-sys instead ({init_note}{type_note})"
                ),
            )),
            HtmlTarget::LeptosView => lines.push((
                call.pos,
                format!(
                    "let {var_snake}: Option<()> = None; // TODO port useRef: replace with NodeRef::<leptos::html::AnyElement>::new() and node_ref={var_snake} ({init_note}{type_note})"
                ),
            )),
            HtmlTarget::YewHtml => {
                if matches!(init, "" | "null" | "undefined") {
                    lines.push((
                        call.pos,
                        format!("let {var_snake} = use_node_ref(); // useRef ({init_note}{type_note})"),
                    ));
                } else {
                    lines.push((
                        call.pos,
                        format!(
                            "let {var_snake} = use_node_ref(); // TODO port useRef value ref, use_node_ref is a DOM ref ({init_note}{type_note})"
                        ),
                    ));
                }
            }
            HtmlTarget::None => {}
        }
    }
    lines
}

/// Extract `const [x, setX] = useState(init)` declarations and render them
/// as target state declarations. Simple inits carry over verbatim; complex
/// inits become a TODO comment plus a unit placeholder.
fn extract_use_state_prelude(source: &str, target: HtmlTarget) -> Vec<(usize, String)> {
    let chars: Vec<char> = source.chars().collect();
    let mut lines: Vec<(usize, String)> = Vec::new();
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
            .map_or(true, |c| !(c.is_ascii_alphanumeric() || *c == '_'));
        if !before_ok || !after_ok {
            pos += 1;
            continue;
        }
        let hook_pos = pos;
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
                .or_else(|| html_convert::rust_literal_array(init_trimmed))
                .or_else(|| html_convert::rust_member_expr(init_trimmed))
        };
        let init_expr = match &simple_init {
            Some(expr) => expr.clone(),
            None => {
                lines.push((hook_pos, format!(
                    "// TODO port useState initializer for {var_snake}: {}",
                    collapse_expr_cap(init_trimmed, 120)
                )));
                "()".to_string()
            }
        };
        match target {
            HtmlTarget::DioxusRsx => {
                lines.push((hook_pos, format!("let mut {var_snake} = use_signal(|| {init_expr});")));
                lines.push((hook_pos, format!(
                    "// setter {setter_snake}: assign via {var_snake}.set(value)"
                )));
            }
            HtmlTarget::LeptosView => {
                lines.push((hook_pos, format!(
                    "let ({var_snake}, {setter_snake}) = signal({init_expr});"
                )));
            }
            HtmlTarget::YewHtml => {
                lines.push((hook_pos, format!("let {var_snake} = use_state(|| {init_expr});")));
                lines.push((hook_pos, format!(
                    "// setter {setter_snake}: assign via {var_snake}.set(value)"
                )));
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
        assert!(out.contains("// TODO port spread props: {...props}"), "{out}");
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
    fn use_effect_maps_per_target_with_body_todo() {
        let src = "export function App() { const [count, setCount] = useState(0); useEffect(() => { document.title = String(count); return () => cleanup(); }, [count]); return <p>{count}</p>; }";
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "App");
        assert!(dioxus.contains("use_effect(move || { /* TODO port useEffect body:"), "{dioxus}");
        assert!(dioxus.contains("document.title = String(count)"), "{dioxus}");
        assert!(dioxus.contains("// useEffect deps: [count]"), "{dioxus}");
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "App");
        assert!(leptos.contains("Effect::new(move |_| { /* TODO port useEffect body:"), "{leptos}");
        assert!(leptos.contains("// useEffect deps: [count]"), "{leptos}");
        let yew = convert_jsx(src, HtmlTarget::YewHtml, "App");
        assert!(yew.contains("use_effect_with(count.clone(), move |_| { /* TODO port useEffect body:"), "{yew}");
        // Mount-only and deps-free forms, named callback, trivial body.
        let mount = "const A = () => { React.useEffect(loadData, []); useEffect(() => {}); useEffect(() => { tick(); }); return <p>x</p>; };";
        let yew = convert_jsx(mount, HtmlTarget::YewHtml, "A");
        assert!(yew.contains("use_effect_with((), move |_| { /* TODO port useEffect body: loadData */ });"), "{yew}");
        assert!(yew.contains("use_effect(move || {});"), "{yew}");
        assert!(yew.contains("use_effect(move || { /* TODO port useEffect body: tick(); */ });"), "{yew}");
        let dioxus = convert_jsx(mount, HtmlTarget::DioxusRsx, "A");
        assert!(dioxus.contains("// useEffect deps: [] (run once on mount)"), "{dioxus}");
        // Import lists and strings are not call sites.
        let imports = "import { useEffect, useRef } from 'react'; const s = \"useEffect(() => evil())\"; const A = () => <p>ok</p>;";
        let out = convert_jsx(imports, HtmlTarget::DioxusRsx, "A");
        assert!(!out.contains("use_effect"), "{out}");
        assert!(!out.contains("evil"), "{out}");
    }

    #[test]
    fn use_ref_maps_per_target_with_typed_placeholder() {
        let src = "export function Form() { const inputRef = useRef<HTMLInputElement>(null); return <input ref={inputRef} />; }";
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "Form");
        assert!(dioxus.contains("let input_ref = use_signal(|| None::<()>);"), "{dioxus}");
        assert!(dioxus.contains("TODO port useRef: dioxus rsx has no DOM ref"), "{dioxus}");
        assert!(dioxus.contains("React type: HTMLInputElement"), "{dioxus}");
        assert!(dioxus.contains("// TODO port ref manually (dioxus onmounted/use_signal): inputRef"), "{dioxus}");
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "Form");
        assert!(leptos.contains("let input_ref: Option<()> = None;"), "{leptos}");
        assert!(leptos.contains("NodeRef::<leptos::html::AnyElement>::new()"), "{leptos}");
        assert!(leptos.contains("// TODO port ref manually (leptos node_ref): inputRef"), "{leptos}");
        let yew = convert_jsx(src, HtmlTarget::YewHtml, "Form");
        assert!(yew.contains("let input_ref = use_node_ref();"), "{yew}");
        assert!(yew.contains("ref={input_ref.clone()}"), "{yew}");
        // Value refs keep their initial value visible on every target.
        let value = "const A = () => { const timer = useRef<number | null>(null); const count = useRef(0); return <p>x</p>; };";
        let yew = convert_jsx(value, HtmlTarget::YewHtml, "A");
        assert!(yew.contains("TODO port useRef value ref"), "{yew}");
        assert!(yew.contains("initial: 0"), "{yew}");
    }

    #[test]
    fn children_render_through_target_children_prop() {
        let src = "export function Layout(props) { return <main>{props.children}</main>; }";
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "Layout");
        assert!(dioxus.contains("pub fn Layout(children: Element) -> Element"), "{dioxus}");
        assert!(dioxus.contains("{children}"), "{dioxus}");
        assert!(!dioxus.contains("rustport-expr: children"), "{dioxus}");
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "Layout");
        assert!(leptos.contains("pub fn Layout(children: Children) -> impl IntoView"), "{leptos}");
        assert!(leptos.contains("{children()}"), "{leptos}");
        let yew = convert_jsx(src, HtmlTarget::YewHtml, "Layout");
        assert!(yew.contains("pub struct LayoutProps"), "{yew}");
        assert!(yew.contains("pub children: Html"), "{yew}");
        assert!(yew.contains("pub fn layout(props: &LayoutProps) -> Html"), "{yew}");
        assert!(yew.contains("{ props.children.clone() }"), "{yew}");
        // Bare {children} works too; no children means no signature change.
        let bare = "const Wrap = ({ children }) => <section>{children}</section>;";
        assert!(convert_jsx(bare, HtmlTarget::DioxusRsx, "Wrap")
            .contains("pub fn Wrap(children: Element)"));
        let plain = "const Plain = () => <p>hi</p>;";
        assert!(convert_jsx(plain, HtmlTarget::DioxusRsx, "Plain")
            .contains("pub fn Plain() -> Element"));
        assert!(convert_jsx(plain, HtmlTarget::YewHtml, "Plain")
            .contains("pub fn plain() -> Html"));
    }

    #[test]
    fn spread_props_todo_on_dom_and_component() {
        let src = "const A = () => (<div {...rest}><Widget {...props} title=\"Hi\" /></div>);";
        for target in [
            HtmlTarget::DioxusRsx,
            HtmlTarget::LeptosView,
            HtmlTarget::YewHtml,
        ] {
            let out = convert_jsx(src, target, "A");
            assert!(out.contains("TODO port spread props: {...rest}"), "{target:?}: {out}");
            assert!(out.contains("TODO port spread props: {...props}"), "{target:?}: {out}");
            assert!(!out.contains("data-rustport-spread"), "{target:?}: {out}");
        }
        // Stray attribute expression containers stay visible too.
        let stray = "const A = () => <div {computeAttrs()}>x</div>;";
        let out = convert_jsx(stray, HtmlTarget::DioxusRsx, "A");
        assert!(out.contains("// TODO port attribute expression: {computeAttrs()}"), "{out}");
    }

    #[test]
    fn conditional_class_ternary_maps_per_target() {
        let src = "const A = () => <button className={isActive ? \"btn on\" : \"btn\"}>Go</button>;";
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "A");
        assert!(dioxus.contains("class: if is_active { \"btn on\" } else { \"btn\" },"), "{dioxus}");
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "A");
        assert!(leptos.contains("class=move || if is_active { \"btn on\" } else { \"btn\" }"), "{leptos}");
        let yew = convert_jsx(src, HtmlTarget::YewHtml, "A");
        assert!(yew.contains("class={if is_active { \"btn on\" } else { \"btn\" }}"), "{yew}");
        // && form and comparison condition.
        let and_src = "const A = () => <div className={dark && \"theme-dark\"}>x</div>;";
        assert!(convert_jsx(and_src, HtmlTarget::DioxusRsx, "A")
            .contains("class: if dark { \"theme-dark\" } else { \"\" },"));
        let cmp = "const A = () => <div className={theme === 'dark' ? \"d\" : \"l\"}>x</div>;";
        assert!(convert_jsx(cmp, HtmlTarget::DioxusRsx, "A")
            .contains("class: if theme == \"dark\" { \"d\" } else { \"l\" },"));
        // Complex condition: structure kept as TODO placeholder, never dropped.
        let complex = "const A = () => <div className={items.filter(Boolean).length > 0 ? \"full\" : \"empty\"}>x</div>;";
        for target in [
            HtmlTarget::DioxusRsx,
            HtmlTarget::LeptosView,
            HtmlTarget::YewHtml,
        ] {
            let out = convert_jsx(complex, target, "A");
            assert!(out.contains("TODO port conditional class:"), "{target:?}: {out}");
            assert!(out.contains("items.filter(Boolean).length > 0"), "{target:?}: {out}");
        }
        // Simple template-literal class maps to format!(); complex ones stay placeholders.
        let tpl = "const A = () => <div className={`base ${extra}`}>x</div>;";
        let out = convert_jsx(tpl, HtmlTarget::DioxusRsx, "A");
        assert!(out.contains("class: format!(\"base {}\", extra),"), "{out}");
        let complex_tpl = "const A = () => <div className={`base ${a + b}`}>x</div>;";
        let complex_out = convert_jsx(complex_tpl, HtmlTarget::DioxusRsx, "A");
        assert!(complex_out.contains("rustport:"), "{complex_out}");
    }

    #[test]
    fn extracts_destructured_component_props_per_target() {
        let src = r#"
            interface Props {
                title: string;
                done: boolean;
                priority?: number;
                onToggle: () => void;
            }
            export function TaskCard({ title, done, priority, onToggle }: Props) {
                return <li><input type="checkbox" checked={done} /><span>{title}</span></li>;
            }
        "#;
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "TaskCard");
        assert!(
            dioxus.contains("pub fn TaskCard(title: String, done: bool, priority: Option<f64>, on_toggle: EventHandler<()>) -> Element"),
            "{dioxus}"
        );
        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "TaskCard");
        assert!(
            leptos.contains("pub fn TaskCard(title: String, done: bool, #[prop(optional)] priority: Option<f64>, on_toggle: Callback<()>) -> impl IntoView"),
            "{leptos}"
        );
        let yew = convert_jsx(src, HtmlTarget::YewHtml, "TaskCard");
        assert!(yew.contains("#[derive(Properties, PartialEq)]"), "{yew}");
        assert!(yew.contains("pub struct TaskCardProps"), "{yew}");
        assert!(yew.contains("pub title: String,"), "{yew}");
        assert!(yew.contains("pub done: bool,"), "{yew}");
        assert!(yew.contains("#[prop_or_default]\n    pub priority: Option<f64>,"), "{yew}");
        assert!(yew.contains("pub on_toggle: Callback<()>,"), "{yew}");
        assert!(yew.contains("pub fn task_card(props: &TaskCardProps) -> Html"), "{yew}");

        // Arrow component with inline TS type and default value.
        let arrow = "export const Badge = ({ label = 'new', count }: { label?: string; count: number }) => <span>{label}</span>;";
        let out = convert_jsx(arrow, HtmlTarget::DioxusRsx, "Badge");
        assert!(
            out.contains("pub fn Badge(label: Option<String>, count: f64) -> Element"),
            "{out}"
        );
    }

    #[test]
    fn dynamic_boolean_and_template_attrs_map_per_target() {
        let src = r#"
            const Row = ({ done, isReady, item }: { done: boolean; isReady: boolean; item: string }) => (
                <div id={`row-${item.id}`} className={`item ${item.kind}`}>
                    <input type="checkbox" checked={done} disabled={!isReady} />
                </div>
            );
        "#;
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "Row");
        assert!(dioxus.contains("id: format!(\"row-{}\", item.id),"), "{dioxus}");
        assert!(dioxus.contains("class: format!(\"item {}\", item.kind),"), "{dioxus}");
        assert!(dioxus.contains("checked: done,"), "{dioxus}");
        assert!(dioxus.contains("disabled: !is_ready,"), "{dioxus}");

        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "Row");
        assert!(leptos.contains("id=move || format!(\"row-{}\", item.id)"), "{leptos}");
        assert!(leptos.contains("checked=move || done"), "{leptos}");
        assert!(leptos.contains("disabled=move || !is_ready"), "{leptos}");

        let yew = convert_jsx(src, HtmlTarget::YewHtml, "Row");
        assert!(yew.contains("id={format!(\"row-{}\", item.id)}"), "{yew}");
        assert!(yew.contains("checked={done}"), "{yew}");
        assert!(yew.contains("disabled={!is_ready}"), "{yew}");
    }

    #[test]
    fn dynamic_value_attrs_map_per_target() {
        let src = r#"
            export function ProfileLink({ name, hint, item }: { name: string; hint: string; item: string }) {
                return (
                    <div>
                        <a href={item.url} title={name}>Open</a>
                        <input value={name} placeholder={hint} />
                        <a href={base + path}>Fallback</a>
                    </div>
                );
            }
        "#;
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "ProfileLink");
        assert!(dioxus.contains("href: format!(\"{}\", item.url),"), "{dioxus}");
        assert!(dioxus.contains("title: \"{name}\","), "{dioxus}");
        assert!(dioxus.contains("value: \"{name}\","), "{dioxus}");
        assert!(dioxus.contains("placeholder: \"{hint}\","), "{dioxus}");
        assert!(dioxus.contains("rustport: base + path"), "{dioxus}");

        let leptos = convert_jsx(src, HtmlTarget::LeptosView, "ProfileLink");
        assert!(leptos.contains("href=move || item.url.clone()"), "{leptos}");
        assert!(leptos.contains("value=move || name.clone()"), "{leptos}");

        let yew = convert_jsx(src, HtmlTarget::YewHtml, "ProfileLink");
        assert!(yew.contains("href={item.url.clone()}"), "{yew}");
        assert!(yew.contains("value={name.clone()}"), "{yew}");
    }

    #[test]
    fn extracts_array_and_react_node_props_and_yew_bindings() {
        let src = r#"
            interface PanelProps {
                tags: string[];
                scores: Array<number>;
                active: boolean;
                header: React.ReactNode;
            }
            export const Panel = ({ tags, scores, active, header }: PanelProps) => (
                <section>{header}</section>
            );
        "#;
        let dioxus = convert_jsx(src, HtmlTarget::DioxusRsx, "Panel");
        assert!(
            dioxus.contains("pub fn Panel(tags: Vec<String>, scores: Vec<f64>, active: bool, header: Element) -> Element"),
            "{dioxus}"
        );
        let yew = convert_jsx(src, HtmlTarget::YewHtml, "Panel");
        assert!(yew.contains("pub tags: Vec<String>,"), "{yew}");
        assert!(yew.contains("pub scores: Vec<f64>,"), "{yew}");
        assert!(yew.contains("pub active: bool,"), "{yew}");
        assert!(yew.contains("pub header: Html,"), "{yew}");
        assert!(yew.contains("let tags = props.tags.clone();"), "{yew}");
        assert!(yew.contains("let active = props.active;"), "{yew}");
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
            "export function L({ children }) { const r = useRef<HTMLDivElement>(null); useEffect(() => { r.current?.focus(); }, []); return <div ref={r} {...rest} className={open ? \"on\" : \"off\"}>{children}</div>; }",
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
                    let mut cut = next() % (input.len() + 1);
                    while cut > 0 && !input.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    input.truncate(cut);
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

    #[test]
    fn blocks_sentinel_spoofing_dangerous_urls_and_sanitizes_dollar_props() {
        let src = r#"
interface BadProps {
  $active: boolean;
  $$id: string;
}
export function Card({ $active, $$id }: BadProps) {
  return (
    <div dangerouslySetInnerHTML={{ __html: $$id }}>
      <a href={"\u0002valexpr\u0002panic!()"} className={"\u0002tplexpr\u0002a {}\u0003evil()"}>link</a>
      <a href="javascript:alert(1)">xss</a>
      <input disabled={"\u0001bool"} />
    </div>
  );
}
"#;
        // Also test real raw control bytes in JSX string literals.
        let src_raw = src
            .replace(r"\u0002", "\u{2}")
            .replace(r"\u0003", "\u{3}")
            .replace(r"\u0001", "\u{1}");
        for target in [
            HtmlTarget::DioxusRsx,
            HtmlTarget::LeptosView,
            HtmlTarget::YewHtml,
        ] {
            let out = convert_jsx(&src_raw, target, "Card");
            assert!(!out.contains("$active"), "{out}");
            assert!(!out.contains("$$id"), "{out}");
            assert!(out.contains("active: bool"), "{out}");
            assert!(out.contains("id: String"), "{out}");
            assert!(!out.contains("panic!().clone()"), "{out}");
            assert!(!out.contains("format!(\"a {}\", evil())"), "{out}");
            assert!(!out.contains("javascript:alert(1)"), "{out}");
            assert!(out.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{out}");
            assert!(out.contains("SECURITY: raw HTML sink (dangerouslySetInnerHTML)"), "{out}");
            // "\u{1}bool" string literal must NOT become boolean `disabled: true`
            assert!(!out.contains("disabled: true"), "{out}");
        }
    }

    #[test]
    fn v031_bounded_hooks_deps_cleanup_and_context() {
        let src = r#"
            function Demo() {
                const theme = useContext(ThemeContext);
                const total = useMemo(() => items.length, [items]);
                const onSave = useCallback(() => save(), [save]);
                useEffect(() => {
                    const id = setInterval(tick, 1000);
                    return () => clearInterval(id);
                }, []);
                useEffect(() => {
                    sync();
                });
                useEffect(() => {
                    compute();
                }, [a + b]);
                return <div>{theme}</div>;
            }
        "#;
        let out = convert_jsx(src, HtmlTarget::DioxusRsx, "Demo");
        assert!(out.contains("TODO(rustport): hook useContext [ThemeContext]"), "{out}");
        assert!(out.contains("TODO(rustport): hook useMemo [[items]]"), "{out}");
        assert!(out.contains("TODO(rustport): hook useCallback [[save]]"), "{out}");
        assert!(out.contains("TODO(rustport): cleanup detected in useEffect"), "{out}");
        assert!(out.contains("TODO(rustport): hook useEffect [every-render]"), "{out}");
        assert!(out.contains("TODO(rustport): hook useEffect [opaque-deps: [a + b]]"), "{out}");

        // Nested cleanup return inside an inner function or string/comment must not trigger.
        assert!(!has_top_level_cleanup_return("const f = () => { return () => {}; };"));
        assert!(!has_top_level_cleanup_return("// return () => {}
const s = 'return function() {}';"));
        assert!(has_top_level_cleanup_return("setup(); return function() { teardown(); }"));
        assert!(has_top_level_cleanup_return("setup(); return /* cleanup */ () => stop();"));
        assert!(has_top_level_cleanup_return("setup(); return id => clearInterval(id);"));
        assert!(has_top_level_cleanup_return("} return () => stop();"));

        // Whitespace-padded empty deps `[ ]` is treated as mount-only, not opaque.
        let ws_deps = "function M() { useEffect(() => { init(); }, [ ]); return <div/>; }";
        let ws_out = convert_jsx(ws_deps, HtmlTarget::YewHtml, "M");
        assert!(ws_out.contains("use_effect_with((), move |_|"), "{ws_out}");
        assert!(!ws_out.contains("opaque-deps"), "{ws_out}");

        // Yew emits opaque-deps note too.
        let yew_opaque = "function O() { useEffect(() => { f(); }, [a + b]); return <div/>; }";
        let yew_out = convert_jsx(yew_opaque, HtmlTarget::YewHtml, "O");
        assert!(yew_out.contains("TODO(rustport): hook useEffect [opaque-deps: [a + b]]"), "{yew_out}");
    }

}
