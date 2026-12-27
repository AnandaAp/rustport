//! Vue / Svelte / Astro single-file component conversion to Rust UI macros.
//!
//! Deterministic, std-only markup & script-prelude extractor, not a full
//! JavaScript parser. Vue `<script setup>` (`ref`, `computed`, `defineProps`)
//! and Svelte `<script>` (`$state`, `$derived`, `export let`, `$props()`)
//! declarations are mapped to target-idiomatic Rust signals, props, and
//! TODO hints. Template directives (`v-if`/`v-else`, `v-for`, `@event`,
//! `:class`, dynamic boolean/value bindings, `{#if}`, `{#each}`, `on:event`,
//! `class:name`) are lowered into the shared semantic [`Node`] tree and
//! rendered through `html_convert`. Anything not trivially mappable stays a
//! visible TODO placeholder; nothing is silently dropped.

use crate::config::ConversionContext;
use crate::frameworks::HtmlTarget;
use crate::html_convert::{
    self, ComponentProp, BOOL_EXPR_SENTINEL, COND_CLASS_SENTINEL, HANDLER_SENTINEL, KEY_SENTINEL,
    VALUE_EXPR_SENTINEL,
};
use crate::html_parser::{parse_nodes, Node};

const MAX_PLACEHOLDER_CHARS: usize = 80;
const MAX_SFC_DEPTH: usize = crate::safety::MAX_NESTING_DEPTH;

const INTERNAL_COMMENT_PREFIX: &str = "__RP_SFC_";
const INTERNAL_ATTR_PREFIX: &str = "data-rp-";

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

/// Extract lowered semantic [`Node`]s and raw `<script>` bodies from an SFC for native GUI IR ingestion.
pub(crate) fn extract_sfc_nodes(source: &str, format: SfcFormat) -> (Vec<Node>, Vec<String>) {
    let clean_source = html_convert::strip_internal_sentinels(source);
    let (markup, scripts, mut notes) = extract_sfc_parts(&clean_source, format);
    let rewritten = rewrite_markup(&markup, format);
    let mut nodes: Vec<Node> = notes.drain(..).map(Node::Comment).collect();
    let parsed = parse_nodes(&rewritten);
    nodes.extend(transform_sfc_nodes(parsed, format, 0));
    (nodes, scripts)
}

/// Convert one SFC source file into a Rust component for `target`.
pub fn convert_sfc(
    source: &str,
    format: SfcFormat,
    target: HtmlTarget,
    component_name: &str,
) -> String {
    convert_sfc_with_context(source, format, target, component_name, None)
}

/// Convert one SFC source file into a Rust component with an optional `ConversionContext`.
pub fn convert_sfc_with_context(
    source: &str,
    format: SfcFormat,
    target: HtmlTarget,
    component_name: &str,
    ctx: Option<&mut ConversionContext<'_>>,
) -> String {
    let clean_source = html_convert::strip_internal_sentinels(source);
    let (markup, scripts, mut notes) = extract_sfc_parts(&clean_source, format);
    let (props, prelude) = extract_script_semantics(&scripts, format, target);
    let rewritten = rewrite_markup(&markup, format);
    let mut nodes: Vec<Node> = notes.drain(..).map(Node::Comment).collect();
    let parsed = parse_nodes(&rewritten);
    nodes.extend(transform_sfc_nodes(parsed, format, 0));
    if nodes.is_empty() {
        nodes.push(Node::Comment(format!(
            "no {} markup found in source; port this component manually",
            format.as_str()
        )));
    }
    html_convert::convert_nodes_with_context(
        &nodes,
        target,
        component_name,
        &props,
        &prelude,
        ctx,
    )
}

/// Split an SFC into convertible markup, captured `<script>` bodies, plus
/// placeholder notes for script/style/frontmatter blocks.
fn extract_sfc_parts(source: &str, format: SfcFormat) -> (String, Vec<String>, Vec<String>) {
    let mut notes = Vec::new();
    let mut scripts = Vec::new();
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
                collect_script_style(&outside, &mut scripts, &mut notes);
                return (template, scripts, notes);
            }
            None => {
                collect_script_style(&rest, &mut scripts, &mut notes);
                notes.push(
                    "rustport-sfc: no <template> block found - port this component manually"
                        .to_string(),
                );
                return (String::new(), scripts, notes);
            }
        }
    }

    // Svelte / Astro: markup is everything outside <script>/<style>.
    let markup = strip_script_style(&rest, &mut scripts, &mut notes);
    (markup, scripts, notes)
}

