//! Vue / Svelte / Astro single-file component conversion to Rust UI macros.
//!
//! Deterministic, std-only markup extraction, not a JavaScript parser. The
//! template markup is rewritten into plain HTML with framework directives
//! and expressions turned into clearly-marked placeholder comments, then
//! rendered through the shared `html_convert` Node pipeline. Script, style,
//! and frontmatter blocks are never evaluated or silently dropped: each one
//! leaves a placeholder comment in the output.

use crate::frameworks::HtmlTarget;
use crate::html_convert;
use crate::html_parser::{parse_nodes, Node};

const MAX_PLACEHOLDER_CHARS: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SfcFormat {
    Vue,
    Svelte,
    Astro,
}

impl SfcFormat {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.to_ascii_lowercase().as_str() {
            "vue" => Some(Self::Vue),
            "svelte" => Some(Self::Svelte),
            "astro" => Some(Self::Astro),
            _ => None,
        }
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        Self::parse(ext.trim_start_matches('.'))
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Vue => "vue",
            Self::Svelte => "svelte",
            Self::Astro => "astro",
        }
    }
}

/// Convert one SFC source file into a Rust component for `target`.
pub fn convert_sfc(
    source: &str,
    format: SfcFormat,
    target: HtmlTarget,
    component_name: &str,
) -> String {
    let (markup, mut notes) = extract_markup(source, format);
    let rewritten = rewrite_markup(&markup, format);
    let mut nodes: Vec<Node> = notes.drain(..).map(Node::Comment).collect();
    nodes.extend(parse_nodes(&rewritten));
    if nodes.is_empty() {
        nodes.push(Node::Comment(format!(
            "no {} markup found in source; port this component manually",
            format.as_str()
        )));
    }
    html_convert::convert_nodes(&nodes, target, component_name)
}

/// Split an SFC into convertible markup plus placeholder notes for the
/// script/style/frontmatter parts that are not converted.
fn extract_markup(source: &str, format: SfcFormat) -> (String, Vec<String>) {
    let mut notes = Vec::new();
    let mut rest = source.to_string();

    if format == SfcFormat::Astro {
        if let Some((frontmatter, body)) = split_frontmatter(&rest) {
            notes.push(format!(
                "rustport-sfc: astro frontmatter skipped ({} chars) - port manually",
                frontmatter.len()
            ));
            rest = body;
        }
    }

    if format == SfcFormat::Vue {
        match extract_vue_template(&rest) {
            Some((template, outside)) => {
                note_script_style(&outside, &mut notes);
                return (template, notes);
            }
            None => {
                note_script_style(&rest, &mut notes);
                notes.push(
                    "rustport-sfc: no <template> block found - port this component manually"
                        .to_string(),
                );
                return (String::new(), notes);
            }
        }
    }

    // Svelte / Astro: markup is everything outside <script>/<style>.
    let markup = strip_script_style(&rest, &mut notes);
    (markup, notes)
}

fn split_frontmatter(source: &str) -> Option<(String, String)> {
    let trimmed = source.trim_start_matches('\u{feff}');
    let after_open = trimmed.strip_prefix("---")?;
    // Opening fence must be its own line.
    let after_open = after_open.strip_prefix('\r').unwrap_or(after_open);
    let after_open = after_open.strip_prefix('\n')?;
    let mut offset = 0usize;
    for line in after_open.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']).trim_end() == "---" {
            let frontmatter = after_open[..offset].to_string();
            let body = after_open[offset + line.len()..].to_string();
            return Some((frontmatter, body));
        }
        offset += line.len();
    }
    None
}

