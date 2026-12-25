//! Backend HTTP route & endpoint extraction (Express, FastAPI, Flask, Go, Next.js API)
//! and starter `axum::Router` + async handler stub generation (`src/routes.rs`).

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::Path;

use crate::safety;
use crate::scanner::ProjectScan;

/// Upper bound on extracted backend routes to keep generated stubs and plans bounded.
const MAX_BACKEND_ROUTES: usize = 512;
/// Per-file byte cap when inspecting backend source files for route declarations.
const MAX_ROUTE_FILE_BYTES: u64 = 256 * 1024;
/// Cumulative byte cap across all inspected backend source files.
const MAX_TOTAL_ROUTE_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum tuple arity supported by `serde::Deserialize` for `axum::extract::Path<(...)>`.
const MAX_TUPLE_PARAMS: usize = 16;
/// Maximum lines buffered for a multi-line Python decorator or Next.js export block.
const MAX_MULTILINE_LOOKAHEAD: usize = 16;
/// Maximum raw byte length accepted for a single extracted route path.
const MAX_ROUTE_PATH_LEN: usize = 512;
/// Maximum dynamic parameter segments accepted in a single route path.
const MAX_ROUTE_PARAMS: usize = 32;
/// Maximum byte length for a generated Rust handler identifier base name.
const MAX_HANDLER_NAME_LEN: usize = 96;

/// Prefix-segment trie mirroring Axum 0.8 / `matchit` 0.8 routing invariants so
/// distinct routes sharing a dynamic prefix (e.g. `/users/{id}/posts` and
/// `/users/{user_id}/comments`) canonicalize to one parameter name instead of
/// panicking at router construction time.
#[derive(Default)]
struct RouteTrieNode {
    static_children: Vec<(String, RouteTrieNode)>,
    param_child: Option<(String, Box<RouteTrieNode>)>,
    catchall_name: Option<String>,
}

enum ResolvedSeg {
    Static(String),
    Param(String),
    CatchAll(String),
}