fn split_frontmatter(source: &str) -> Option<(String, String)> {
    let trimmed = source.trim_start_matches('\u{feff}');
    let after_open = trimmed.strip_prefix("---")?;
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

fn extract_vue_template(source: &str) -> Option<(String, String)> {
    let lower = source.to_ascii_lowercase();
    let mut search = 0usize;
    loop {
        let start = lower[search..].find("<template")? + search;
        let after_name = start + "<template".len();
        match source[after_name..].chars().next() {
            Some(c) if c.is_whitespace() || c == '>' || c == '/' => {}
            _ => {
                search = after_name;
                continue;
            }
        }
        let open_end = find_tag_end(source, start)?;
        if source[start..open_end].trim_end().ends_with("/>") {
            let outside = format!("{}{}", &source[..start], &source[open_end..]);
            return Some((String::new(), outside));
        }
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

fn collect_script_style(text: &str, scripts: &mut Vec<String>, notes: &mut Vec<String>) {
    let _ = strip_script_style(text, scripts, notes);
}

fn strip_script_style(
    source: &str,
    scripts: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> String {
    let lower = source.to_ascii_lowercase();
    let mut out = String::new();
    let mut pos = 0usize;
    loop {
        let next = ["script", "style"]
            .iter()
            .filter_map(|tag| find_block_open(&lower, pos, tag).map(|idx| (idx, *tag)))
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
            notes.push(format!("rustport-sfc: <{tag}> skipped - port manually"));
            pos = open_end;
            continue;
        }
        let close_needle = format!("</{tag}");
        match lower[open_end..].find(&close_needle) {
            Some(rel) => {
                let close_start = open_end + rel;
                let body = &source[open_end..close_start];
                if tag == "script" && !body.trim().is_empty() {
                    scripts.push(body.to_string());
                }
                notes.push(format!(
                    "rustport-sfc: <{tag}> skipped ({} chars) - port manually",
                    body.len()
                ));
                pos = find_tag_end(source, close_start).unwrap_or(source.len());
            }
            None => {
                let body = &source[open_end..];
                if tag == "script" && !body.trim().is_empty() {
                    scripts.push(body.to_string());
                }
                notes.push(format!(
                    "rustport-sfc: unclosed <{tag}> skipped ({} chars) - port manually",
                    body.len()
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

// ---------------------------------------------------------------------------
// Script semantics: Vue (<script setup>) & Svelte (<script>)
// ---------------------------------------------------------------------------

fn extract_script_semantics(
    scripts: &[String],
    format: SfcFormat,
    target: HtmlTarget,
) -> (Vec<ComponentProp>, Vec<String>) {
    if scripts.is_empty() || format == SfcFormat::Astro || target == HtmlTarget::None {
        return (Vec::new(), Vec::new());
    }
    let combined = scripts.join("\n");
    match format {
        SfcFormat::Vue => (
            extract_vue_props(&combined, target),
            extract_vue_prelude(&combined, target),
        ),
        SfcFormat::Svelte => (
            extract_svelte_props(&combined, target),
            extract_svelte_prelude(&combined, target),
        ),
        SfcFormat::Astro => (Vec::new(), Vec::new()),
    }
}

fn extract_vue_prelude(script: &str, target: HtmlTarget) -> Vec<String> {
    let mut positioned: Vec<(usize, String)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (pos, var, init) in scan_assigned_calls(script, "ref") {
        let var_snake = html_convert::sanitize_rust_ident(&html_convert::to_snake_case(&var), "");
        if var_snake.is_empty() || seen.contains(&var_snake) {
            continue;
        }
        seen.push(var_snake.clone());
        emit_signal_prelude(pos, &var_snake, &init, "Vue ref", target, &mut positioned);
    }
    for (pos, var, body) in scan_assigned_calls(script, "computed") {
        let var_snake = html_convert::sanitize_rust_ident(&html_convert::to_snake_case(&var), "");
        if var_snake.is_empty() {
            continue;
        }
        let hint = match target {
            HtmlTarget::DioxusRsx => "dioxus use_memo",
            HtmlTarget::LeptosView => "leptos Memo::new",
            HtmlTarget::YewHtml => "yew use_memo",
            HtmlTarget::None => continue,
        };
        positioned.push((
            pos,
            format!(
                "// TODO port Vue computed {var_snake} ({hint}): {}",
                placeholder_text(&body)
            ),
        ));
    }
    positioned.sort_by_key(|(pos, _)| *pos);
    positioned.into_iter().map(|(_, line)| line).collect()
}

fn extract_svelte_prelude(script: &str, target: HtmlTarget) -> Vec<String> {
    let mut positioned: Vec<(usize, String)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (pos, var, init) in scan_assigned_calls(script, "$state") {
        let var_snake = html_convert::sanitize_rust_ident(&html_convert::to_snake_case(&var), "");
        if var_snake.is_empty() || seen.contains(&var_snake) {
            continue;
        }
        seen.push(var_snake.clone());
        emit_signal_prelude(pos, &var_snake, &init, "Svelte $state", target, &mut positioned);
    }
    for (pos, var, body) in scan_assigned_calls(script, "$derived") {
        let var_snake = html_convert::sanitize_rust_ident(&html_convert::to_snake_case(&var), "");
        if var_snake.is_empty() {
            continue;
        }
        let hint = match target {
            HtmlTarget::DioxusRsx => "dioxus use_memo",
            HtmlTarget::LeptosView => "leptos Memo::new",
            HtmlTarget::YewHtml => "yew use_memo",
            HtmlTarget::None => continue,
        };
        positioned.push((
            pos,
            format!(
                "// TODO port Svelte $derived {var_snake} ({hint}): {}",
                placeholder_text(&body)
            ),
        ));
    }
    positioned.sort_by_key(|(pos, _)| *pos);
    positioned.into_iter().map(|(_, line)| line).collect()
}

fn emit_signal_prelude(
    pos: usize,
    var_snake: &str,
    init: &str,
    source_kind: &str,
    target: HtmlTarget,
    out: &mut Vec<(usize, String)>,
) {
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
    let init_expr = match simple_init {
        Some(expr) => expr,
        None => {
            out.push((
                pos,
                format!(
                    "// TODO port {source_kind} initializer for {var_snake}: {}",
                    placeholder_text(init_trimmed)
                ),
            ));
            "()".to_string()
        }
    };
    match target {
        HtmlTarget::DioxusRsx => {
            out.push((pos, format!("let mut {var_snake} = use_signal(|| {init_expr});")));
        }
        HtmlTarget::LeptosView => {
            let setter = format!("set_{}", var_snake.trim_start_matches("r#"));
            out.push((pos, format!("let ({var_snake}, {setter}) = signal({init_expr});")));
        }
        HtmlTarget::YewHtml => {
            out.push((pos, format!("let {var_snake} = use_state(|| {init_expr});")));
        }
        HtmlTarget::None => {}
    }
}

fn scan_assigned_calls(script: &str, call_name: &str) -> Vec<(usize, String, String)> {
    let chars: Vec<char> = script.chars().collect();
    let needle: Vec<char> = call_name.chars().collect();
    let mut results = Vec::new();
    let mut pos = 0usize;
    while pos < chars.len() && results.len() < 64 {
        match chars[pos] {
            '\'' | '"' | '`' => {
                pos = skip_quoted(&chars, pos, chars[pos]);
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
        if !chars[pos..].starts_with(&needle) {
            pos += 1;
            continue;
        }
        let before_ok = pos == 0
            || !(chars[pos - 1].is_ascii_alphanumeric()
                || chars[pos - 1] == '_'
                || chars[pos - 1] == '$'
                || chars[pos - 1] == '.');
        let after = pos + needle.len();
        let after_ok = chars
            .get(after)
            .map_or(true, |c| !(c.is_ascii_alphanumeric() || *c == '_'));
        if !before_ok || !after_ok {
            pos += 1;
            continue;
        }
        let Some(var_name) = assigned_var_before(&chars, pos) else {
            pos = after;
            continue;
        };
        let mut p = after;
        if call_name == "$derived" && starts_with(&chars, p, ".by") {
            p += 3;
        }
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
        let (args, end) = capture_parens(&chars, p);
        results.push((pos, var_name, args));
        pos = end;
    }
    results
}

fn assigned_var_before(chars: &[char], call_pos: usize) -> Option<String> {
    let mut i = call_pos;
    while i > 0 && chars[i - 1].is_whitespace() {
        i -= 1;
    }
    if i == 0 || chars[i - 1] != '=' {
        return None;
    }
    i -= 1;
    if i > 0 && matches!(chars[i - 1], '=' | '!' | '<' | '>') {
        return None;
    }
    let mut line_start = i;
    while line_start > 0 && !matches!(chars[line_start - 1], '\n' | ';') {
        line_start -= 1;
    }
    let lhs: String = chars[line_start..i].iter().collect();
    let trimmed = lhs.trim();
    let rest = trimmed
        .strip_prefix("const ")
        .or_else(|| trimmed.strip_prefix("let "))
        .or_else(|| trimmed.strip_prefix("var "))?
        .trim();
    let ident_part = rest.split(':').next()?.trim();
    if ident_part.is_empty() {
        return None;
    }
    let mut id_chars = ident_part.chars();
    let first = id_chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return None;
    }
    if !id_chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$') {
        return None;
    }
    Some(ident_part.to_string())
}

fn extract_vue_props(script: &str, target: HtmlTarget) -> Vec<ComponentProp> {
    let chars: Vec<char> = script.chars().collect();
    let needle: Vec<char> = "defineProps".chars().collect();
    let mut pos = 0usize;
    while pos < chars.len() {
        match chars[pos] {
            '\'' | '"' | '`' => {
                pos = skip_quoted(&chars, pos, chars[pos]);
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
        if !chars[pos..].starts_with(&needle) {
            pos += 1;
            continue;
        }
        let mut p = pos + needle.len();
        while chars.get(p).is_some_and(|c| c.is_whitespace()) {
            p += 1;
        }
        if chars.get(p) == Some(&'<') {
            p += 1;
            while chars.get(p).is_some_and(|c| c.is_whitespace()) {
                p += 1;
            }
            if chars.get(p) == Some(&'{') {
                let (body, _) = capture_braces(&chars, p);
                return parse_ts_prop_members(&body, target);
            }
        }
        pos += needle.len();
    }
    Vec::new()
}

fn extract_svelte_props(script: &str, target: HtmlTarget) -> Vec<ComponentProp> {
    let mut props = Vec::new();
    let mut seen = Vec::new();

    for raw_line in script.lines() {
        let line = raw_line.trim();
        let Some(rest) = line.strip_prefix("export let ") else {
            continue;
        };
        let stmt = rest.trim_end_matches(';').trim();
        let has_default = stmt.contains('=');
        let before_eq = stmt.split('=').next().unwrap_or("").trim();
        let (raw_name, raw_type) = match before_eq.split_once(':') {
            Some((n, t)) => (n.trim(), Some(t.trim())),
            None => (before_eq, None),
        };
        let safe_name =
            html_convert::sanitize_rust_ident(&html_convert::to_snake_case(raw_name), "");
        if safe_name.is_empty() || seen.contains(&safe_name) {
            continue;
        }
        seen.push(safe_name.clone());
        let (rust_type, optional) = match raw_type {
            Some(ty) => map_sfc_ts_type(ty, has_default, target),
            None => ("String".to_string(), has_default),
        };
        props.push(ComponentProp {
            name: safe_name,
            rust_type,
            optional,
        });
    }

    if let Some(idx) = script.find("$props") {
        let before = &script[..idx];
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let lhs = before[line_start..].trim();
        if let Some(brace_start) = lhs.find('{') {
            let lhs_chars: Vec<char> = lhs.chars().collect();
            let char_idx = lhs[..brace_start].chars().count();
            let (destructured, after_brace) = capture_braces(&lhs_chars, char_idx);
            let after_str: String = lhs_chars[after_brace..].iter().collect();
            let mut typed_map: Vec<(String, String, bool)> = Vec::new();
            if let Some(colon) = after_str.find(':') {
                let type_part = after_str[colon + 1..].trim();
                if let Some(tb) = type_part.find('{') {
                    let tchars: Vec<char> = type_part.chars().collect();
                    let t_idx = type_part[..tb].chars().count();
                    let (tbody, _) = capture_braces(&tchars, t_idx);
                    for p in parse_ts_prop_members(&tbody, target) {
                        typed_map.push((p.name, p.rust_type, p.optional));
                    }
                }
            }
            for entry in destructured.split(',') {
                let e = entry.trim();
                if e.is_empty() || e.starts_with("...") {
                    continue;
                }
                let has_default = e.contains('=');
                let name_part = e.split('=').next().unwrap_or("").trim();
                let name_part = name_part.split(':').next().unwrap_or("").trim();
                let safe_name = html_convert::sanitize_rust_ident(
                    &html_convert::to_snake_case(name_part),
                    "",
                );
                if safe_name.is_empty() || seen.contains(&safe_name) {
                    continue;
                }
                seen.push(safe_name.clone());
                if let Some((_, rt, opt)) = typed_map.iter().find(|(n, _, _)| n == &safe_name) {
                    props.push(ComponentProp {
                        name: safe_name,
                        rust_type: rt.clone(),
                        optional: *opt || has_default,
                    });
                } else {
                    props.push(ComponentProp {
                        name: safe_name,
                        rust_type: "String".to_string(),
                        optional: has_default,
                    });
                }
            }
        }
    }

    props
}

fn parse_ts_prop_members(body: &str, target: HtmlTarget) -> Vec<ComponentProp> {
    let mut props = Vec::new();
    let mut seen = Vec::new();
    for raw_member in body.split([';', '\n', ',']) {
        let member = raw_member.trim();
        if member.is_empty() || member.starts_with("//") {
            continue;
        }
        let Some((lhs, rhs)) = member.split_once(':') else {
            continue;
        };
        let lhs = lhs.trim();
        let optional = lhs.ends_with('?');
        let raw_name = lhs.trim_end_matches('?').trim();
        let safe_name =
            html_convert::sanitize_rust_ident(&html_convert::to_snake_case(raw_name), "");
        if safe_name.is_empty() || seen.contains(&safe_name) {
            continue;
        }
        seen.push(safe_name.clone());
        let (rust_type, opt) = map_sfc_ts_type(rhs.trim(), optional, target);
        props.push(ComponentProp {
            name: safe_name,
            rust_type,
            optional: opt,
        });
    }
    props
}

fn map_sfc_ts_type(ts_type: &str, optional: bool, target: HtmlTarget) -> (String, bool) {
    let base = ts_type
        .trim()
        .trim_end_matches(" | undefined")
        .trim_end_matches(" | null")
        .trim();
    let is_opt = optional
        || ts_type.contains("| undefined")
        || ts_type.contains("| null");
    let mapped = match base {
        "string" => "String".to_string(),
        "boolean" => "bool".to_string(),
        "number" => "f64".to_string(),
        _ if base.ends_with("[]") => {
            let elem = base.trim_end_matches("[]").trim();
            let (inner, _) = map_sfc_ts_type(elem, false, target);
            format!("Vec<{inner}>")
        }
        _ if base.starts_with("Array<") && base.ends_with('>') => {
            let elem = &base["Array<".len()..base.len() - 1];
            let (inner, _) = map_sfc_ts_type(elem, false, target);
            format!("Vec<{inner}>")
        }
        _ if base.contains("=>") => match target {
            HtmlTarget::DioxusRsx => "EventHandler<()>".to_string(),
            HtmlTarget::LeptosView | HtmlTarget::YewHtml => "Callback<()>".to_string(),
            HtmlTarget::None => "String".to_string(),
        },
        _ => "String".to_string(),
    };
    (mapped, is_opt)
}

// ---------------------------------------------------------------------------
// Stage A: Rewrite SFC markup into HTML with internal SFC tokens
// ---------------------------------------------------------------------------

fn placeholder_text(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let truncated: String = collapsed.chars().take(MAX_PLACEHOLDER_CHARS).collect();
    truncated.replace("--", "- -")
}

fn comment_placeholder(kind: &str, raw: &str) -> String {
    format!("<!-- rustport-{kind}: {} -->", placeholder_text(raw))
}

fn internal_comment(kind: &str, payload: &str) -> String {
    let safe = payload
        .replace("--", "- -")
        .replace(['\r', '\n'], " ");
    format!("<!-- {INTERNAL_COMMENT_PREFIX}{kind}:{safe} -->")
}

fn rewrite_markup(markup: &str, format: SfcFormat) -> String {
    let chars: Vec<char> = markup.chars().collect();
    let mut out = String::new();
    let mut pos = 0usize;
    while pos < chars.len() {
        if starts_with(&chars, pos, "<!--") {
            let end = find_subslice(&chars, pos + 4, "-->").unwrap_or(chars.len());
            let stop = (end + 3).min(chars.len());
            let inner: String = chars[pos + 4..end.min(chars.len())].iter().collect();
            if inner.trim_start().starts_with(INTERNAL_COMMENT_PREFIX) {
                out.push_str(&comment_placeholder("comment", &inner));
            } else {
                out.extend(&chars[pos..stop]);
            }
            pos = stop;
            continue;
        }
        if format == SfcFormat::Vue && starts_with(&chars, pos, "{{") {
            let (expr, next) = capture_balanced(&chars, pos + 2, "}}");
            let trimmed = expr.trim();
            if html_convert::rust_member_expr(trimmed).is_some() {
                out.push_str(&internal_comment("EXPR", trimmed));
            } else {
                out.push_str(&comment_placeholder("expr", &expr));
            }
            pos = next;
            continue;
        }
        if format != SfcFormat::Vue && chars[pos] == '{' {
            let (expr, next) = capture_braces(&chars, pos);
            let trimmed = expr.trim();
            if format == SfcFormat::Svelte {
                if trimmed.strip_prefix("@html").is_some_and(|rest| {
                    rest.is_empty() || rest.starts_with(char::is_whitespace)
                }) {
                    out.push_str("<!-- SECURITY: raw HTML sink ({@html}) requires sanitization before porting -->");
                } else if trimmed == "@render children()" || trimmed == "@render children?.()" {
                    out.push_str(&internal_comment("CHILDREN", ""));
                } else if let Some(cond) = trimmed.strip_prefix("#if").filter(|r| {
                    r.starts_with(char::is_whitespace) || r.starts_with('(')
                }) {
                    out.push_str(&internal_comment("IF", cond.trim()));
                } else if let Some(cond) = trimmed.strip_prefix(":else if").filter(|r| {
                    r.starts_with(char::is_whitespace) || r.starts_with('(')
                }) {
                    out.push_str(&internal_comment("ELSEIF", cond.trim()));
                } else if trimmed == ":else" {
                    out.push_str(&internal_comment("ELSE", ""));
                } else if trimmed == "/if" {
                    out.push_str(&internal_comment("ENDIF", ""));
                } else if let Some(header) = trimmed.strip_prefix("#each").filter(|r| {
                    r.starts_with(char::is_whitespace)
                }) {
                    out.push_str(&internal_comment("EACH", header.trim()));
                } else if trimmed == "/each" {
                    out.push_str(&internal_comment("ENDEACH", ""));
                } else if html_convert::rust_member_expr(trimmed).is_some() {
                    out.push_str(&internal_comment("EXPR", trimmed));
                } else {
                    out.push_str(&comment_placeholder("expr", &expr));
                }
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

fn capture_parens(chars: &[char], pos: usize) -> (String, usize) {
    let mut depth = 0usize;
    let mut i = pos;
    while i < chars.len() {
        match chars[i] {
            '\'' | '"' | '`' => {
                i = skip_quoted(chars, i, chars[i]);
                continue;
            }
            '(' => depth += 1,
            ')' => {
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

fn is_html_bool_attr(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "disabled"
            | "checked"
            | "readonly"
            | "required"
            | "hidden"
            | "open"
            | "selected"
            | "multiple"
            | "autofocus"
    )
}

fn is_dynamic_value_attr(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "value" | "href" | "src" | "title" | "alt" | "placeholder" | "id" | "name" | "type"
    )
}

fn escape_attr_val(raw: &str) -> String {
    raw.replace('&', "&amp;").replace('"', "&quot;")
}

fn rewrite_tag(chars: &[char], start: usize, format: SfcFormat) -> Option<(String, usize)> {
    let mut pos = start + 1;
    let closing = chars.get(pos) == Some(&'/');
    if closing {
        pos += 1;
    }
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
        let end = find_subslice(chars, pos, ">")
            .map(|i| i + 1)
            .unwrap_or(chars.len());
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
        if format != SfcFormat::Vue && chars[pos] == '{' {
            let (expr, next) = capture_braces(chars, pos);
            let trimmed = expr.trim();
            if format == SfcFormat::Svelte && is_html_bool_attr(trimmed) {
                kept_attrs.push(format!(
                    "{INTERNAL_ATTR_PREFIX}bool-{}=\"{}\"",
                    trimmed.to_ascii_lowercase(),
                    escape_attr_val(trimmed)
                ));
            } else if format == SfcFormat::Svelte
                && is_dynamic_value_attr(trimmed)
                && html_convert::rust_member_expr(trimmed).is_some()
            {
                kept_attrs.push(format!(
                    "{INTERNAL_ATTR_PREFIX}val-{}=\"{}\"",
                    trimmed.to_ascii_lowercase(),
                    escape_attr_val(trimmed)
                ));
            } else {
                directives.push(format!("{{{}}}", placeholder_text(&expr)));
            }
            pos = next;
            continue;
        }
        let attr_start = pos;
        while pos < chars.len()
            && !chars[pos].is_whitespace()
            && !matches!(chars[pos], '=' | '/' | '>')
        {
            pos += 1;
        }
        if pos == attr_start {
            pos += 1;
            continue;
        }
        let name: String = chars[attr_start..pos].iter().collect();
        while pos < chars.len() && chars[pos].is_whitespace() {
            pos += 1;
        }
        let mut value: Option<String> = None;
        let mut is_brace_expr = false;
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
                    value = Some(expr);
                    is_brace_expr = true;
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

        let lower_name = name.to_ascii_lowercase();
        if lower_name.starts_with(INTERNAL_ATTR_PREFIX) {
            directives.push(format!("{name} (reserved prefix)"));
            continue;
        }

        let is_raw_html_directive = (format == SfcFormat::Vue && lower_name == "v-html")
            || (format == SfcFormat::Astro && lower_name == "set:html");
        if is_raw_html_directive {
            let clean_name = sanitize_attr_name(&name);
            kept_attrs.push(format!("{clean_name}=\"\""));
            continue;
        }

        if format == SfcFormat::Vue {
            if lower_name == "v-if" {
                if let Some(v) = &value {
                    kept_attrs.push(format!(
                        "{INTERNAL_ATTR_PREFIX}vif=\"{}\"",
                        escape_attr_val(v.trim())
                    ));
                    continue;
                }
            } else if lower_name == "v-else-if" {
                if let Some(v) = &value {
                    kept_attrs.push(format!(
                        "{INTERNAL_ATTR_PREFIX}velseif=\"{}\"",
                        escape_attr_val(v.trim())
                    ));
                    continue;
                }
            } else if lower_name == "v-else" {
                kept_attrs.push(format!("{INTERNAL_ATTR_PREFIX}velse=\"\""));
                continue;
            } else if lower_name == "v-for" {
                if let Some(v) = &value {
                    kept_attrs.push(format!(
                        "{INTERNAL_ATTR_PREFIX}vfor=\"{}\"",
                        escape_attr_val(v.trim())
                    ));
                    continue;
                }
            } else if let Some(ev_raw) = name
                .strip_prefix('@')
                .or_else(|| name.strip_prefix("v-on:"))
            {
                let ev = ev_raw.split('.').next().unwrap_or("").trim();
                let clean_ev = sanitize_attr_name(&ev.to_ascii_lowercase());
                if !clean_ev.is_empty() && clean_ev != "data-rustport-attr" {
                    let body = value.as_deref().unwrap_or("").trim();
                    kept_attrs.push(format!(
                        "{INTERNAL_ATTR_PREFIX}handler-{clean_ev}=\"{}\"",
                        escape_attr_val(body)
                    ));
                    continue;
                }
            } else if let Some(bound_raw) = name
                .strip_prefix(':')
                .or_else(|| name.strip_prefix("v-bind:"))
            {
                let bound = bound_raw.split('.').next().unwrap_or("").trim();
                let bound_lower = bound.to_ascii_lowercase();
                if let Some(v) = &value {
                    let expr = v.trim();
                    if bound_lower == "key" {
                        kept_attrs.push(format!(
                            "{INTERNAL_ATTR_PREFIX}key=\"{}\"",
                            escape_attr_val(expr)
                        ));
                        continue;
                    } else if bound_lower == "class" && parse_vue_cond_class(expr).is_some() {
                        kept_attrs.push(format!(
                            "{INTERNAL_ATTR_PREFIX}vclass=\"{}\"",
                            escape_attr_val(expr)
                        ));
                        continue;
                    } else if is_html_bool_attr(&bound_lower) {
                        kept_attrs.push(format!(
                            "{INTERNAL_ATTR_PREFIX}bool-{bound_lower}=\"{}\"",
                            escape_attr_val(expr)
                        ));
                        continue;
                    } else if is_dynamic_value_attr(&bound_lower)
                        && html_convert::rust_member_expr(expr).is_some()
                    {
                        kept_attrs.push(format!(
                            "{INTERNAL_ATTR_PREFIX}val-{bound_lower}=\"{}\"",
                            escape_attr_val(expr)
                        ));
                        continue;
                    }
                }
            }
        }

        if format == SfcFormat::Svelte {
            if let Some(ev_raw) = lower_name.strip_prefix("on:") {
                let ev = ev_raw.split('|').next().unwrap_or("").trim();
                let clean_ev = sanitize_attr_name(ev);
                if !clean_ev.is_empty() && clean_ev != "data-rustport-attr" {
                    let body = value.as_deref().unwrap_or("").trim();
                    kept_attrs.push(format!(
                        "{INTERNAL_ATTR_PREFIX}handler-{clean_ev}=\"{}\"",
                        escape_attr_val(body)
                    ));
                    continue;
                }
            } else if is_brace_expr && lower_name.starts_with("on") && lower_name.len() > 2 {
                let ev = &lower_name[2..];
                if ev.chars().all(|c| c.is_ascii_alphabetic()) {
                    let body = value.as_deref().unwrap_or("").trim();
                    kept_attrs.push(format!(
                        "{INTERNAL_ATTR_PREFIX}handler-{ev}=\"{}\"",
                        escape_attr_val(body)
                    ));
                    continue;
                }
            } else if let Some(cls_name) = name.strip_prefix("class:") {
                let cls_clean = cls_name.trim();
                if !cls_clean.is_empty()
                    && cls_clean
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                {
                    let cond = value.as_deref().unwrap_or(cls_clean).trim();
                    kept_attrs.push(format!(
                        "{INTERNAL_ATTR_PREFIX}sclass-{cls_clean}=\"{}\"",
                        escape_attr_val(cond)
                    ));
                    continue;
                }
            } else if is_brace_expr {
                if let Some(v) = &value {
                    let expr = v.trim();
                    if is_html_bool_attr(&lower_name) {
                        kept_attrs.push(format!(
                            "{INTERNAL_ATTR_PREFIX}bool-{lower_name}=\"{}\"",
                            escape_attr_val(expr)
                        ));
                        continue;
                    } else if is_dynamic_value_attr(&lower_name)
                        && html_convert::rust_member_expr(expr).is_some()
                    {
                        kept_attrs.push(format!(
                            "{INTERNAL_ATTR_PREFIX}val-{lower_name}=\"{}\"",
                            escape_attr_val(expr)
                        ));
                        continue;
                    }
                }
            }
        }

        if is_directive_attr(&name, format) {
            match &value {
                Some(v) => directives.push(format!("{name}=\"{}\"", placeholder_text(v))),
                None => directives.push(name.clone()),
            }
        } else {
            let clean_name = sanitize_attr_name(&name);
            match value {
                Some(v) => {
                    let v = if is_brace_expr {
                        format!("rustport-expr: {}", placeholder_text(&v))
                    } else {
                        substitute_expr_segments(&v, format)
                    };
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
        html.push_str(&comment_placeholder(
            "sfc",
            &format!("<{tag}> {}", directives.join(" ")),
        ));
    }
    Some((html, pos))
}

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

// ---------------------------------------------------------------------------
// Stage B: Semantic AST Lowering (`parse_nodes` -> `Node::Conditional`/`List`/...)
// ---------------------------------------------------------------------------

enum SfcTagMarker<'a> {
    Expr(&'a str),
    Children,
    If(&'a str),
    ElseIf(&'a str),
    Else,
    EndIf,
    Each(&'a str),
    EndEach,
}

fn parse_internal_comment(text: &str) -> Option<SfcTagMarker<'_>> {
    let trimmed = text.trim();
    let rest = trimmed.strip_prefix(INTERNAL_COMMENT_PREFIX)?;
    let (kind, payload) = rest.split_once(':')?;
    match kind {
        "EXPR" => Some(SfcTagMarker::Expr(payload.trim())),
        "CHILDREN" => Some(SfcTagMarker::Children),
        "IF" => Some(SfcTagMarker::If(payload.trim())),
        "ELSEIF" => Some(SfcTagMarker::ElseIf(payload.trim())),
        "ELSE" => Some(SfcTagMarker::Else),
        "ENDIF" => Some(SfcTagMarker::EndIf),
        "EACH" => Some(SfcTagMarker::Each(payload.trim())),
        "ENDEACH" => Some(SfcTagMarker::EndEach),
        _ => None,
    }
}

fn transform_sfc_nodes(nodes: Vec<Node>, format: SfcFormat, depth: usize) -> Vec<Node> {
    if depth >= MAX_SFC_DEPTH {
        return nodes;
    }
    let lowered = match format {
        SfcFormat::Svelte => lower_svelte_blocks(&nodes, depth),
        SfcFormat::Vue => lower_vue_siblings(nodes, depth),
        SfcFormat::Astro => nodes,
    };
    lowered
        .into_iter()
        .map(|node| lower_single_node(node, format, depth))
        .collect()
}

fn lower_single_node(node: Node, format: SfcFormat, depth: usize) -> Node {
    match node {
        Node::Comment(ref text) => match parse_internal_comment(text) {
            Some(SfcTagMarker::Expr(e)) => Node::Expr(e.to_string()),
            Some(SfcTagMarker::Children) => Node::Children,
            Some(_) => Node::Comment(format!(
                "rustport-sfc: unmatched block {}",
                placeholder_text(text)
            )),
            None => node,
        },
        Node::Element {
            tag,
            attrs,
            children,
            self_closing,
        } => {
            if format != SfcFormat::Astro
                && tag.eq_ignore_ascii_case("slot")
                && attrs.is_empty()
                && children.is_empty()
            {
                return Node::Children;
            }
            let children = transform_sfc_nodes(children, format, depth + 1);
            let attrs = lower_element_attrs(attrs);
            Node::Element {
                tag,
                attrs,
                children,
                self_closing,
            }
        }
        Node::Conditional { cond, then, else_ } => Node::Conditional {
            cond,
            then: transform_sfc_nodes(then, format, depth + 1),
            else_: transform_sfc_nodes(else_, format, depth + 1),
        },
        Node::List {
            collection,
            item,
            index,
            key,
            body,
        } => Node::List {
            collection,
            item,
            index,
            key,
            body: transform_sfc_nodes(body, format, depth + 1),
        },
        Node::Fragment(children) => Node::Fragment(transform_sfc_nodes(children, format, depth + 1)),
        other => other,
    }
}


fn sfc_event_to_jsx_attr(ev: &str) -> String {
    match ev {
        "dblclick" => "onDoubleClick".to_string(),
        "keydown" => "onKeyDown".to_string(),
        "keyup" => "onKeyUp".to_string(),
        "keypress" => "onKeyPress".to_string(),
        "mouseenter" => "onMouseEnter".to_string(),
        "mouseleave" => "onMouseLeave".to_string(),
        "mousedown" => "onMouseDown".to_string(),
        "mouseup" => "onMouseUp".to_string(),
        "mousemove" => "onMouseMove".to_string(),
        "mouseover" => "onMouseOver".to_string(),
        "mouseout" => "onMouseOut".to_string(),
        "focusin" => "onFocusIn".to_string(),
        "focusout" => "onFocusOut".to_string(),
        "contextmenu" => "onContextMenu".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("on{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => "onEvent".to_string(),
            }
        }
    }
}

fn lower_element_attrs(attrs: Vec<(String, Option<String>)>) -> Vec<(String, Option<String>)> {
    let mut out = Vec::with_capacity(attrs.len());
    for (name, val) in attrs {
        let lower = name.to_ascii_lowercase();
        if let Some(ev) = lower.strip_prefix("data-rp-handler-") {
            let body = val.unwrap_or_default();
            out.push((sfc_event_to_jsx_attr(ev), Some(format!("{HANDLER_SENTINEL}{body}"))));
        } else if lower == "data-rp-key" {
            let expr = val.unwrap_or_default();
            out.push(("key".to_string(), Some(format!("{KEY_SENTINEL}{expr}"))));
        } else if lower == "data-rp-vclass" {
            let expr = val.unwrap_or_default();
            if let Some((cond, then_c, else_c)) = parse_vue_cond_class(&expr) {
                out.push((
                    "class".to_string(),
                    Some(format!(
                        "{COND_CLASS_SENTINEL}{cond}\u{3}{then_c}\u{3}{else_c}\u{3}{expr}"
                    )),
                ));
            }
        } else if let Some(cls) = name.strip_prefix("data-rp-sclass-") {
            let cond = val.unwrap_or_else(|| cls.to_string());
            out.push((
                "class".to_string(),
                Some(format!(
                    "{COND_CLASS_SENTINEL}{cond}\u{3}{cls}\u{3}\u{3}class:{cls}={{{cond}}}"
                )),
            ));
        } else if let Some(attr) = lower.strip_prefix("data-rp-bool-") {
            let expr = val.unwrap_or_default();
            out.push((attr.to_string(), Some(format!("{BOOL_EXPR_SENTINEL}{expr}"))));
        } else if let Some(attr) = lower.strip_prefix("data-rp-val-") {
            let expr = val.unwrap_or_default();
            out.push((attr.to_string(), Some(format!("{VALUE_EXPR_SENTINEL}{expr}"))));
        } else if lower.starts_with(INTERNAL_ATTR_PREFIX) {
            // Structural attrs already handled.
        } else {
            out.push((name, val));
        }
    }
    // If an element has both a static `class="..."` and a conditional class
    // (`class:active={cond}` or `:class`), merge the static classes into both
    // branches so Dioxus/Leptos/Yew never receive duplicate `class` attributes.
    let static_class_idx = out.iter().position(|(k, v)| {
        k.eq_ignore_ascii_case("class")
            && v.as_deref().is_some_and(|s| !s.starts_with(COND_CLASS_SENTINEL))
    });
    let cond_class_idx = out.iter().position(|(k, v)| {
        k.eq_ignore_ascii_case("class")
            && v.as_deref().is_some_and(|s| s.starts_with(COND_CLASS_SENTINEL))
    });
    if let (Some(s_idx), Some(c_idx)) = (static_class_idx, cond_class_idx) {
        let base = out[s_idx].1.clone().unwrap_or_default();
        let base = base.trim();
        if !base.is_empty() {
            if let Some(raw_cond) = out[c_idx].1.as_deref() {
                if let Some(payload) = raw_cond.strip_prefix(COND_CLASS_SENTINEL) {
                    let parts: Vec<&str> = payload.splitn(4, '\u{3}').collect();
                    if parts.len() == 4 {
                        let then_merged = if parts[1].is_empty() {
                            base.to_string()
                        } else {
                            format!("{base} {}", parts[1])
                        };
                        let else_merged = if parts[2].is_empty() {
                            base.to_string()
                        } else {
                            format!("{base} {}", parts[2])
                        };
                        out[c_idx].1 = Some(format!(
                            "{COND_CLASS_SENTINEL}{}\u{3}{then_merged}\u{3}{else_merged}\u{3}{}",
                            parts[0], parts[3]
                        ));
                        out.remove(s_idx);
                    }
                }
            }
        }
    }
    out
}

fn lower_vue_siblings(nodes: Vec<Node>, depth: usize) -> Vec<Node> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < nodes.len() {
        if let Some(cond) = take_vue_attr(&nodes[i], "data-rp-vif") {
            let then_branch = wrap_vue_element_without(nodes[i].clone(), "data-rp-vif", depth);
            let mut branches: Vec<(Option<String>, Vec<Node>)> = vec![(Some(cond), then_branch)];
            i += 1;
            loop {
                let mut look = i;
                while look < nodes.len() && is_whitespace_text(&nodes[look]) {
                    look += 1;
                }
                if look >= nodes.len() {
                    break;
                }
                if let Some(econd) = take_vue_attr(&nodes[look], "data-rp-velseif") {
                    let b = wrap_vue_element_without(nodes[look].clone(), "data-rp-velseif", depth);
                    branches.push((Some(econd), b));
                    i = look + 1;
                } else if has_vue_attr(&nodes[look], "data-rp-velse") {
                    let b = wrap_vue_element_without(nodes[look].clone(), "data-rp-velse", depth);
                    branches.push((None, b));
                    i = look + 1;
                    break;
                } else {
                    break;
                }
            }
            out.push(build_conditional_chain(branches));
            continue;
        }
        if let Some(vfor) = take_vue_attr(&nodes[i], "data-rp-vfor") {
            out.push(build_vue_list(nodes[i].clone(), &vfor, depth));
            i += 1;
            continue;
        }
        out.push(nodes[i].clone());
        i += 1;
    }
    out
}

fn wrap_vue_element_without(node: Node, remove_attr: &str, depth: usize) -> Vec<Node> {
    let Node::Element {
        tag,
        mut attrs,
        children,
        self_closing,
    } = node
    else {
        return vec![node];
    };
    attrs.retain(|(k, _)| !k.eq_ignore_ascii_case(remove_attr));
    let cleaned = Node::Element {
        tag: tag.clone(),
        attrs,
        children,
        self_closing,
    };
    if let Some(vfor) = take_vue_attr(&cleaned, "data-rp-vfor") {
        return vec![build_vue_list(cleaned, &vfor, depth)];
    }
    if tag.eq_ignore_ascii_case("template") {
        if let Node::Element { children, .. } = cleaned {
            return transform_sfc_nodes(children, SfcFormat::Vue, depth + 1);
        }
    }
    vec![cleaned]
}

fn build_vue_list(node: Node, vfor: &str, depth: usize) -> Node {
    let Node::Element {
        tag,
        mut attrs,
        children,
        self_closing,
    } = node
    else {
        return node;
    };
    attrs.retain(|(k, _)| !k.eq_ignore_ascii_case("data-rp-vfor"));
    let mut key_expr = None;
    attrs.retain(|(k, v)| {
        if k.eq_ignore_ascii_case("data-rp-key") {
            key_expr = v.clone();
            false
        } else {
            true
        }
    });
    let Some((item, index, collection)) = parse_vue_vfor(vfor) else {
        let mut fallback_children = children;
        fallback_children.insert(0, Node::Comment(format!("rustport-sfc: v-for={vfor:?}")));
        return Node::Element {
            tag,
            attrs,
            children: fallback_children,
            self_closing,
        };
    };
    let body = if tag.eq_ignore_ascii_case("template") {
        transform_sfc_nodes(children, SfcFormat::Vue, depth + 1)
    } else {
        vec![Node::Element {
            tag,
            attrs,
            children,
            self_closing,
        }]
    };
    Node::List {
        collection,
        item,
        index,
        key: key_expr,
        body,
    }
}

fn parse_vue_vfor(raw: &str) -> Option<(String, Option<String>, String)> {
    let trimmed = raw.trim();
    let (lhs, rhs) = trimmed
        .split_once(" in ")
        .or_else(|| trimmed.split_once(" of "))?;
    let collection = rhs.trim().to_string();
    if collection.is_empty() {
        return None;
    }
    let lhs = lhs.trim();
    let inner = lhs
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(lhs)
        .trim();
    let mut parts = inner.split(',');
    let item = parts.next()?.trim().to_string();
    if item.is_empty() {
        return None;
    }
    let index = parts
        .next()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some((item, index, collection))
}

fn lower_svelte_blocks(nodes: &[Node], depth: usize) -> Vec<Node> {
    let mut idx = 0usize;
    parse_svelte_seq(nodes, &mut idx, depth, false)
}

fn parse_svelte_seq(
    nodes: &[Node],
    idx: &mut usize,
    depth: usize,
    stop_at_block_end: bool,
) -> Vec<Node> {
    let mut out = Vec::new();
    while *idx < nodes.len() {
        if let Node::Comment(ref text) = nodes[*idx] {
            match parse_internal_comment(text) {
                Some(SfcTagMarker::ElseIf(_))
                | Some(SfcTagMarker::Else)
                | Some(SfcTagMarker::EndIf)
                | Some(SfcTagMarker::EndEach)
                    if stop_at_block_end =>
                {
                    break;
                }
                Some(SfcTagMarker::If(cond)) if depth < MAX_SFC_DEPTH => {
                    let cond = cond.to_string();
                    *idx += 1;
                    let then_nodes = parse_svelte_seq(nodes, idx, depth + 1, true);
                    let mut branches: Vec<(Option<String>, Vec<Node>)> =
                        vec![(Some(cond), then_nodes)];
                    while *idx < nodes.len() {
                        if let Node::Comment(ref t) = nodes[*idx] {
                            match parse_internal_comment(t) {
                                Some(SfcTagMarker::ElseIf(econd)) => {
                                    let econd = econd.to_string();
                                    *idx += 1;
                                    let b = parse_svelte_seq(nodes, idx, depth + 1, true);
                                    branches.push((Some(econd), b));
                                }
                                Some(SfcTagMarker::Else) => {
                                    *idx += 1;
                                    let b = parse_svelte_seq(nodes, idx, depth + 1, true);
                                    branches.push((None, b));
                                }
                                Some(SfcTagMarker::EndIf) => {
                                    *idx += 1;
                                    break;
                                }
                                _ => break,
                            }
                        } else {
                            break;
                        }
                    }
                    out.push(build_conditional_chain(branches));
                    continue;
                }
                Some(SfcTagMarker::Each(header)) if depth < MAX_SFC_DEPTH => {
                    let header = header.to_string();
                    *idx += 1;
                    let body = parse_svelte_seq(nodes, idx, depth + 1, true);
                    if let Some(Node::Comment(ref t)) = nodes.get(*idx) {
                        if matches!(parse_internal_comment(t), Some(SfcTagMarker::EndEach)) {
                            *idx += 1;
                        }
                    }
                    if let Some((collection, item, index, key)) = parse_svelte_each(&header) {
                        out.push(Node::List {
                            collection,
                            item,
                            index,
                            key,
                            body,
                        });
                    } else {
                        out.push(Node::Comment(format!(
                            "rustport-expr: #each {}",
                            placeholder_text(&header)
                        )));
                        out.extend(body);
                    }
                    continue;
                }
                _ => {}
            }
        }
        out.push(nodes[*idx].clone());
        *idx += 1;
    }
    out
}

fn parse_svelte_each(header: &str) -> Option<(String, String, Option<String>, Option<String>)> {
    let trimmed = header.trim();
    let (collection, rest) = trimmed.split_once(" as ")?;
    let collection = collection.trim().to_string();
    if collection.is_empty() {
        return None;
    }
    let rest = rest.trim();
    let (binding_part, key) = if rest.ends_with(')') {
        if let Some(open) = rest.rfind('(') {
            let k = rest[open + 1..rest.len() - 1].trim().to_string();
            let b = rest[..open].trim();
            (b, if k.is_empty() { None } else { Some(k) })
        } else {
            (rest, None)
        }
    } else {
        (rest, None)
    };
    let mut parts = binding_part.split(',');
    let item = parts.next()?.trim().to_string();
    if item.is_empty() {
        return None;
    }
    let index = parts
        .next()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some((collection, item, index, key))
}

fn build_conditional_chain(mut branches: Vec<(Option<String>, Vec<Node>)>) -> Node {
    let mut else_branch: Vec<Node> = Vec::new();
    if branches.last().is_some_and(|(c, _)| c.is_none()) {
        if let Some((_, body)) = branches.pop() {
            else_branch = body;
        }
    }
    let mut current: Option<Node> = None;
    for (cond_opt, then_body) in branches.into_iter().rev() {
        let cond = cond_opt.unwrap_or_else(|| "true".to_string());
        let else_nodes = match current {
            Some(next_cond) => vec![next_cond],
            None => std::mem::take(&mut else_branch),
        };
        current = Some(Node::Conditional {
            cond,
            then: then_body,
            else_: else_nodes,
        });
    }
    current.unwrap_or(Node::Fragment(else_branch))
}

fn take_vue_attr(node: &Node, attr_name: &str) -> Option<String> {
    if let Node::Element { attrs, .. } = node {
        for (k, v) in attrs {
            if k.eq_ignore_ascii_case(attr_name) {
                return v.clone();
            }
        }
    }
    None
}

fn has_vue_attr(node: &Node, attr_name: &str) -> bool {
    if let Node::Element { attrs, .. } = node {
        return attrs.iter().any(|(k, _)| k.eq_ignore_ascii_case(attr_name));
    }
    false
}

fn is_whitespace_text(node: &Node) -> bool {
    matches!(node, Node::Text(t) if t.trim().is_empty())
}

fn parse_vue_cond_class(raw: &str) -> Option<(String, String, String)> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        let inner = inner.trim();
        if !inner.contains(',') {
            if let Some((k, v)) = inner.split_once(':') {
                let cls = unquote_js_string(k.trim()).unwrap_or_else(|| k.trim().to_string());
                let cond = v.trim();
                if !cls.is_empty() && !cond.is_empty() {
                    return Some((cond.to_string(), cls, String::new()));
                }
            }
        }
    }
    let q_idx = trimmed.find('?')?;
    let cond = trimmed[..q_idx].trim();
    let rest = trimmed[q_idx + 1..].trim();
    let c_idx = rest.find(':')?;
    let then_str = unquote_js_string(rest[..c_idx].trim())?;
    let else_str = unquote_js_string(rest[c_idx + 1..].trim())?;
    if cond.is_empty() {
        return None;
    }
    Some((cond.to_string(), then_str, else_str))
}

fn unquote_js_string(s: &str) -> Option<String> {
    if s.len() >= 2
        && ((s.starts_with('\'') && s.ends_with('\''))
            || (s.starts_with('"') && s.ends_with('"')))
    {
        Some(s[1..s.len() - 1].to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vue_template_with_semantic_directives_and_script_setup() {
        let src = r#"<script setup lang="ts">
import { ref, computed } from 'vue';
const props = defineProps<{ title: string; disabled?: boolean }>();
const count = ref(0);
const doubled = computed(() => count.value * 2);
</script>
<template>
  <div class="card" v-if="ready" @click="go" :title="title">
    <h1>{{ title }}</h1>
    <button :disabled="disabled" :class="{ active: isActive }">Run</button>
    <input v-model="name" />
    <p v-for="item in items" :key="item.id">{{ item.name }}</p>
    <slot />
  </div>
  <div v-else><p>Loading...</p></div>
</template>
<style scoped>.card { color: red; }</style>"#;
        let out = convert_sfc(src, SfcFormat::Vue, HtmlTarget::DioxusRsx, "Card");
        assert!(out.contains("title: String"), "{out}");
        assert!(out.contains("disabled: bool"), "{out}");
        assert!(out.contains("children: Element"), "{out}");
        assert!(out.contains("let mut count = use_signal(|| 0);"), "{out}");
        assert!(out.contains("TODO port Vue computed doubled (dioxus use_memo)"), "{out}");
        assert!(out.contains("if ready {"), "{out}");
        assert!(out.contains("} else {"), "{out}");
        assert!(out.contains("for item in items {"), "{out}");
        assert!(out.contains("onclick: move |_|"), "{out}");
        assert!(out.contains("disabled: disabled"), "{out}");
        assert!(out.contains("if is_active { \"active\" } else { \"\" }"), "{out}");
        assert!(out.contains("{title}"), "{out}");
        assert!(out.contains("{item.name}"), "{out}");
        assert!(out.contains("v-model"), "{out}");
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
        assert!(out.contains("<Show when=move || ok>"), "{out}");
        assert!(!out.contains("<template"), "{out}");
    }

    #[test]
    fn svelte_static_and_conditional_class_merge_without_duplicate() {
        let src = r#"<script>let activeOrders = $state(4);</script>
<main class="dashboard-shell" class:active={activeOrders > 0}><p>Ok</p></main>"#;
        for (target, needle) in [
            (HtmlTarget::LeptosView, r#"class=move || if active_orders > 0 { "dashboard-shell active" } else { "dashboard-shell" }"#),
            (HtmlTarget::DioxusRsx, r#"class: if active_orders > 0 { "dashboard-shell active" } else { "dashboard-shell" }"#),
            (HtmlTarget::YewHtml, r#"class={if active_orders > 0 { "dashboard-shell active" } else { "dashboard-shell" }}"#),
        ] {
            let out = convert_sfc(src, SfcFormat::Svelte, target, "Dash");
            assert!(out.contains(needle), "missing merged class for {target:?}:\n{out}");
            assert_eq!(out.matches("class=").count() + out.matches("class:").count(), 1, "must not emit duplicate class attr:\n{out}");
        }
    }

    #[test]
    fn svelte_if_each_events_and_runes() {
        let src = r#"<script lang="ts">
let { heading, busy = false }: { heading: string; busy?: boolean } = $props();
let count = $state(0);
let doubled = $derived(count * 2);
</script>
<h1>{heading}</h1>
<button on:click={increment} class:active={count > 0} disabled={busy}>count {count}</button>
{#if count > 5}<p>big</p>{:else}<p>small</p>{/if}
{#each items as item, idx (item.id)}<li>{item.name}</li>{/each}
<style>button { color: blue; }</style>"#;
        let out = convert_sfc(src, SfcFormat::Svelte, HtmlTarget::DioxusRsx, "Counter");
        assert!(out.contains("heading: String"), "{out}");
        assert!(out.contains("busy: bool"), "{out}");
        assert!(out.contains("let mut count = use_signal(|| 0);"), "{out}");
        assert!(out.contains("TODO port Svelte $derived doubled (dioxus use_memo)"), "{out}");
        assert!(out.contains("onclick: move |_|"), "{out}");
        assert!(out.contains("if count > 0 { \"active\" } else { \"\" }"), "{out}");
        assert!(out.contains("disabled: busy"), "{out}");
        assert!(out.contains("if count > 5 {"), "{out}");
        assert!(out.contains("} else {"), "{out}");
        assert!(out.contains("for (idx, item) in items.into_iter().enumerate()"), "{out}");
        assert!(out.contains("\"big\"") && out.contains("\"small\""), "{out}");
        assert!(out.contains("<script> skipped"), "{out}");
        assert!(!out.contains("color: blue"), "{out}");
    }

    #[test]
    fn svelte_export_let_and_leptos_yew_targets() {
        let src = r#"<script lang="ts">
export let label: string;
export let disabled: boolean = false;
let open = $state(true);
</script>
<button onclick={() => open = !open} {disabled}>{label}</button>"#;

        let leptos = convert_sfc(src, SfcFormat::Svelte, HtmlTarget::LeptosView, "Toggle");
        assert!(leptos.contains("label: String"), "{leptos}");
        assert!(leptos.contains("#[prop(optional)] disabled: bool"), "{leptos}");
        assert!(leptos.contains("let (open, set_open) = signal(true);"), "{leptos}");
        assert!(leptos.contains("on:click=move |_|"), "{leptos}");
        assert!(leptos.contains("disabled=move || disabled"), "{leptos}");

        let yew = convert_sfc(src, SfcFormat::Svelte, HtmlTarget::YewHtml, "Toggle");
        assert!(yew.contains("pub label: String,"), "{yew}");
        assert!(yew.contains("pub disabled: bool,"), "{yew}");
        assert!(yew.contains("let open = use_state(|| true);"), "{yew}");
        assert!(yew.contains("onclick={Callback::from"), "{yew}");
        assert!(yew.contains("disabled={disabled}"), "{yew}");
    }

    #[test]
    fn sfc_forged_internal_tokens_are_neutralized() {
        let hostile_vue = r#"<template>
  <!-- __RP_SFC_EXPR__:panic!() -->
  <a data-rp-val-href="panic!()" href="javascript:alert(1)">Bad</a>
  <div v-html="untrusted"></div>
</template>"#;
        let out = convert_sfc(hostile_vue, SfcFormat::Vue, HtmlTarget::DioxusRsx, "Safe");
        assert!(!out.contains("panic!().clone()"), "{out}");
        assert!(out.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{out}");
        assert!(out.contains("SECURITY: raw HTML sink (v-html)"), "{out}");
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
}