/// Find the top-level `<template>` block, balancing nested `<template>` tags.
/// Returns (template inner markup, everything outside the block).
fn extract_vue_template(source: &str) -> Option<(String, String)> {
    let lower = source.to_ascii_lowercase();
    let mut search = 0usize;
    loop {
        let start = lower[search..].find("<template")? + search;
        let after_name = start + "<template".len();
        // Require a tag boundary so `<templates>` does not match.
        match source[after_name..].chars().next() {
            Some(c) if c.is_whitespace() || c == '>' || c == '/' => {}
            _ => {
                search = after_name;
                continue;
            }
        }
        let open_end = find_tag_end(source, start)?;
        if source[start..open_end].trim_end().ends_with("/>") {
            // Self-closing empty template.
            let outside = format!("{}{}", &source[..start], &source[open_end..]);
            return Some((String::new(), outside));
        }
        // Balance nested <template> ... </template>.
        let mut depth = 1usize;
        let mut pos = open_end;
        loop {
            let next_open = find_template_tag(&lower, pos, false);
            let next_close = find_template_tag(&lower, pos, true);
            match (next_open, next_close) {
                (Some(o), Some(c)) if o < c => {
                    let end = find_tag_end(source, o)?;
                    if !source[o..end].trim_end().ends_with("/>") {
                        depth += 1;
                    }
                    pos = end;
                }
                (_, Some(c)) => {
                    depth -= 1;
                    let end = find_tag_end(source, c)?;
                    if depth == 0 {
                        let inner = source[open_end..c].to_string();
                        let outside = format!("{}{}", &source[..start], &source[end..]);
                        return Some((inner, outside));
                    }
                    pos = end;
                }
                _ => return None,
            }
        }
    }
}

fn find_template_tag(lower: &str, from: usize, closing: bool) -> Option<usize> {
    let needle = if closing { "</template" } else { "<template" };
    let mut search = from;
    loop {
        let idx = lower[search..].find(needle)? + search;
        let after = idx + needle.len();
        match lower[after..].chars().next() {
            Some(c) if c.is_whitespace() || c == '>' || c == '/' => return Some(idx),
            _ => search = after,
        }
    }
}

/// Index just past the `>` closing the tag that starts at `start`,
/// respecting quoted attribute values.
fn find_tag_end(source: &str, start: usize) -> Option<usize> {
    let chars: Vec<(usize, char)> = source[start..].char_indices().collect();
    let mut quote: Option<char> = None;
    for (i, c) in chars {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(start + i + 1),
            None => {}
        }
    }
    None
}

fn note_script_style(text: &str, notes: &mut Vec<String>) {
    let mut sink = Vec::new();
    let _ = strip_script_style(text, &mut sink);
    notes.extend(sink);
}

/// Remove `<script>`/`<style>` blocks, recording a placeholder note each.
fn strip_script_style(source: &str, notes: &mut Vec<String>) -> String {
    let lower = source.to_ascii_lowercase();
    let mut out = String::new();
    let mut pos = 0usize;
    loop {
        let next = ["script", "style"]
            .iter()
            .filter_map(|tag| {
                find_block_open(&lower, pos, tag).map(|idx| (idx, *tag))
            })
            .min_by_key(|(idx, _)| *idx);
        let Some((start, tag)) = next else {
            out.push_str(&source[pos..]);
            break;
        };
        out.push_str(&source[pos..start]);
        let Some(open_end) = find_tag_end(source, start) else {
            out.push_str(&source[start..]);
            break;
        };
        if source[start..open_end].trim_end().ends_with("/>") {
            notes.push(format!(
                "rustport-sfc: <{tag}> skipped - port manually"
            ));
            pos = open_end;
            continue;
        }
        let close_needle = format!("</{tag}");
        match lower[open_end..].find(&close_needle) {
            Some(rel) => {
                let close_start = open_end + rel;
                let body_len = close_start - open_end;
                notes.push(format!(
                    "rustport-sfc: <{tag}> skipped ({body_len} chars) - port manually"
                ));
                pos = find_tag_end(source, close_start).unwrap_or(source.len());
            }
            None => {
                notes.push(format!(
                    "rustport-sfc: unclosed <{tag}> skipped ({} chars) - port manually",
                    source.len() - open_end
                ));
                break;
            }
        }
    }
    out
}

fn find_block_open(lower: &str, from: usize, tag: &str) -> Option<usize> {
    let needle = format!("<{tag}");
    let mut search = from;
    loop {
        let idx = lower[search..].find(&needle)? + search;
        let after = idx + needle.len();
        match lower[after..].chars().next() {
            Some(c) if c.is_whitespace() || c == '>' || c == '/' => return Some(idx),
            _ => search = after,
        }
    }
}