impl RouteTrieNode {
    fn canonicalize_and_insert(
        &mut self,
        axum_path: &str,
    ) -> Option<(String, Vec<String>)> {
        if axum_path == "/" {
            return Some(("/".to_string(), Vec::new()));
        }
        let segs: Vec<&str> = axum_path.split('/').filter(|s| !s.is_empty()).collect();

        // Phase 1: Read-only resolution & conflict validation (never mutates self on failure).
        let mut cursor: Option<&RouteTrieNode> = Some(&*self);
        let mut resolved: Vec<ResolvedSeg> = Vec::with_capacity(segs.len());
        let mut out_segs: Vec<String> = Vec::with_capacity(segs.len());
        let mut out_params: Vec<String> = Vec::new();
        let mut seen_params: HashSet<String> = HashSet::new();

        let last_idx = segs.len().saturating_sub(1);
        for (idx, seg) in segs.into_iter().enumerate() {
            if let Some(rest) = seg
                .strip_prefix("{*")
                .and_then(|s| s.strip_suffix('}'))
                .filter(|_| !seg.starts_with("{{"))
            {
                if idx != last_idx || rest.is_empty() || rest.contains('{') || rest.contains('}') {
                    return None;
                }
                if let Some(node) = cursor {
                    if node.param_child.is_some() {
                        return None;
                    }
                }
                let canon_name = cursor
                    .and_then(|n| n.catchall_name.as_deref())
                    .unwrap_or(rest)
                    .to_string();
                if !seen_params.insert(canon_name.clone()) {
                    return None;
                }
                out_params.push(canon_name.clone());
                out_segs.push(format!("{{*{canon_name}}}"));
                resolved.push(ResolvedSeg::CatchAll(canon_name));
                break;
            } else if let Some(param_name) = seg
                .strip_prefix('{')
                .and_then(|s| s.strip_suffix('}'))
                .filter(|_| !seg.starts_with("{{"))
            {
                if param_name.is_empty() || param_name.contains('{') || param_name.contains('}') {
                    return None;
                }
                if let Some(node) = cursor {
                    if node.catchall_name.is_some() {
                        return None;
                    }
                }
                let (canon_name, next_cursor) = match cursor.and_then(|n| n.param_child.as_ref()) {
                    Some((existing, child_box)) => (existing.clone(), Some(child_box.as_ref())),
                    None => (param_name.to_string(), None),
                };
                if !seen_params.insert(canon_name.clone()) {
                    return None;
                }
                out_params.push(canon_name.clone());
                out_segs.push(format!("{{{canon_name}}}"));
                resolved.push(ResolvedSeg::Param(canon_name));
                cursor = next_cursor;
            } else {
                let next_cursor = cursor.and_then(|n| {
                    n.static_children
                        .iter()
                        .find(|(k, _)| k == seg)
                        .map(|(_, child)| child)
                });
                out_segs.push(seg.to_string());
                resolved.push(ResolvedSeg::Static(seg.to_string()));
                cursor = next_cursor;
            }
        }

        // Phase 2: Commit validated route into trie.
        let mut node = self;
        for step in resolved {
            match step {
                ResolvedSeg::CatchAll(name) => {
                    if node.catchall_name.is_none() {
                        node.catchall_name = Some(name);
                    }
                    break;
                }
                ResolvedSeg::Param(name) => {
                    if node.param_child.is_none() {
                        node.param_child = Some((name, Box::new(RouteTrieNode::default())));
                    }
                    node = node.param_child.as_mut().unwrap().1.as_mut();
                }
                ResolvedSeg::Static(seg) => {
                    let pos = node.static_children.iter().position(|(k, _)| k == &seg);
                    let idx = match pos {
                        Some(i) => i,
                        None => {
                            node.static_children.push((seg, RouteTrieNode::default()));
                            node.static_children.len() - 1
                        }
                    };
                    node = &mut node.static_children[idx].1;
                }
            }
        }

        Some((format!("/{}", out_segs.join("/")), out_params))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BackendRoute {
    pub(crate) source_kind: &'static str,
    /// Uppercase HTTP method (`GET`, `POST`, `PUT`, `DELETE`, `PATCH`, `HEAD`, `OPTIONS`, `ANY`).
    pub(crate) method: &'static str,
    /// Normalized Axum 0.8 route path (e.g. `/users/{id}`, `/files/{*rest}`).
    pub(crate) axum_path: String,
    /// Structural path skeleton where `{name}` -> `{}` and `{*name}` -> `{*}`,
    /// used to prevent Axum 0.8 / `matchit` parameter-name conflict panics.
    pub(crate) skeleton: String,
    /// Original route path as written in the source (control & bidi chars stripped).
    pub(crate) raw_path: String,
    /// Sanitized Rust parameter names extracted from dynamic segments.
    pub(crate) params: Vec<String>,
    /// Source-relative file path (POSIX slashes).
    pub(crate) source_file: String,
    /// Unique snake_case Rust handler function name.
    pub(crate) handler_name: String,
}

#[derive(Debug, Clone)]
struct RawRoute {
    source_kind: &'static str,
    method: &'static str,
    raw_path: String,
}

/// Extract backend HTTP routes from scanned source files without following symlinks,
/// respecting `--only` filters, per-file caps, and the caller's remaining byte budget.
/// Returns `(routes, bytes_consumed)`.
pub(crate) fn extract_backend_routes<F>(
    scan: &ProjectScan,
    remaining_budget: u64,
    file_filter: F,
) -> (Vec<BackendRoute>, u64)
where
    F: Fn(&str) -> bool,
{
    let total_cap = remaining_budget.min(MAX_TOTAL_ROUTE_BYTES);
    let mut bytes_used: u64 = 0;
    let mut routes: Vec<BackendRoute> = Vec::new();
    // Deduplicate by (method, structural skeleton) so conflicting param names
    // on the same method & position (e.g. GET /users/:id vs GET /users/:userId)
    // do not register conflicting Axum routes.
    let mut seen_keys: Vec<(&'static str, String)> = Vec::new();
    // Canonical (axum_path, params) per structural skeleton so different methods
    // on structurally identical paths (e.g. GET /users/:id + POST /users/:userId)
    // merge cleanly onto one `.route("/users/{id}", ...)` call without matchit panic.
    let mut route_trie = RouteTrieNode::default();
    let mut used_handlers: HashSet<String> = HashSet::from(["api_router".to_string()]);

    let candidates = scan.code_files.iter().chain(scan.jsx_files.iter());

    for rel in candidates {
        if routes.len() >= MAX_BACKEND_ROUTES || bytes_used >= total_cap {
            break;
        }
        if !file_filter(rel) {
            continue;
        }
        let ext = Path::new(rel)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(
            ext.as_str(),
            "js" | "ts" | "mjs" | "cjs" | "jsx" | "tsx" | "py" | "go"
        ) {
            continue;
        }

        let src_path = scan.root.join(rel);
        let Ok(meta) = fs::symlink_metadata(&src_path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let remaining = total_cap.saturating_sub(bytes_used);
        let read_cap = remaining.min(MAX_ROUTE_FILE_BYTES);
        if read_cap == 0 {
            break;
        }
        let Ok(mut file) = safety::open_file_nofollow(&src_path) else {
            continue;
        };
        // Post-open fstat check closes TOCTOU swaps to FIFOs/devices.
        let Ok(open_meta) = file.metadata() else {
            continue;
        };
        if !open_meta.is_file() {
            continue;
        }
        let mut buf = Vec::new();
        if file
            .by_ref()
            .take(read_cap.saturating_add(1))
            .read_to_end(&mut buf)
            .is_err()
        {
            continue;
        }
        // Always debit actual bytes read so oversized files cannot bypass total_cap.
        bytes_used = bytes_used.saturating_add(buf.len() as u64);
        if buf.len() as u64 > read_cap {
            continue;
        }
        let Ok(source) = String::from_utf8(buf) else {
            continue;
        };

        let extracted = extract_routes_from_source(rel, &ext, &source);
        for raw in extracted {
            if routes.len() >= MAX_BACKEND_ROUTES {
                break;
            }
            if raw.raw_path.len() > MAX_ROUTE_PATH_LEN {
                continue;
            }
            let Some((raw_axum_path, raw_params)) = normalize_axum_path(&raw.raw_path) else {
                continue;
            };
            if raw_params.len() > MAX_ROUTE_PARAMS {
                continue;
            }
            let skeleton = route_skeleton(&raw_axum_path);
            let key = (raw.method, skeleton.clone());
            if seen_keys.contains(&key) {
                continue;
            }
            let Some((axum_path, params)) = route_trie.canonicalize_and_insert(&raw_axum_path)
            else {
                continue;
            };
            seen_keys.push(key);

            let base_handler = route_to_handler_name(raw.method, &axum_path);
            let handler_name = unique_handler(&base_handler, &mut used_handlers);

            routes.push(BackendRoute {
                source_kind: raw.source_kind,
                method: raw.method,
                axum_path,
                skeleton,
                raw_path: sanitize_single_line(&raw.raw_path),
                params,
                source_file: sanitize_single_line(&rel.replace('\\', "/")),
                handler_name,
            });
        }
    }

    routes.sort_by(|a, b| {
        a.axum_path
            .cmp(&b.axum_path)
            .then_with(|| method_rank(a.method).cmp(&method_rank(b.method)))
    });
    (routes, bytes_used)
}

fn extract_routes_from_source(rel: &str, ext: &str, source: &str) -> Vec<RawRoute> {
    let next_paths = parse_nextjs_api_route_paths(rel);
    if !next_paths.is_empty() {
        let methods = extract_nextjs_route_methods(source);
        if !methods.is_empty() {
            let mut out = Vec::new();
            for next_path in next_paths {
                for &method in &methods {
                    out.push(RawRoute {
                        source_kind: "Next.js API",
                        method,
                        raw_path: next_path.clone(),
                    });
                }
            }
            return out;
        }
    }

    match ext {
        "js" | "ts" | "mjs" | "cjs" | "jsx" | "tsx" => extract_express_routes(source),
        "py" => extract_python_routes(source),
        "go" => extract_go_routes(source),
        _ => Vec::new(),
    }
}

/// Match `app/**/route.{ts,tsx,js,jsx,mjs,cjs}` or `src/app/**/route.*`.
/// Returns 1 path for normal routes, or 2 paths (base + catch-all) for
/// Next.js optional catch-all `[[...slug]]` routes since `matchit` catch-alls
/// do not match empty segments.
fn parse_nextjs_api_route_paths(rel: &str) -> Vec<String> {
    let norm = rel.replace('\\', "/");
    let Some(rest) = norm
        .strip_prefix("app/")
        .or_else(|| norm.strip_prefix("src/app/"))
    else {
        return Vec::new();
    };
    let file = rest.rsplit('/').next().unwrap_or(rest);
    let is_route = matches!(
        file,
        "route.ts" | "route.tsx" | "route.js" | "route.jsx" | "route.mjs" | "route.cjs"
    );
    if !is_route {
        return Vec::new();
    }
    let dir = match rest.rfind('/') {
        Some(idx) => &rest[..idx],
        None => "",
    };
    if dir.split('/').any(|seg| seg.starts_with('_')) {
        return Vec::new();
    }
    let mut segments = Vec::new();
    for seg in dir.split('/').filter(|s| !s.is_empty()) {
        if seg.starts_with('(') && seg.ends_with(')') {
            continue;
        }
        segments.push(seg.to_string());
    }
    if segments.is_empty() {
        return vec!["/".to_string()];
    }
    let full = format!("/{}", segments.join("/"));
    let is_optional_catchall = segments
        .last()
        .map(|s| s.starts_with("[[...") && s.ends_with("]]"))
        .unwrap_or(false);
    if is_optional_catchall {
        let base = if segments.len() == 1 {
            "/".to_string()
        } else {
            format!("/{}", segments[..segments.len() - 1].join("/"))
        };
        vec![base, full]
    } else {
        vec![full]
    }
}

fn extract_nextjs_route_methods(source: &str) -> Vec<&'static str> {
    const METHODS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];
    let mut found = Vec::new();
    let lines: Vec<&str> = source.lines().collect();
    let mut idx = 0;

    while idx < lines.len() {
        let trimmed = lines[idx].trim();
        if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
            idx += 1;
            continue;
        }
        if !trimmed.starts_with("export ") && !trimmed.starts_with("export{") {
            idx += 1;
            continue;
        }
        // `export async function GET(...)`, `export function POST(...)`, `export const DELETE = ...`
        for &m in METHODS {
            let fn_pat = format!("function {m}");
            let const_pat = format!("const {m}");
            let let_pat = format!("let {m}");
            let var_pat = format!("var {m}");
            let matched = has_ident_token(trimmed, &fn_pat)
                || has_ident_token(trimmed, &const_pat)
                || has_ident_token(trimmed, &let_pat)
                || has_ident_token(trimmed, &var_pat);
            if matched && !found.contains(&m) {
                found.push(m);
            }
        }
        // `export { GET, POST }` (single-line or bounded multi-line; never function bodies)
        let is_export_list = trimmed
            .strip_prefix("export")
            .map(|r| r.trim_start().starts_with('{'))
            .unwrap_or(false);
        if is_export_list {
            let brace_start = trimmed.find('{').unwrap();
            let mut block = trimmed[brace_start + 1..].to_string();
            let mut look = 0;
            while !block.contains('}') && idx + 1 + look < lines.len() && look < MAX_MULTILINE_LOOKAHEAD {
                look += 1;
                block.push(' ');
                block.push_str(lines[idx + look].trim());
            }
            if let Some(brace_end) = block.find('}') {
                let inner = &block[..brace_end];
                for part in inner.split(',') {
                    let clean_part = strip_line_comment(part);
                    let sym = clean_part
                        .split(" as ")
                        .last()
                        .unwrap_or(clean_part)
                        .trim();
                    if let Some(&m) = METHODS.iter().find(|&&m| m == sym) {
                        if !found.contains(&m) {
                            found.push(m);
                        }
                    }
                }
            }
            idx += 1 + look;
            continue;
        }
        idx += 1;
    }
    found
}

fn has_ident_token(haystack: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(idx) = haystack[start..].find(needle) {
        let abs = start + idx;
        let before_ok = abs == 0
            || !haystack.as_bytes()[abs - 1].is_ascii_alphanumeric()
                && haystack.as_bytes()[abs - 1] != b'_';
        let after = abs + needle.len();
        let after_ok = after >= haystack.len()
            || !haystack.as_bytes()[after].is_ascii_alphanumeric()
                && haystack.as_bytes()[after] != b'_';
        if before_ok && after_ok {
            return true;
        }
        start = after;
    }
    false
}

/// Strip trailing `//` comment outside string literals on a single line (JS/TS rules).
pub(crate) fn strip_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
        } else if matches!(b, b'\'' | b'"' | b'`') {
            in_quote = Some(b);
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

/// Nesting cap for template-literal `${...}` tracking in best-effort route extraction.
const MAX_TPL_DEPTH: usize = 256;

/// Strip `//` line comments and multi-line/inline `/* ... */` block comments
/// while preserving single-line string/template literals and tracking multi-line
/// backtick strings (`in_backtick`) across lines. Set `backtick_escapes = true`
/// for JS/TS template literals (where `` \` `` is escaped and `${...}` interpolations
/// resume code scanning via `tpl_expr_stack`) and `false` for Go raw strings.
pub(crate) fn strip_c_comments_line(
    line: &str,
    in_block_comment: &mut bool,
    in_backtick: &mut bool,
    tpl_expr_stack: &mut Vec<usize>,
    backtick_escapes: bool,
) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut in_quote: Option<u8> = None;
    let mut backtick_start_out_len: Option<usize> = None;
    let mut escaped = false;
    let mut i = 0;

    while i < bytes.len() {
        if *in_block_comment {
            if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                *in_block_comment = false;
                out.push(' ');
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if *in_backtick {
            let Some(ch) = line.get(i..).and_then(|s| s.chars().next()) else { break; };
            if escaped {
                escaped = false;
            } else if ch == '\\' && backtick_escapes {
                escaped = true;
            } else if backtick_escapes && ch == '$' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                // Intentional best-effort cap: beyond MAX_TPL_DEPTH we stop pushing
                // frames to prevent unbounded stack growth on adversarial input.
                if tpl_expr_stack.len() < MAX_TPL_DEPTH {
                    tpl_expr_stack.push(0);
                }
                *in_backtick = false;
                out.push(' ');
                i += 2;
                continue;
            } else if ch == '`' {
                *in_backtick = false;
                out.push(' ');
            }
            i += ch.len_utf8();
            continue;
        }
        if let Some(q) = in_quote {
            let Some(ch) = line.get(i..).and_then(|s| s.chars().next()) else { break; };
            if escaped {
                out.push(ch);
                escaped = false;
            } else if ch == '\\' && (q != b'`' || backtick_escapes) {
                out.push(ch);
                escaped = true;
            } else if q == b'`'
                && backtick_escapes
                && ch == '$'
                && i + 1 < bytes.len()
                && bytes[i + 1] == b'{'
            {
                backtick_start_out_len = None;
                out.push_str("${");
                if tpl_expr_stack.len() < MAX_TPL_DEPTH {
                    tpl_expr_stack.push(0);
                }
                in_quote = None;
                i += 2;
                continue;
            } else if ch as u32 == q as u32 {
                out.push(ch);
                if q == b'`' {
                    backtick_start_out_len = None;
                }
                in_quote = None;
            } else {
                out.push(ch);
            }
            i += ch.len_utf8();
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'/' {
                break;
            }
            if bytes[i + 1] == b'*' {
                *in_block_comment = true;
                out.push(' ');
                i += 2;
                continue;
            }
        }
        let Some(ch) = line.get(i..).and_then(|s| s.chars().next()) else { break; };
        if backtick_escapes && !tpl_expr_stack.is_empty() {
            if ch == '{' {
                if let Some(top) = tpl_expr_stack.last_mut() {
                    *top += 1;
                }
            } else if ch == '}' {
                if let Some(top) = tpl_expr_stack.last_mut() {
                    if *top == 0 {
                        tpl_expr_stack.pop();
                        in_quote = Some(b'`');
                        out.push('}');
                        backtick_start_out_len = Some(out.len());
                        i += 1;
                        continue;
                    }
                    *top -= 1;
                }
            }
        }
        // Recognize single-quoted literals in both JS/TS strings and Go rune literals
        // so Go expressions like `ch == '"'` do not invert quote parity.
        let is_quote = matches!(bytes[i], b'\'' | b'"' | b'`');
        if is_quote {
            if bytes[i] == b'`' {
                backtick_start_out_len = Some(out.len());
            }
            in_quote = Some(bytes[i]);
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    if in_quote == Some(b'`') {
        if let Some(start) = backtick_start_out_len {
            out.truncate(start);
            out.push(' ');
        }
        *in_backtick = true;
    }
    out
}

/// Extract Express / Koa / Fastify / Hono style route calls:
/// `app.get('/users/:id', handler)`, `router.post("/items", ...)`.
/// Ignores dots inside string literals and after `//` comments.
fn extract_express_routes(source: &str) -> Vec<RawRoute> {
    let mut out = Vec::new();
    let mut in_block_comment = false;
    let mut in_backtick = false;
    let mut tpl_expr_stack = Vec::new();
    for raw_line in source.lines() {
        let cleaned = strip_c_comments_line(
            raw_line,
            &mut in_block_comment,
            &mut in_backtick,
            &mut tpl_expr_stack,
            true,
        );
        let line = cleaned.trim();
        if line.is_empty() {
            continue;
        }
        let bytes = line.as_bytes();
        let mut in_quote: Option<u8> = None;
        let mut escaped = false;
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = in_quote {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == q {
                    in_quote = None;
                }
                i += 1;
                continue;
            }
            if matches!(b, b'\'' | b'"' | b'`') {
                in_quote = Some(b);
                i += 1;
                continue;
            }
            if b == b'.' {
                let recv = read_ident_backwards(line, i);
                if is_express_receiver(recv) {
                    let (method_raw, after_method) = read_ident_forwards(line, i + 1);
                    if let Some(method) = normalize_express_method(method_raw) {
                        let rest = line[after_method..].trim_start();
                        if let Some(after_paren) = rest.strip_prefix('(') {
                            if let Some((path, _)) = parse_quoted_string(after_paren.trim_start()) {
                                if path.starts_with('/') {
                                    out.push(RawRoute {
                                        source_kind: "Express",
                                        method,
                                        raw_path: path,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            i += 1;
        }
    }
    out
}

fn is_express_receiver(ident: &str) -> bool {
    if ident.is_empty() {
        return false;
    }
    let lower = ident.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "app" | "router" | "server" | "fastify" | "hono" | "srv" | "r"
    ) || lower.ends_with("router")
        || lower.ends_with("app")
        || lower.ends_with("server")
}

fn normalize_express_method(raw: &str) -> Option<&'static str> {
    match raw {
        "get" => Some("GET"),
        "post" => Some("POST"),
        "put" => Some("PUT"),
        "delete" => Some("DELETE"),
        "patch" => Some("PATCH"),
        "head" => Some("HEAD"),
        "options" => Some("OPTIONS"),
        "all" => Some("ANY"),
        _ => None,
    }
}

/// Extract FastAPI (`@app.get(...)`, `@api.v1.router.post(...)`) and Flask
/// (`@app.route("/...", methods=["GET", "POST"])`, `@bp.get(...)`) decorators,
/// including `r"/..."`, `path="/..."`, and bounded multi-line decorators.
fn extract_python_routes(source: &str) -> Vec<RawRoute> {
    let is_flask_file = source.contains("from flask")
        || source.contains("import flask")
        || source.contains("Flask(")
        || source.contains("Blueprint(");
    let is_fastapi_file = source.contains("from fastapi")
        || source.contains("import fastapi")
        || source.contains("FastAPI(")
        || source.contains("APIRouter(");

    let mut out = Vec::new();
    let lines: Vec<&str> = source.lines().collect();
    let mut idx = 0;

    while idx < lines.len() {
        let trimmed = lines[idx].trim();
        let Some(after_at_start) = trimmed.strip_prefix('@') else {
            idx += 1;
            continue;
        };
        let mut combined = strip_python_comment(after_at_start).to_string();
        let mut look = 0;
        while combined.contains('(')
            && !has_balanced_parens(&combined)
            && idx + 1 + look < lines.len()
            && look < MAX_MULTILINE_LOOKAHEAD
        {
            look += 1;
            combined.push(' ');
            combined.push_str(strip_python_comment(lines[idx + look].trim()));
        }
        idx += 1 + look;

        let Some(paren_pos) = combined.find('(') else {
            continue;
        };
        let prefix = combined[..paren_pos].trim();
        let Some(dot) = prefix.rfind('.') else {
            continue;
        };
        let recv = prefix[..dot].trim();
        if recv.is_empty()
            || !recv
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
        {
            continue;
        }
        let method_raw = prefix[dot + 1..].trim();
        let mut args = combined[paren_pos + 1..].trim_start();
        // Support keyword `path="/users"` and raw string prefix `r"/users"` / `R"/users"`.
        if let Some(after_path_kw) = args.strip_prefix("path") {
            let trimmed_kw = after_path_kw.trim_start();
            if let Some(after_eq) = trimmed_kw.strip_prefix('=') {
                args = after_eq.trim_start();
            }
        }
        if (args.starts_with("r\"") || args.starts_with("r'") || args.starts_with("R\"") || args.starts_with("R'"))
            && args.len() > 1
        {
            args = &args[1..];
        }
        let Some((path, after_path)) = parse_quoted_string(args) else {
            continue;
        };
        if !path.starts_with('/') {
            continue;
        }

        if method_raw == "route" || method_raw == "api_route" {
            let methods = extract_python_methods_kwarg(after_path);
            let kind = if method_raw == "api_route" || (is_fastapi_file && !is_flask_file) {
                "FastAPI"
            } else {
                "Flask"
            };
            if methods.is_empty() {
                out.push(RawRoute {
                    source_kind: kind,
                    method: "GET",
                    raw_path: path,
                });
            } else {
                for m in methods {
                    out.push(RawRoute {
                        source_kind: kind,
                        method: m,
                        raw_path: path.clone(),
                    });
                }
            }
        } else if let Some(method) = normalize_python_method(method_raw) {
            let kind = if is_flask_file && !is_fastapi_file {
                "Flask"
            } else {
                "FastAPI"
            };
            out.push(RawRoute {
                source_kind: kind,
                method,
                raw_path: path,
            });
        }
    }
    out
}

fn strip_python_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                in_quote = None;
            }
        } else if matches!(b, b'\'' | b'"') {
            in_quote = Some(b);
        } else if b == b'#' {
            return line[..i].trim_end();
        }
    }
    line
}

fn has_balanced_parens(s: &str) -> bool {
    let mut depth: i32 = 0;
    let mut in_quote: Option<u8> = None;
    let mut escaped = false;
    let mut saw_open = false;
    for b in s.bytes() {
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
            b'\'' | b'"' => in_quote = Some(b),
            b'(' => {
                saw_open = true;
                depth += 1;
            }
            b')' => {
                depth -= 1;
                if saw_open && depth <= 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn normalize_python_method(raw: &str) -> Option<&'static str> {
    match raw {
        "get" => Some("GET"),
        "post" => Some("POST"),
        "put" => Some("PUT"),
        "delete" => Some("DELETE"),
        "patch" => Some("PATCH"),
        "head" => Some("HEAD"),
        "options" => Some("OPTIONS"),
        _ => None,
    }
}

fn extract_python_methods_kwarg(args_tail: &str) -> Vec<&'static str> {
    let Some(idx) = args_tail.find("methods") else {
        return Vec::new();
    };
    let tail = &args_tail[idx + "methods".len()..];
    let Some(eq) = tail.find('=') else {
        return Vec::new();
    };
    let after_eq = tail[eq + 1..].trim_start();
    let open = after_eq.as_bytes().first().copied();
    let close = match open {
        Some(b'[') => ']',
        Some(b'(') => ')',
        Some(b'{') => '}',
        _ => return Vec::new(),
    };
    let Some(end) = after_eq[1..].find(close) else {
        return Vec::new();
    };
    let list_body = &after_eq[1..1 + end];
    let mut methods = Vec::new();
    for item in list_body.split(',') {
        let clean = item
            .trim()
            .trim_matches(|c| c == '\'' || c == '"')
            .to_ascii_uppercase();
        if let Some(m) = normalize_http_method_upper(&clean) {
            if !methods.contains(&m) {
                methods.push(m);
            }
        }
    }
    methods
}

/// Extract Go `net/http` (`HandleFunc`), Gin/Echo (`GET`/`POST`/...), and Chi (`Get`/`Post`/...).
/// Skips string literals, trailing `//` comments, and known non-router receivers.
fn extract_go_routes(source: &str) -> Vec<RawRoute> {
    let mut out = Vec::new();
    let mut in_block_comment = false;
    let mut in_backtick = false;
    let mut tpl_expr_stack = Vec::new();
    for raw_line in source.lines() {
        let cleaned = strip_c_comments_line(
            raw_line,
            &mut in_block_comment,
            &mut in_backtick,
            &mut tpl_expr_stack,
            false,
        );
        let line = cleaned.trim();
        if line.is_empty() {
            continue;
        }
        let bytes = line.as_bytes();
        let mut in_quote: Option<u8> = None;
        let mut escaped = false;
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = in_quote {
                if escaped {
                    escaped = false;
                } else if b == b'\\' && q != b'`' {
                    escaped = true;
                } else if b == q {
                    in_quote = None;
                }
                i += 1;
                continue;
            }
            if matches!(b, b'\'' | b'"' | b'`') {
                in_quote = Some(b);
                i += 1;
                continue;
            }
            if b == b'.' {
                let recv = read_ident_backwards(line, i);
                if is_go_non_router_receiver(recv) {
                    i += 1;
                    continue;
                }
                let (method_raw, after_method) = read_ident_forwards(line, i + 1);
                let rest = line[after_method..].trim_start();
                if let Some(after_paren) = rest.strip_prefix('(') {
                    if method_raw == "HandleFunc" || method_raw == "Handle" {
                        if let Some((pattern, _)) = parse_go_string(after_paren.trim_start()) {
                            if let Some((m, path)) = split_go_pattern(&pattern) {
                                out.push(RawRoute {
                                    source_kind: "Go",
                                    method: m,
                                    raw_path: path,
                                });
                            }
                        }
                    } else if let Some(method) = normalize_go_method(method_raw) {
                        if let Some((path, _)) = parse_go_string(after_paren.trim_start()) {
                            if path.starts_with('/') {
                                out.push(RawRoute {
                                    source_kind: "Go",
                                    method,
                                    raw_path: path,
                                });
                            }
                        }
                    }
                }
            }
            i += 1;
        }
    }
    out
}

fn is_go_non_router_receiver(ident: &str) -> bool {
    if ident.is_empty() {
        return true;
    }
    let lower = ident.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "req"
            | "resp"
            | "res"
            | "header"
            | "headers"
            | "cache"
            | "cfg"
            | "config"
            | "env"
            | "db"
            | "ctx"
            | "url"
            | "q"
            | "query"
            | "values"
            | "client"
    )
}

fn normalize_go_method(raw: &str) -> Option<&'static str> {
    match raw {
        "GET" | "Get" => Some("GET"),
        "POST" | "Post" => Some("POST"),
        "PUT" | "Put" => Some("PUT"),
        "DELETE" | "Delete" => Some("DELETE"),
        "PATCH" | "Patch" => Some("PATCH"),
        "HEAD" | "Head" => Some("HEAD"),
        "OPTIONS" | "Options" => Some("OPTIONS"),
        "Any" | "ANY" => Some("ANY"),
        _ => None,
    }
}

/// Parse Go `HandleFunc` patterns, including Go 1.22+ `"GET /users/{id}"` syntax.
fn split_go_pattern(pattern: &str) -> Option<(&'static str, String)> {
    let trimmed = pattern.trim();
    if trimmed.starts_with('/') {
        return Some(("ANY", trimmed.to_string()));
    }
    let (head, tail) = trimmed.split_once(' ')?;
    let method = normalize_http_method_upper(head.trim())?;
    let path = tail.trim();
    if path.starts_with('/') {
        Some((method, path.to_string()))
    } else {
        None
    }
}

fn normalize_http_method_upper(s: &str) -> Option<&'static str> {
    match s {
        "GET" => Some("GET"),
        "POST" => Some("POST"),
        "PUT" => Some("PUT"),
        "DELETE" => Some("DELETE"),
        "PATCH" => Some("PATCH"),
        "HEAD" => Some("HEAD"),
        "OPTIONS" => Some("OPTIONS"),
        "ANY" => Some("ANY"),
        _ => None,
    }
}

pub(crate) fn read_ident_backwards(s: &str, dot_idx: usize) -> &str {
    let bytes = s.as_bytes();
    let mut start = dot_idx;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    &s[start..dot_idx]
}

pub(crate) fn read_ident_forwards(s: &str, start: usize) -> (&str, usize) {
    let bytes = s.as_bytes();
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
        end += 1;
    }
    (&s[start..end], end)
}

/// Parse a single-quoted, double-quoted, or simple backtick string literal at the start of `s`.
pub(crate) fn parse_quoted_string(s: &str) -> Option<(String, &str)> {
    parse_quoted_string_ex(s, true)
}

fn parse_quoted_string_ex(s: &str, backtick_escapes: bool) -> Option<(String, &str)> {
    let quote = s.as_bytes().first().copied()?;
    if !matches!(quote, b'\'' | b'"' | b'`') {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for (offset, ch) in s[1..].char_indices() {
        if escaped {
            out.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && (quote != b'`' || backtick_escapes) {
            escaped = true;
            continue;
        }
        if ch as u32 == quote as u32 {
            // Skip JS template literals containing `${...}` interpolation.
            if quote == b'`' && backtick_escapes && out.contains("${") {
                return None;
            }
            let tail = &s[1 + offset + ch.len_utf8()..];
            return Some((out, tail));
        }
        out.push(ch);
    }
    None
}

/// Parse a Go `"..."` or `` `...` `` string literal at the start of `s`.
fn parse_go_string(s: &str) -> Option<(String, &str)> {
    let first = s.as_bytes().first().copied()?;
    if !matches!(first, b'"' | b'`') {
        return None;
    }
    parse_quoted_string_ex(s, false)
}

/// Normalize Express (`:id`), Flask (`<int:id>`), FastAPI/Chi/Go (`{id}`, `{rest...}`),
/// and Next.js (`[id]`, `[...slug]`) path syntax into Axum 0.8 `{param}` / `{*rest}`.
///
/// Guarantees Axum 0.8 / `matchit` invariants:
/// - `{*rest}` catch-all wildcards only appear in the final segment (mid-path wildcards downgrade to `{rest}`).
/// - Literal `{` and `}` in static segments are escaped as `{{` and `}}`.
fn normalize_axum_path(raw: &str) -> Option<(String, Vec<String>)> {
    let clean = raw.split(['?', '#']).next().unwrap_or(raw).trim();
    let raw_segs: Vec<&str> = clean.split('/').filter(|s| !s.is_empty()).collect();
    let last_idx = raw_segs.len().saturating_sub(1);
    let mut segments: Vec<String> = Vec::with_capacity(raw_segs.len());
    let mut params: Vec<String> = Vec::new();
    let mut seen_params: HashSet<String> = HashSet::new();

    for (idx, seg) in raw_segs.iter().enumerate() {
        if params.len() > MAX_ROUTE_PARAMS {
            return None;
        }
        let is_last = idx == last_idx;
        let emit_wildcard = |name: &str, params: &mut Vec<String>, seen: &mut HashSet<String>| -> String {
            let p = unique_param(name, params, seen);
            if is_last {
                format!("{{*{p}}}")
            } else {
                format!("{{{p}}}")
            }
        };

        // Next.js catch-all `[[...slug]]` or `[...slug]`
        if let Some(inner) = seg
            .strip_prefix("[[...")
            .and_then(|s| s.strip_suffix("]]"))
            .or_else(|| seg.strip_prefix("[...").and_then(|s| s.strip_suffix(']')))
        {
            segments.push(emit_wildcard(inner, &mut params, &mut seen_params));
            continue;
        }
        // Next.js dynamic `[id]`
        if let Some(inner) = seg.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let p = unique_param(inner, &mut params, &mut seen_params);
            segments.push(format!("{{{p}}}"));
            continue;
        }
        // Flask `<converter:name>` or `<name>`
        if let Some(inner) = seg.strip_prefix('<').and_then(|s| s.strip_suffix('>')) {
            if let Some((conv, name)) = inner.split_once(':') {
                if conv.trim() == "path" {
                    segments.push(emit_wildcard(name, &mut params, &mut seen_params));
                } else {
                    let p = unique_param(name, &mut params, &mut seen_params);
                    segments.push(format!("{{{p}}}"));
                }
            } else {
                let p = unique_param(inner, &mut params, &mut seen_params);
                segments.push(format!("{{{p}}}"));
            }
            continue;
        }
        // FastAPI / Chi / Go 1.22 `{name}`, `{name:type}`, `{*rest}`, `{rest...}`
        if let Some(inner) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            if let Some(rest_name) = inner
                .strip_prefix('*')
                .or_else(|| inner.strip_suffix("..."))
            {
                segments.push(emit_wildcard(rest_name, &mut params, &mut seen_params));
            } else if let Some((name, kind)) = inner.split_once(':') {
                if kind.trim() == "path" {
                    segments.push(emit_wildcard(name, &mut params, &mut seen_params));
                } else {
                    let p = unique_param(name, &mut params, &mut seen_params);
                    segments.push(format!("{{{p}}}"));
                }
            } else {
                let p = unique_param(inner, &mut params, &mut seen_params);
                segments.push(format!("{{{p}}}"));
            }
            continue;
        }
        // Express / Gin / Echo `:id` (strip optional `?` or regex suffix)
        if let Some(rest) = seg.strip_prefix(':') {
            let raw_name = rest.split(['(', '?']).next().unwrap_or(rest);
            let p = unique_param(raw_name, &mut params, &mut seen_params);
            segments.push(format!("{{{p}}}"));
            continue;
        }
        // Express / Gin wildcard `*rest` or `*`
        if let Some(rest) = seg.strip_prefix('*') {
            let raw_name = if rest.is_empty() { "path" } else { rest };
            segments.push(emit_wildcard(raw_name, &mut params, &mut seen_params));
            continue;
        }
        segments.push(escape_static_segment(seg));
    }

    if params.len() > MAX_ROUTE_PARAMS {
        return None;
    }
    if segments.is_empty() {
        Some(("/".to_string(), params))
    } else {
        Some((format!("/{}", segments.join("/")), params))
    }
}