fn placeholder_text(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let truncated: String = collapsed.chars().take(MAX_PLACEHOLDER_CHARS).collect();
    // Keep the placeholder safe inside an HTML comment.
    truncated.replace("--", "- -")
}

fn comment_placeholder(kind: &str, raw: &str) -> String {
    format!("<!-- rustport-{kind}: {} -->", placeholder_text(raw))
}

/// Rewrite framework markup into plain HTML: directives and expressions
/// become placeholder comments, plain tags/attributes pass through.
fn rewrite_markup(markup: &str, format: SfcFormat) -> String {
    let chars: Vec<char> = markup.chars().collect();
    let mut out = String::new();
    let mut pos = 0usize;
    while pos < chars.len() {
        // HTML comments pass through untouched.
        if starts_with(&chars, pos, "<!--") {
            let end = find_subslice(&chars, pos + 4, "-->").unwrap_or(chars.len());
            let stop = (end + 3).min(chars.len());
            out.extend(&chars[pos..stop]);
            pos = stop;
            continue;
        }
        // Vue interpolation {{ expr }}.
        if format == SfcFormat::Vue && starts_with(&chars, pos, "{{") {
            let (expr, next) = capture_balanced(&chars, pos + 2, "}}");
            out.push_str(&comment_placeholder("expr", &expr));
            pos = next;
            continue;
        }
        // Svelte / Astro {expr} and block tags {#if} {:else} {/if} {@html}.
        if format != SfcFormat::Vue && chars[pos] == '{' {
            let (expr, next) = capture_braces(&chars, pos);
            let trimmed = expr.trim_start();
            let is_svelte_raw_html = format == SfcFormat::Svelte
                && trimmed.strip_prefix("@html").is_some_and(|rest| {
                    rest.is_empty() || rest.starts_with(char::is_whitespace)
                });
            if is_svelte_raw_html {
                out.push_str("<!-- SECURITY: raw HTML sink ({@html}) requires sanitization before porting -->");
            } else {
                out.push_str(&comment_placeholder("expr", &expr));
            }
            pos = next;
            continue;
        }
        if chars[pos] == '<' {
            if let Some((tag_html, next)) = rewrite_tag(&chars, pos, format) {
                out.push_str(&tag_html);
                pos = next;
                continue;
            }
        }
        out.push(chars[pos]);
        pos += 1;
    }
    out
}

fn starts_with(chars: &[char], pos: usize, needle: &str) -> bool {
    needle
        .chars()
        .enumerate()
        .all(|(i, c)| chars.get(pos + i) == Some(&c))
}

fn find_subslice(chars: &[char], from: usize, needle: &str) -> Option<usize> {
    let n: Vec<char> = needle.chars().collect();
    if n.is_empty() || chars.len() < n.len() {
        return None;
    }
    (from..=chars.len() - n.len()).find(|&i| chars[i..i + n.len()] == n[..])
}

/// Capture until `close` (Vue `}}`), respecting quoted strings.
/// Returns (inner text, index past the closing delimiter).
fn capture_balanced(chars: &[char], from: usize, close: &str) -> (String, usize) {
    let mut pos = from;
    let mut depth = 0usize;
    while pos < chars.len() {
        match chars[pos] {
            '\'' | '"' | '`' => {
                pos = skip_quoted(chars, pos, chars[pos]);
                continue;
            }
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 && starts_with(chars, pos, close) => {
                return (chars[from..pos].iter().collect(), pos + close.len());
            }
            _ => {}
        }
        pos += 1;
    }
    (chars[from..].iter().collect(), chars.len())
}