/// Escape literal `{` and `}` in static segments for `matchit` / Axum 0.8
/// and strip control/bidi characters.
fn escape_static_segment(seg: &str) -> String {
    let clean = sanitize_single_line(seg);
    let mut out = String::with_capacity(clean.len());
    for ch in clean.chars() {
        match ch {
            '{' => out.push_str("{{"),
            '}' => out.push_str("}}"),
            c => out.push(c),
        }
    }
    out
}

/// Replace dynamic parameter names with positional placeholders (`{}` / `{*}`)
/// so structurally identical routes with different parameter names group together.
fn route_skeleton(axum_path: &str) -> String {
    if axum_path == "/" {
        return "/".to_string();
    }
    let segs: Vec<String> = axum_path
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|seg| {
            if seg.starts_with("{*") && seg.ends_with('}') && !seg.starts_with("{{") {
                "{*}".to_string()
            } else if seg.starts_with('{') && seg.ends_with('}') && !seg.starts_with("{{") {
                "{}".to_string()
            } else {
                seg.to_string()
            }
        })
        .collect();
    format!("/{}", segs.join("/"))
}

fn unique_param(raw: &str, params: &mut Vec<String>, seen: &mut HashSet<String>) -> String {
    let base = safety::sanitize_ident(raw);
    let mut cand = base.clone();
    let mut n = 2usize;
    while !seen.insert(cand.clone()) {
        cand = format!("{base}_{n}");
        n += 1;
    }
    params.push(cand.clone());
    cand
}

fn route_to_handler_name(method: &str, axum_path: &str) -> String {
    let prefix = method.to_ascii_lowercase();
    if axum_path == "/" {
        return format!("{prefix}_root");
    }
    let mut parts = vec![prefix];
    for seg in axum_path.split('/').filter(|s| !s.is_empty()) {
        let cleaned = seg
            .trim_start_matches('{')
            .trim_end_matches('}')
            .trim_start_matches('*');
        let ident = safety::sanitize_ident(cleaned);
        parts.push(ident);
    }
    let mut full = safety::sanitize_ident(&parts.join("_"));
    if full.len() > MAX_HANDLER_NAME_LEN {
        let mut end = MAX_HANDLER_NAME_LEN;
        while end > 0 && !full.is_char_boundary(end) {
            end -= 1;
        }
        full.truncate(end);
        while full.ends_with('_') {
            full.pop();
        }
        if full.is_empty() {
            full = "route_handler".to_string();
        } else {
            // Re-run keyword/reserved-name guard after truncation.
            full = safety::sanitize_ident(&full);
        }
    }
    full
}

fn unique_handler(base: &str, used: &mut HashSet<String>) -> String {
    let mut cand = base.to_string();
    let mut n = 2usize;
    while !used.insert(cand.clone()) {
        cand = format!("{base}_{n}");
        n += 1;
    }
    cand
}