/// Capture a `{...}` expression starting at `pos` (the opening brace).
/// Returns (inner text, index past the closing brace).
fn capture_braces(chars: &[char], pos: usize) -> (String, usize) {
    let mut depth = 0usize;
    let mut i = pos;
    while i < chars.len() {
        match chars[i] {
            '\'' | '"' | '`' => {
                i = skip_quoted(chars, i, chars[i]);
                continue;
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return (chars[pos + 1..i].iter().collect(), i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    (chars[pos + 1..].iter().collect(), chars.len())
}

fn skip_quoted(chars: &[char], mut pos: usize, quote: char) -> usize {
    pos += 1;
    while pos < chars.len() {
        match chars[pos] {
            '\\' => pos += 2,
            c if c == quote => return pos + 1,
            '\n' if quote != '`' => return pos,
            _ => pos += 1,
        }
    }
    pos
}

/// Rewrite one tag starting at `<`. Returns None when this is not a tag
/// (e.g. a literal `<` in text or a closing tag handled by the caller text).
fn rewrite_tag(chars: &[char], start: usize, format: SfcFormat) -> Option<(String, usize)> {
    let mut pos = start + 1;
    let closing = chars.get(pos) == Some(&'/');
    if closing {
        pos += 1;
    }
    // Tag name: letters, digits, -, _, :, .
    let name_start = pos;
    while pos < chars.len()
        && (chars[pos].is_ascii_alphanumeric() || matches!(chars[pos], '-' | '_' | ':' | '.'))
    {
        pos += 1;
    }
    if pos == name_start || !chars[name_start].is_ascii_alphabetic() {
        return None;
    }
    let tag: String = chars[name_start..pos].iter().collect();
    if closing {
        // Pass closing tags through verbatim.
        let end = find_subslice(chars, pos, ">").map(|i| i + 1).unwrap_or(chars.len());
        return Some((chars[start..end].iter().collect(), end));
    }

    let mut kept_attrs: Vec<String> = Vec::new();
    let mut directives: Vec<String> = Vec::new();
    let mut self_closing = false;
    loop {
        while pos < chars.len() && chars[pos].is_whitespace() {
            pos += 1;
        }
        if pos >= chars.len() {
            break;
        }
        if starts_with(chars, pos, "/>") {
            self_closing = true;
            pos += 2;
            break;
        }
        if chars[pos] == '>' {
            pos += 1;
            break;
        }
        // Svelte/Astro spread or shorthand attribute: {...props} / {disabled}.
        if format != SfcFormat::Vue && chars[pos] == '{' {
            let (expr, next) = capture_braces(chars, pos);
            directives.push(format!("{{{}}}", placeholder_text(&expr)));
            pos = next;
            continue;
        }
        // Attribute name: everything up to =, whitespace, /, or >.
        let attr_start = pos;
        while pos < chars.len()
            && !chars[pos].is_whitespace()
            && !matches!(chars[pos], '=' | '/' | '>')
        {
            pos += 1;
        }
        if pos == attr_start {
            pos += 1; // stray character; skip it rather than loop forever
            continue;
        }
        let name: String = chars[attr_start..pos].iter().collect();
        while pos < chars.len() && chars[pos].is_whitespace() {
            pos += 1;
        }
        let mut value: Option<String> = None;
        if chars.get(pos) == Some(&'=') {
            pos += 1;
            while pos < chars.len() && chars[pos].is_whitespace() {
                pos += 1;
            }
            match chars.get(pos) {
                Some(&q @ ('"' | '\'')) => {
                    let end = skip_quoted(chars, pos, q);
                    let inner_end = if end > pos + 1 && chars[end - 1] == q {
                        end - 1
                    } else {
                        end
                    };
                    value = Some(chars[pos + 1..inner_end].iter().collect());
                    pos = end;
                }
                Some('{') if format != SfcFormat::Vue => {
                    let (expr, next) = capture_braces(chars, pos);
                    value = Some(format!("rustport-expr: {}", placeholder_text(&expr)));
                    pos = next;
                }
                _ => {
                    let v_start = pos;
                    while pos < chars.len()
                        && !chars[pos].is_whitespace()
                        && chars[pos] != '>'
                        && !starts_with(chars, pos, "/>")
                    {
                        pos += 1;
                    }
                    value = Some(chars[v_start..pos].iter().collect());
                }
            }
        }
        let is_raw_html_directive = (format == SfcFormat::Vue && name.eq_ignore_ascii_case("v-html"))
            || (format == SfcFormat::Astro && name.eq_ignore_ascii_case("set:html"));
        if is_raw_html_directive {
            // Preserve the attribute so html_convert emits the unified
            // SECURITY: raw HTML sink guardrail across all targets.
            let clean_name = sanitize_attr_name(&name);
            kept_attrs.push(format!("{clean_name}=\"\""));
        } else if is_directive_attr(&name, format) {
            match &value {
                Some(v) => directives.push(format!("{name}=\"{}\"", placeholder_text(v))),
                None => directives.push(name.clone()),
            }
        } else {
            let clean_name = sanitize_attr_name(&name);
            match value {
                Some(v) => {
                    let v = substitute_expr_segments(&v, format);
                    kept_attrs.push(format!("{clean_name}=\"{}\"", v.replace('"', "&quot;")));
                }
                None => kept_attrs.push(clean_name),
            }
        }
    }

    let mut html = format!("<{tag}");
    for attr in &kept_attrs {
        html.push(' ');
        html.push_str(attr);
    }
    if self_closing {
        html.push_str(" />");
    } else {
        html.push('>');
    }
    if !directives.is_empty() {
        // Placeholder comment as first child (or right after a self-closing
        // tag) so directives are visible in the converted output.
        html.push_str(&comment_placeholder(
            "sfc",
            &format!("<{tag}> {}", directives.join(" ")),
        ));
    }
    Some((html, pos))
}

/// Replace `{expr}` / `{{expr}}` segments inside an attribute value with a
/// readable placeholder token.
fn substitute_expr_segments(value: &str, format: SfcFormat) -> String {
    if format == SfcFormat::Vue {
        if !value.contains("{{") {
            return value.to_string();
        }
        let chars: Vec<char> = value.chars().collect();
        let mut out = String::new();
        let mut pos = 0usize;
        while pos < chars.len() {
            if starts_with(&chars, pos, "{{") {
                let (expr, next) = capture_balanced(&chars, pos + 2, "}}");
                out.push_str(&format!("rustport-expr: {}", placeholder_text(&expr)));
                pos = next;
            } else {
                out.push(chars[pos]);
                pos += 1;
            }
        }
        out
    } else {
        if !value.contains('{') {
            return value.to_string();
        }
        let chars: Vec<char> = value.chars().collect();
        let mut out = String::new();
        let mut pos = 0usize;
        while pos < chars.len() {
            if chars[pos] == '{' {
                let (expr, next) = capture_braces(&chars, pos);
                out.push_str(&format!("rustport-expr: {}", placeholder_text(&expr)));
                pos = next;
            } else {
                out.push(chars[pos]);
                pos += 1;
            }
        }
        out
    }
}

fn is_directive_attr(name: &str, format: SfcFormat) -> bool {
    let lower = name.to_ascii_lowercase();
    match format {
        SfcFormat::Vue => {
            lower.starts_with("v-")
                || name.starts_with(':')
                || name.starts_with('@')
                || name.starts_with('#')
                || name.starts_with('.')
        }
        SfcFormat::Svelte => {
            let prefix = lower.split(':').next().unwrap_or("");
            lower.contains(':')
                && matches!(
                    prefix,
                    "on" | "bind" | "use" | "transition" | "in" | "out" | "animate" | "class"
                        | "let" | "style"
                )
        }
        SfcFormat::Astro => {
            let prefix = lower.split(':').next().unwrap_or("");
            lower.contains(':')
                && matches!(prefix, "client" | "server" | "define" | "set" | "is" | "class")
        }
    }
}

/// Keep only attribute-name characters the HTML parser understands.
fn sanitize_attr_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "data-rustport-attr".to_string()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vue_template_with_directives() {
        let src = r#"<script setup>const n = 1;</script>
<template>
  <div class="card" v-if="ready" @click="go" :title="label">
    <h1>{{ title }}</h1>
    <input v-model="name" />
    <p v-for="item in items" :key="item.id">{{ item.name }}</p>
  </div>
</template>
<style scoped>.card { color: red; }</style>"#;
        let out = convert_sfc(src, SfcFormat::Vue, HtmlTarget::DioxusRsx, "Card");
        assert!(out.contains("class: \"card\""), "{out}");
        assert!(out.contains("rustport-sfc"), "{out}");
        assert!(out.contains("v-if"), "{out}");
        assert!(out.contains("@click"), "{out}");
        assert!(out.contains(":title"), "{out}");
        assert!(out.contains("v-model"), "{out}");
        assert!(out.contains("v-for"), "{out}");
        assert!(out.contains("rustport-expr: title"), "{out}");
        assert!(out.contains("<script> skipped"), "{out}");
        assert!(out.contains("<style> skipped"), "{out}");
        assert!(!out.contains("color: red"), "{out}");
    }

    #[test]
    fn vue_nested_template_balanced() {
        let src = r#"<template><ul><template v-if="ok"><li>one</li></template><li>two</li></ul></template><style>.x{}</style>"#;
        let out = convert_sfc(src, SfcFormat::Vue, HtmlTarget::LeptosView, "List");
        assert!(out.contains("\"one\""), "{out}");
        assert!(out.contains("\"two\""), "{out}");
        assert!(out.contains("v-if"), "{out}");
    }

    #[test]
    fn svelte_if_each_and_events() {
        let src = r#"<script>let count = 0;</script>
<button on:click={increment} class:active={count > 0}>count {count}</button>
{#if count > 5}<p>big</p>{:else}<p>small</p>{/if}
{#each items as item}<li>{item}</li>{/each}
<style>button { color: blue; }</style>"#;
        let out = convert_sfc(src, SfcFormat::Svelte, HtmlTarget::DioxusRsx, "Counter");
        assert!(out.contains("button {"), "{out}");
        assert!(out.contains("on:click"), "{out}");
        assert!(out.contains("class:active"), "{out}");
        assert!(out.contains("rustport-expr: #if count > 5"), "{out}");
        assert!(out.contains("rustport-expr: :else"), "{out}");
        assert!(out.contains("rustport-expr: /if"), "{out}");
        assert!(out.contains("rustport-expr: #each items as item"), "{out}");
        assert!(out.contains("\"big\"") && out.contains("\"small\""), "{out}");
        assert!(out.contains("<script> skipped"), "{out}");
        assert!(!out.contains("color: blue"), "{out}");
    }

    #[test]
    fn astro_frontmatter_and_expressions() {
        let src = "---\nconst title = 'Hi';\n---\n<html><body><h1>{title}</h1><Widget client:load count={3} /><p class:list={['a']}>x</p></body></html>";
        let out = convert_sfc(src, SfcFormat::Astro, HtmlTarget::YewHtml, "Page");
        assert!(out.contains("frontmatter skipped"), "{out}");
        assert!(out.contains("rustport-expr: title"), "{out}");
        assert!(out.contains("client:load"), "{out}");
        assert!(out.contains("class:list"), "{out}");
        assert!(out.contains("count=\"rustport-expr: 3\""), "{out}");
        assert!(!out.contains("const title"), "{out}");
    }

    #[test]
    fn format_detection() {
        assert_eq!(SfcFormat::from_extension(".vue"), Some(SfcFormat::Vue));
        assert_eq!(SfcFormat::from_extension("svelte"), Some(SfcFormat::Svelte));
        assert_eq!(SfcFormat::from_extension(".astro"), Some(SfcFormat::Astro));
        assert_eq!(SfcFormat::from_extension(".tsx"), None);
        assert_eq!(SfcFormat::parse("VUE"), Some(SfcFormat::Vue));
    }

    #[test]
    fn vue_without_template_is_noted_not_silent() {
        let out = convert_sfc(
            "<script>export default {}</script>",
            SfcFormat::Vue,
            HtmlTarget::DioxusRsx,
            "Empty",
        );
        assert!(out.contains("no <template> block"), "{out}");
    }

    #[test]
    fn mutated_sfc_never_panics_seeded_lcg() {
        // Deterministic mutations of Vue/Svelte/Astro seeds across all
        // three formats; conversion must always terminate with output.
        let seeds: [(SfcFormat, &str); 3] = [
            (SfcFormat::Vue, "<script setup>const n = ref(0);</script><template><main v-if=\"ready\"><h1>{{ title }}</h1><p v-for=\"i in items\" :key=\"i.id\" @click=\"go(i)\">{{ i.name }}</p><input v-model=\"name\" /></main></template><style scoped>.a{color:red}</style>"),
            (SfcFormat::Svelte, "<script>let n = $state(0);</script><main>{#if n > 0}<p>{n}</p>{:else}<p>zero</p>{/if}{#each items as i (i.id)}<li class:done={i.done}>{i.name}</li>{/each}<button onclick={() => n++}>+1</button></main>"),
            (SfcFormat::Astro, "---\nconst title = 'Hi';\nconst items = [1, 2];\n---\n<html><body><h1>{title}</h1>{items.map((i) => <p>{i}</p>)}<Widget client:load count={3} /></body></html>"),
        ];
        let fragments = [
            "<template>", "</template>", "<script>", "</script>", "<style>",
            "</style>", "{#if x}", "{/if}", "{:else}", "{#each a as b}",
            "{{", "}}", "{", "}", "---", "<div>", "</div>", "v-if=\"x\"",
            "@click=\"go\"", ":title=\"t\"", "client:load", "<", ">", "/",
            "\"", "'", "`", "<!--", "-->", "\u{1f600}", "=", "\\",
        ];
        let targets = [
            HtmlTarget::DioxusRsx,
            HtmlTarget::LeptosView,
            HtmlTarget::YewHtml,
        ];
        let mut state: u64 = 0xD1B5_4A32_D192_ED03;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        for case in 0..2400 {
            let (format, seed) = seeds[next() % seeds.len()];
            let mut input = seed.to_string();
            match next() % 3 {
                0 => {
                    let mut cut = next() % (input.len() + 1);
                    while cut > 0 && !input.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    input.truncate(cut);
                }
                1 => {
                    for _ in 0..(next() % 6 + 1) {
                        let mut pos = next() % (input.len() + 1);
                        while pos > 0 && !input.is_char_boundary(pos) {
                            pos -= 1;
                        }
                        input.insert_str(pos, fragments[next() % fragments.len()]);
                    }
                }
                _ => {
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
            let out = convert_sfc(&input, format, targets[case % targets.len()], "Fuzz");
            assert!(!out.is_empty(), "empty output for case {case}: {input:?}");
        }
    }

    #[test]
    fn sfc_flags_raw_html_sinks_and_blocks_dangerous_urls() {
        let vue = r#"<template><div v-html="raw"><a href="javascript:alert(1)">x</a></div></template>"#;
        let svelte = r#"<div>{@html raw}<a href="javascript:alert(1)">x</a></div>"#;
        let astro = r#"---
const raw = "<b>hi</b>";
---
<div set:html={raw}><a href="javascript:alert(1)">x</a></div>"#;

        for target in [
            HtmlTarget::DioxusRsx,
            HtmlTarget::LeptosView,
            HtmlTarget::YewHtml,
        ] {
            let v_out = convert_sfc(vue, SfcFormat::Vue, target, "VueSec");
            assert!(v_out.contains("SECURITY: raw HTML sink (v-html)"), "{v_out}");
            assert!(v_out.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{v_out}");
            assert!(!v_out.contains("alert(1)"), "{v_out}");

            let s_out = convert_sfc(svelte, SfcFormat::Svelte, target, "SvelteSec");
            assert!(s_out.contains("SECURITY: raw HTML sink ({@html})"), "{s_out}");
            assert!(s_out.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{s_out}");
            assert!(!s_out.contains("alert(1)"), "{s_out}");

            let a_out = convert_sfc(astro, SfcFormat::Astro, target, "AstroSec");
            assert!(a_out.contains("SECURITY: raw HTML sink (set:html)"), "{a_out}");
            assert!(a_out.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{a_out}");
            assert!(!a_out.contains("alert(1)"), "{a_out}");
        }
    }
}