/// Rank `"ANY"` first (`0`) because Axum 0.8 `any(...)` is a free function only
/// and cannot be chained as `.any(...)` on a `MethodRouter`.
fn method_rank(method: &str) -> u8 {
    match method {
        "ANY" => 0,
        "GET" => 1,
        "POST" => 2,
        "PUT" => 3,
        "PATCH" => 4,
        "DELETE" => 5,
        "HEAD" => 6,
        "OPTIONS" => 7,
        _ => 8,
    }
}

fn axum_routing_fn(method: &str) -> &'static str {
    match method {
        "GET" => "get",
        "POST" => "post",
        "PUT" => "put",
        "DELETE" => "delete",
        "PATCH" => "patch",
        "HEAD" => "head",
        "OPTIONS" => "options",
        _ => "any",
    }
}

/// Strip ASCII/Unicode control chars, Trojan Source bidi overrides/isolates,
/// zero-width format chars, and Unicode line/paragraph separators.
pub(crate) fn sanitize_single_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if is_bidi_or_invisible(c) {
            continue;
        }
        if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

pub(crate) fn is_bidi_or_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Render a runnable Axum 0.8 `src/routes.rs` starter router and async handler stubs.
pub(crate) fn render_axum_router_stub(routes: &[BackendRoute]) -> Option<String> {
    if routes.is_empty() {
        return None;
    }

    let has_params = routes.iter().any(|r| !r.params.is_empty());

    // Group routes by structural skeleton (same canonical axum_path) and sort
    // each group by `method_rank` so `ANY` is always first (`any(...).get(...)`).
    let mut grouped: Vec<(&str, Vec<&BackendRoute>)> = Vec::new();
    for r in routes {
        if let Some((_, list)) = grouped.iter_mut().find(|(p, _)| *p == r.axum_path.as_str()) {
            list.push(r);
        } else {
            grouped.push((r.axum_path.as_str(), vec![r]));
        }
    }
    for (_, group) in &mut grouped {
        group.sort_by_key(|r| method_rank(r.method));
    }

    // Import ONLY the free routing constructors used at the head of each chain
    // so generated `src/routes.rs` has zero `unused_imports` warnings.
    let mut routing_imports: Vec<&'static str> = Vec::new();
    for (_, group) in &grouped {
        if let Some(first) = group.first() {
            let f = axum_routing_fn(first.method);
            if !routing_imports.contains(&f) {
                routing_imports.push(f);
            }
        }
    }
    routing_imports.sort_unstable();

    let mut out = String::from(
        "//! Starter Axum router and handler stubs generated by rustport.\n\
         //! Review each handler, add request/response types, and connect your app state.\n\n",
    );
    if has_params {
        out.push_str("use axum::extract::Path;\n");
    }
    if routing_imports.len() == 1 {
        out.push_str(&format!(
            "use axum::{{routing::{}, Router}};\n\n",
            routing_imports[0]
        ));
    } else {
        out.push_str(&format!(
            "use axum::{{routing::{{{}}}, Router}};\n\n",
            routing_imports.join(", ")
        ));
    }

    out.push_str("pub fn api_router() -> Router {\n");
    out.push_str("    Router::new()\n");
    for (path, group) in &grouped {
        let safe_path = safety::escape_rust_str(path);
        let chain = group
            .iter()
            .enumerate()
            .map(|(idx, r)| {
                let m = axum_routing_fn(r.method);
                if idx == 0 {
                    format!("{m}({})", r.handler_name)
                } else {
                    format!(".{m}({})", r.handler_name)
                }
            })
            .collect::<Vec<_>>()
            .join("");
        out.push_str(&format!("        .route(\"{safe_path}\", {chain})\n"));
    }
    out.push_str("}\n");

    for r in routes {
        let safe_src = sanitize_single_line(&r.source_file);
        let safe_raw = sanitize_single_line(&r.raw_path);
        let safe_label = safety::escape_rust_str(&format!("{} {}", r.method, r.axum_path));
        out.push_str(&format!(
            "\n// TODO: port {} {safe_raw} from {safe_src} ({})\n",
            r.method, r.source_kind
        ));
        match r.params.len() {
            0 => {
                out.push_str(&format!(
                    "pub async fn {}() -> &'static str {{\n    \"TODO: {safe_label}\"\n}}\n",
                    r.handler_name
                ));
            }
            1 => {
                let p = &r.params[0];
                out.push_str(&format!(
                    "pub async fn {}(Path(_{p}): Path<String>) -> &'static str {{\n    \"TODO: {safe_label}\"\n}}\n",
                    r.handler_name
                ));
            }
            n if n > MAX_TUPLE_PARAMS => {
                out.push_str(&format!(
                    "pub async fn {}(Path(_params): Path<Vec<(String, String)>>) -> &'static str {{\n    \"TODO: {safe_label}\"\n}}\n",
                    r.handler_name
                ));
            }
            _ => {
                let bindings = r
                    .params
                    .iter()
                    .map(|p| format!("_{p}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let types = vec!["String"; r.params.len()].join(", ");
                out.push_str(&format!(
                    "pub async fn {}(Path(({bindings})): Path<({types})>) -> &'static str {{\n    \"TODO: {safe_label}\"\n}}\n",
                    r.handler_name
                ));
            }
        }
    }

    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::SafetyLimits;
    use crate::scanner::scan_project;

    fn make_temp_dir(label: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("backend_routes_{label}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn extracts_express_routes_and_ignores_client_comments_and_strings() {
        let src = r#"
            const express = require('express');
            const app = express();
            const usersRouter = express.Router();
            app.get('/health', (req, res) => res.send('ok'));
            usersRouter.post("/users/:id/posts", createPost);
            usersRouter.delete('/users/:id', deleteUser);
            const msg = "call app.get('/fake-in-string')";
            const x = 1; // app.get('/fake-in-trailing-comment', h)
            axios.get('/external/api');
            headers.get('/not-a-route');
            map.get('key');
        "#;
        let routes = extract_express_routes(src);
        assert_eq!(routes.len(), 3);
        assert_eq!(routes[0].method, "GET");
        assert_eq!(routes[0].raw_path, "/health");
        assert_eq!(routes[1].method, "POST");
        assert_eq!(routes[1].raw_path, "/users/:id/posts");
        assert_eq!(routes[2].method, "DELETE");
        assert_eq!(routes[2].raw_path, "/users/:id");

        // Multi-line JS template literal containing `/*` and fake route must be ignored.
        let ml_js = "const doc = `\n/* fake block\napp.get('/fake-template', h)\n`;\napp.get('/real-after-template', h);\n";
        let ml_routes = extract_express_routes(ml_js);
        assert_eq!(ml_routes.len(), 1, "{ml_routes:?}");
        assert_eq!(ml_routes[0].raw_path, "/real-after-template");

        // Opening-line fake route, escaped backtick `\`` vs `\\``, and same-line trailing comment after close.
        let ml_js_edge = "const a = `app.get('/fake-open', h)\n\\`app.get('/fake-escaped', h)\n\\\\`; app.get(`/real-same-line`, h); // app.get('/fake-comment', h)\n";
        let edge_routes = extract_express_routes(ml_js_edge);
        assert_eq!(edge_routes.len(), 1, "{edge_routes:?}");
        assert_eq!(edge_routes[0].raw_path, "/real-same-line");

        // Single-line JS/TS template literal with `${...}` stays intact verbatim.
        let mut bc = false;
        let mut bt = false;
        let mut tpl_stack = Vec::new();
        let kept = strip_c_comments_line(
            "app.get(`/users/${id}`, h); // comment",
            &mut bc,
            &mut bt,
            &mut tpl_stack,
            true,
        );
        assert_eq!(kept.trim_end(), "app.get(`/users/${id}`, h);");
        assert!(!bc && !bt && tpl_stack.is_empty());

        // Unclosed template tail after `}` on a subsequent line must be truncated at EOL.
        let ml_tail = "const s = `outer ${
  x
} app.get('/fake-tail', h)
more`; app.get('/real-after-tail', h);
";
        let tail_routes = extract_express_routes(ml_tail);
        assert_eq!(tail_routes.len(), 1, "{tail_routes:?}");
        assert_eq!(tail_routes[0].raw_path, "/real-after-tail");

        // Deeply nested `${` must respect MAX_TPL_DEPTH on both inline and continuation paths.
        let deep = format!("const s = {}", "`${".repeat(MAX_TPL_DEPTH + 40));
        let mut bc_d = false;
        let mut bt_d = false;
        let mut stack_d = Vec::new();
        let _ = strip_c_comments_line(&deep, &mut bc_d, &mut bt_d, &mut stack_d, true);
        assert_eq!(stack_d.len(), MAX_TPL_DEPTH);

        let mut bt_cont = true;
        let _ = strip_c_comments_line("${", &mut bc_d, &mut bt_cont, &mut stack_d, true);
        assert_eq!(stack_d.len(), MAX_TPL_DEPTH);
        assert!(!bt_cont);

        // Multi-line Go raw string: opening-line fake route ignored, and `\`` closes raw string (Go has no escapes in backticks).
        let ml_go = "const sql = `r.GET(\"/fake-go-open\", h)\n/* comment\nr.GET(\"/fake-raw\", h)\n\\`\nr.GET(\"/real-after-raw\", h)\n";
        let go_routes = extract_go_routes(ml_go);
        assert_eq!(go_routes.len(), 1, "{go_routes:?}");
        assert_eq!(go_routes[0].raw_path, "/real-after-raw");
    }

    #[test]
    fn extracts_fastapi_and_flask_routes_incl_chained_multiline_raw_and_kwarg() {
        let fastapi = r#"
from fastapi import FastAPI
app = FastAPI()

@app.get(r"/items/{item_id}")
async def read_item(item_id: int):
    return {"item_id": item_id}

@api.v1.router.post(
    path="/items",
)
async def create_item():
    pass
"#;
        let fa = extract_python_routes(fastapi);
        assert_eq!(fa.len(), 2, "{fa:?}");
        assert_eq!(fa[0].source_kind, "FastAPI");
        assert_eq!(fa[0].method, "GET");
        assert_eq!(fa[0].raw_path, "/items/{item_id}");
        assert_eq!(fa[1].method, "POST");
        assert_eq!(fa[1].raw_path, "/items");

        let flask = r#"
from flask import Flask
app = Flask(__name__)

@app.route(
    "/users/<int:user_id>",
    methods=['get', 'DELETE'],
)
def user_detail(user_id):
    return str(user_id)

@bp.route("/about")
def about():
    return "about"
"#;
        let fl = extract_python_routes(flask);
        assert_eq!(fl.len(), 3, "{fl:?}");
        assert_eq!(fl[0].source_kind, "Flask");
        assert_eq!(fl[0].method, "GET");
        assert_eq!(fl[1].method, "DELETE");
        assert_eq!(fl[2].method, "GET");
        assert_eq!(fl[2].raw_path, "/about");
    }

    #[test]
    fn extracts_go_routes_and_filters_non_router_receivers() {
        let go_src = r#"
package main
func main() {
    http.HandleFunc("/healthz", healthHandler)
    mux.HandleFunc("POST /v1/orders/{id}", createOrder)
    mux.HandleFunc("GET /files/{rest...}", serveFiles)
    r.GET("/users/:id", getUser)
    e.Delete("/sessions/:token", logout)
    // Must NOT match non-router receivers or comments
    resp.Get("/not-a-route")
    header.Get("/not-a-route")
    cache.Get("/not-a-route")
    _ = "r.GET(\"/in-string\")" // r.POST("/in-comment")
}
"#;
        let routes = extract_go_routes(go_src);
        assert_eq!(routes.len(), 5, "{routes:?}");
        assert_eq!(routes[0].method, "ANY");
        assert_eq!(routes[1].method, "POST");
        assert_eq!(routes[2].raw_path, "/files/{rest...}");
        assert_eq!(routes[3].method, "GET");
        assert_eq!(routes[4].method, "DELETE");
    }

    #[test]
    fn extracts_nextjs_api_multiline_exports_and_optional_catchall() {
        let dir = make_temp_dir("nextjs_api_multi");
        let route_dir = dir.join("app/api/docs/[[...slug]]");
        fs::create_dir_all(&route_dir).unwrap();
        fs::write(
            route_dir.join("route.ts"),
            "export {\n  GET,\n  handler as POST,\n};\n",
        )
        .unwrap();

        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let (routes, bytes) = extract_backend_routes(&scan, 1024 * 1024, |_| true);
        assert!(bytes > 0);
        // Optional catch-all registers both `/api/docs` and `/api/docs/{*slug}` for GET & POST.
        assert_eq!(routes.len(), 4, "{routes:?}");
        assert!(routes.iter().any(|r| r.axum_path == "/api/docs" && r.method == "GET"));
        assert!(routes.iter().any(|r| r.axum_path == "/api/docs/{*slug}" && r.method == "POST"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalizes_axum_08_invariants_wildcards_braces_go122_and_injection() {
        // Mid-path wildcard downgrades to single-segment `{path}` so matchit does not panic.
        let (p_mid, params_mid) = normalize_axum_path("/mid/*/end").unwrap();
        assert_eq!(p_mid, "/mid/{path}/end");
        assert_eq!(params_mid, vec!["path"]);

        // Terminal Go 1.22 `{rest...}` becomes `{*rest}`.
        let (p_go, params_go) = normalize_axum_path("/files/{rest...}").unwrap();
        assert_eq!(p_go, "/files/{*rest}");
        assert_eq!(params_go, vec!["rest"]);

        // Literal `{` / `}` in static segments are doubled.
        let (p_brace, _) = normalize_axum_path("/v1/weird{foo/a}b").unwrap();
        assert_eq!(p_brace, "/v1/weird{{foo/a}}b");

        // Hostile code-injection payload in param name is sanitized to safe ASCII ident.
        let (p_inj, params_inj) = normalize_axum_path("/:x):(),a:String){/*p*/}//").unwrap();
        assert!(!p_inj.contains("String"));
        assert!(params_inj[0]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_'));
    }

    #[test]
    fn renders_any_first_merges_skeletons_caps_tuple_arity_and_strips_bidi() {
        let dir = make_temp_dir("axum_skeleton_any");
        fs::write(
            dir.join("server.js"),
            "const app = express();\n\
             app.get('/users/:id', a);\n\
             app.post('/users/:userId', b);\n\
             app.get('/x', c);\n\
             app.all('/x', d);\n\
             app.get('/:a/:b/:c/:d/:e/:f/:g/:h/:i/:j/:k/:l/:m/:n/:o/:p/:q', many);\n",
        )
        .unwrap();
        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let (routes, _) = extract_backend_routes(&scan, 1024 * 1024, |_| true);
        let stub = render_axum_router_stub(&routes).unwrap();

        // `any(...)` MUST come first, never `.any(...)`.
        assert!(stub.contains(".route(\"/x\", any(any_x).get(get_x))"), "{stub}");
        assert!(!stub.contains(".any("), "{stub}");

        // Conflicting param names `/users/{id}` and `/users/{user_id}` merge onto one `.route`.
        assert!(
            stub.contains(".route(\"/users/{id}\", get(get_users_id).post(post_users_id))"),
            "{stub}"
        );
        assert!(!stub.contains("{user_id}"), "{stub}");

        // 17-param route falls back to `Path<Vec<(String, String)>>` instead of 17-tuple.
        assert!(stub.contains("Path(_params): Path<Vec<(String, String)>>"), "{stub}");

        // `post` is only used as `.post(...)` method, so it must NOT be imported as a free fn.
        assert!(!stub.contains("routing::{any, get, post}"), "{stub}");
        assert!(stub.contains("routing::{any, get}"), "{stub}");

        // Bidi override characters are stripped.
        assert_eq!(sanitize_single_line("a\u{202E}b\u{200B}c\u{2028}d"), "abc d");

        // Multi-line `export async function GET() {` must not skip `export async function POST()`.
        let next_multi_fn = "export async function GET() {\n  const a = 1;\n  return a;\n}\nexport async function POST() {\n  return 2;\n}\n";
        assert_eq!(extract_nextjs_route_methods(next_multi_fn), vec!["GET", "POST"]);

        // Python decorator with `# comment )` must not prematurely truncate.
        let py_comment = "@app.route(\n  '/v1/ping', # note )\n  methods=['POST']\n)\ndef ping(): pass\n";
        let py_routes = extract_python_routes(py_comment);
        assert_eq!(py_routes.len(), 1);
        assert_eq!(py_routes[0].method, "POST");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mutated_backend_routes_never_panics_and_enforces_caps_seeded_lcg() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let tokens = [
            "app.get('/users/:id/posts', h);\n",
            "app.post('/users/:userId/comments', h);\n",
            "/* block\napp.get('/fake', h);\n*/\n",
            "const s = `escaped \\` ; app.get('/in-tpl', h); \\``;\n",
            "@app.route('/<path:rest>', methods=['GET','POST'])\n",
            "mux.HandleFunc(\"GET /files/{rest...}\", h)\n",
            "/:a/:b/:c/:d\n",
            "{*wild}/tail",
            "\u{202E}\u{200B}\r\n\"'\\",
        ];
        for iter in 0..64 {
            let mut src = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let idx = (seed as usize) % tokens.len();
                src.push_str(tokens[idx]);
            }
            let ext = match iter % 3 {
                0 => "js",
                1 => "py",
                _ => "go",
            };
            let extracted = extract_routes_from_source("src/fuzz.js", ext, &src);
            let mut trie = RouteTrieNode::default();
            for raw in extracted {
                if raw.raw_path.len() > MAX_ROUTE_PATH_LEN {
                    continue;
                }
                if let Some((p, params)) = normalize_axum_path(&raw.raw_path) {
                    assert!(params.len() <= MAX_ROUTE_PARAMS);
                    let _ = trie.canonicalize_and_insert(&p);
                }
            }
        }
    }
}
