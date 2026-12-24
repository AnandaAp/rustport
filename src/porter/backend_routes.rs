//! Backend HTTP route & endpoint extraction (Express, FastAPI, Flask, Go, Next.js API)
//! and starter `axum::Router` + async handler stub generation (`src/routes.rs`).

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BackendRoute {
    pub(crate) source_kind: &'static str,
    /// Uppercase HTTP method (`GET`, `POST`, `PUT`, `DELETE`, `PATCH`, `HEAD`, `OPTIONS`, `ANY`).
    pub(crate) method: &'static str,
    /// Normalized Axum 0.8 route path (e.g. `/users/{id}`, `/files/{*rest}`).
    pub(crate) axum_path: String,
    /// Original route path as written in the source (control chars stripped).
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

/// Extract backend HTTP routes from scanned source files without following symlinks
/// and respecting both per-file and cumulative byte caps.
pub(crate) fn extract_backend_routes(scan: &ProjectScan, max_bytes: u64) -> Vec<BackendRoute> {
    let total_cap = max_bytes.min(MAX_TOTAL_ROUTE_BYTES);
    let mut bytes_used: u64 = 0;
    let mut routes: Vec<BackendRoute> = Vec::new();
    let mut seen_keys: Vec<(&'static str, String)> = Vec::new();
    let mut used_handlers: Vec<String> = vec!["api_router".to_string()];

    let candidates = scan.code_files.iter().chain(scan.jsx_files.iter());

    for rel in candidates {
        if routes.len() >= MAX_BACKEND_ROUTES || bytes_used >= total_cap {
            break;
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
        let mut buf = Vec::new();
        if file
            .by_ref()
            .take(read_cap.saturating_add(1))
            .read_to_end(&mut buf)
            .is_err()
        {
            continue;
        }
        if buf.len() as u64 > read_cap {
            // Skip oversized files rather than parsing truncated syntax.
            continue;
        }
        bytes_used = bytes_used.saturating_add(buf.len() as u64);
        let Ok(source) = String::from_utf8(buf) else {
            continue;
        };

        let extracted = extract_routes_from_source(rel, &ext, &source);
        for raw in extracted {
            if routes.len() >= MAX_BACKEND_ROUTES {
                break;
            }
            let (axum_path, params) = normalize_axum_path(&raw.raw_path);
            let key = (raw.method, axum_path.clone());
            if seen_keys.contains(&key) {
                continue;
            }
            seen_keys.push(key);

            let base_handler = route_to_handler_name(raw.method, &axum_path);
            let handler_name = unique_handler(&base_handler, &mut used_handlers);

            routes.push(BackendRoute {
                source_kind: raw.source_kind,
                method: raw.method,
                axum_path,
                raw_path: sanitize_single_line(&raw.raw_path),
                params,
                source_file: rel.replace('\\', "/"),
                handler_name,
            });
        }
    }

    routes.sort_by(|a, b| {
        a.axum_path
            .cmp(&b.axum_path)
            .then_with(|| method_rank(a.method).cmp(&method_rank(b.method)))
    });
    routes
}

fn extract_routes_from_source(rel: &str, ext: &str, source: &str) -> Vec<RawRoute> {
    if let Some(next_path) = parse_nextjs_api_route_path(rel) {
        let methods = extract_nextjs_route_methods(source);
        if !methods.is_empty() {
            return methods
                .into_iter()
                .map(|method| RawRoute {
                    source_kind: "Next.js API",
                    method,
                    raw_path: next_path.clone(),
                })
                .collect();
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
fn parse_nextjs_api_route_path(rel: &str) -> Option<String> {
    let norm = rel.replace('\\', "/");
    let rest = norm
        .strip_prefix("app/")
        .or_else(|| norm.strip_prefix("src/app/"))?;
    let file = rest.rsplit('/').next().unwrap_or(rest);
    let is_route = matches!(
        file,
        "route.ts" | "route.tsx" | "route.js" | "route.jsx" | "route.mjs" | "route.cjs"
    );
    if !is_route {
        return None;
    }
    let dir = match rest.rfind('/') {
        Some(idx) => &rest[..idx],
        None => "",
    };
    if dir.split('/').any(|seg| seg.starts_with('_')) {
        return None;
    }
    let mut segments = Vec::new();
    for seg in dir.split('/').filter(|s| !s.is_empty()) {
        if seg.starts_with('(') && seg.ends_with(')') {
            continue;
        }
        segments.push(seg.to_string());
    }
    if segments.is_empty() {
        Some("/".to_string())
    } else {
        Some(format!("/{}", segments.join("/")))
    }
}

fn extract_nextjs_route_methods(source: &str) -> Vec<&'static str> {
    const METHODS: &[&str] = &["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];
    let mut found = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
            continue;
        }
        if !trimmed.starts_with("export ") && !trimmed.starts_with("export{") {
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
        // `export { GET, POST }`
        if let Some(brace_start) = trimmed.find('{') {
            if let Some(brace_end) = trimmed[brace_start + 1..].find('}') {
                let inner = &trimmed[brace_start + 1..brace_start + 1 + brace_end];
                for part in inner.split(',') {
                    let sym = part
                        .split(" as ")
                        .last()
                        .unwrap_or(part)
                        .trim();
                    if let Some(&m) = METHODS.iter().find(|&&m| m == sym) {
                        if !found.contains(&m) {
                            found.push(m);
                        }
                    }
                }
            }
        }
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

/// Extract Express / Koa / Fastify / Hono style route calls:
/// `app.get('/users/:id', handler)`, `router.post("/items", ...)`.
fn extract_express_routes(source: &str) -> Vec<RawRoute> {
    let mut out = Vec::new();
    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with("//")
            || line.starts_with("/*")
            || line.starts_with('*')
        {
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'.' {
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

/// Extract FastAPI (`@app.get(...)`, `@router.post(...)`) and Flask
/// (`@app.route("/...", methods=["GET", "POST"])`, `@bp.get(...)`) decorators.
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
    for raw_line in source.lines() {
        let line = raw_line.trim();
        let Some(after_at) = line.strip_prefix('@') else {
            continue;
        };
        let Some(dot) = after_at.find('.') else {
            continue;
        };
        let recv = after_at[..dot].trim();
        if recv.is_empty()
            || !recv
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
        {
            continue;
        }
        let (method_raw, after_method) = read_ident_forwards(after_at, dot + 1);
        let rest = after_at[after_method..].trim_start();
        let Some(after_paren) = rest.strip_prefix('(') else {
            continue;
        };
        let args = after_paren.trim_start();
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
fn extract_go_routes(source: &str) -> Vec<RawRoute> {
    let mut out = Vec::new();
    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with("//")
            || line.starts_with("/*")
            || line.starts_with('*')
        {
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'.' {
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

fn read_ident_backwards(s: &str, dot_idx: usize) -> &str {
    let bytes = s.as_bytes();
    let mut start = dot_idx;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    &s[start..dot_idx]
}

fn read_ident_forwards(s: &str, start: usize) -> (&str, usize) {
    let bytes = s.as_bytes();
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
        end += 1;
    }
    (&s[start..end], end)
}

/// Parse a single-quoted, double-quoted, or simple backtick string literal at the start of `s`.
fn parse_quoted_string(s: &str) -> Option<(String, &str)> {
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
        if ch == '\\' && quote != b'`' {
            escaped = true;
            continue;
        }
        if ch as u32 == quote as u32 {
            // Skip JS template literals containing `${...}` interpolation.
            if quote == b'`' && out.contains("${") {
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
    parse_quoted_string(s)
}

/// Normalize Express (`:id`), Flask (`<int:id>`), FastAPI/Chi/Go (`{id}`),
/// and Next.js (`[id]`, `[...slug]`) path syntax into Axum 0.8 `{param}` / `{*rest}`.
fn normalize_axum_path(raw: &str) -> (String, Vec<String>) {
    // Strip query string / fragment if present.
    let clean = raw
        .split(['?', '#'])
        .next()
        .unwrap_or(raw)
        .trim();
    let mut segments: Vec<String> = Vec::new();
    let mut params: Vec<String> = Vec::new();

    for seg in clean.split('/').filter(|s| !s.is_empty()) {
        // Next.js catch-all `[[...slug]]` or `[...slug]`
        if let Some(inner) = seg
            .strip_prefix("[[...")
            .and_then(|s| s.strip_suffix("]]"))
            .or_else(|| seg.strip_prefix("[...").and_then(|s| s.strip_suffix(']')))
        {
            let p = unique_param(inner, &mut params);
            segments.push(format!("{{*{p}}}"));
            continue;
        }
        // Next.js dynamic `[id]`
        if let Some(inner) = seg.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let p = unique_param(inner, &mut params);
            segments.push(format!("{{{p}}}"));
            continue;
        }
        // Flask `<converter:name>` or `<name>`
        if let Some(inner) = seg.strip_prefix('<').and_then(|s| s.strip_suffix('>')) {
            if let Some((conv, name)) = inner.split_once(':') {
                let p = unique_param(name, &mut params);
                if conv.trim() == "path" {
                    segments.push(format!("{{*{p}}}"));
                } else {
                    segments.push(format!("{{{p}}}"));
                }
            } else {
                let p = unique_param(inner, &mut params);
                segments.push(format!("{{{p}}}"));
            }
            continue;
        }
        // FastAPI / Chi / Go 1.22 `{name}`, `{name:type}`, `{*rest}`
        if let Some(inner) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            if let Some(rest_name) = inner.strip_prefix('*') {
                let p = unique_param(rest_name, &mut params);
                segments.push(format!("{{*{p}}}"));
            } else if let Some((name, kind)) = inner.split_once(':') {
                let p = unique_param(name, &mut params);
                if kind.trim() == "path" {
                    segments.push(format!("{{*{p}}}"));
                } else {
                    segments.push(format!("{{{p}}}"));
                }
            } else {
                let p = unique_param(inner, &mut params);
                segments.push(format!("{{{p}}}"));
            }
            continue;
        }
        // Express / Gin / Echo `:id` (strip optional `?` or regex suffix)
        if let Some(rest) = seg.strip_prefix(':') {
            let raw_name = rest
                .split(['(', '?'])
                .next()
                .unwrap_or(rest);
            let p = unique_param(raw_name, &mut params);
            segments.push(format!("{{{p}}}"));
            continue;
        }
        // Express / Gin wildcard `*rest` or `*`
        if let Some(rest) = seg.strip_prefix('*') {
            let raw_name = if rest.is_empty() { "path" } else { rest };
            let p = unique_param(raw_name, &mut params);
            segments.push(format!("{{*{p}}}"));
            continue;
        }
        segments.push(sanitize_single_line(seg));
    }

    if segments.is_empty() {
        ("/".to_string(), params)
    } else {
        (format!("/{}", segments.join("/")), params)
    }
}

fn unique_param(raw: &str, params: &mut Vec<String>) -> String {
    let base = safety::sanitize_ident(raw);
    let mut cand = base.clone();
    let mut n = 2usize;
    while params.contains(&cand) {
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
    safety::sanitize_ident(&parts.join("_"))
}

fn unique_handler(base: &str, used: &mut Vec<String>) -> String {
    let mut cand = base.to_string();
    let mut n = 2usize;
    while used.contains(&cand) {
        cand = format!("{base}_{n}");
        n += 1;
    }
    used.push(cand.clone());
    cand
}

fn method_rank(method: &str) -> u8 {
    match method {
        "GET" => 0,
        "POST" => 1,
        "PUT" => 2,
        "PATCH" => 3,
        "DELETE" => 4,
        "HEAD" => 5,
        "OPTIONS" => 6,
        _ => 7,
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

fn sanitize_single_line(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Render a runnable Axum 0.8 `src/routes.rs` starter router and async handler stubs.
pub(crate) fn render_axum_router_stub(routes: &[BackendRoute]) -> Option<String> {
    if routes.is_empty() {
        return None;
    }

    let has_params = routes.iter().any(|r| !r.params.is_empty());
    let mut routing_imports: Vec<&'static str> = Vec::new();
    for r in routes {
        let f = axum_routing_fn(r.method);
        if !routing_imports.contains(&f) {
            routing_imports.push(f);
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

    // Group routes by axum_path so multiple HTTP methods on the same path chain
    // on a single `.route(path, get(...).post(...))` call (Axum panics on duplicate paths).
    let mut grouped: Vec<(&str, Vec<&BackendRoute>)> = Vec::new();
    for r in routes {
        if let Some((_, list)) = grouped.iter_mut().find(|(p, _)| *p == r.axum_path.as_str()) {
            list.push(r);
        } else {
            grouped.push((r.axum_path.as_str(), vec![r]));
        }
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
    fn extracts_express_routes_and_ignores_client_calls() {
        let src = r#"
            const express = require('express');
            const app = express();
            const usersRouter = express.Router();
            app.get('/health', (req, res) => res.send('ok'));
            usersRouter.post("/users/:id/posts", createPost);
            usersRouter.delete('/users/:id', deleteUser);
            // Must NOT match client fetches or map lookups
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
    }

    #[test]
    fn extracts_fastapi_and_flask_routes() {
        let fastapi = r#"
from fastapi import FastAPI
app = FastAPI()

@app.get("/items/{item_id}")
async def read_item(item_id: int):
    return {"item_id": item_id}

@router.post("/items")
async def create_item():
    pass
"#;
        let fa = extract_python_routes(fastapi);
        assert_eq!(fa.len(), 2);
        assert_eq!(fa[0].source_kind, "FastAPI");
        assert_eq!(fa[0].method, "GET");
        assert_eq!(fa[0].raw_path, "/items/{item_id}");
        assert_eq!(fa[1].method, "POST");

        let flask = r#"
from flask import Flask
app = Flask(__name__)

@app.route("/users/<int:user_id>", methods=["GET", "DELETE"])
def user_detail(user_id):
    return str(user_id)

@bp.route("/about")
def about():
    return "about"
"#;
        let fl = extract_python_routes(flask);
        assert_eq!(fl.len(), 3);
        assert_eq!(fl[0].source_kind, "Flask");
        assert_eq!(fl[0].method, "GET");
        assert_eq!(fl[1].method, "DELETE");
        assert_eq!(fl[2].method, "GET");
        assert_eq!(fl[2].raw_path, "/about");
    }

    #[test]
    fn extracts_go_net_http_gin_echo_and_chi_routes() {
        let go_src = r#"
package main
func main() {
    http.HandleFunc("/healthz", healthHandler)
    mux.HandleFunc("POST /v1/orders/{id}", createOrder)
    r.GET("/users/:id", getUser)
    e.Delete("/sessions/:token", logout)
}
"#;
        let routes = extract_go_routes(go_src);
        assert_eq!(routes.len(), 4);
        assert_eq!(routes[0].method, "ANY");
        assert_eq!(routes[0].raw_path, "/healthz");
        assert_eq!(routes[1].method, "POST");
        assert_eq!(routes[1].raw_path, "/v1/orders/{id}");
        assert_eq!(routes[2].method, "GET");
        assert_eq!(routes[2].raw_path, "/users/:id");
        assert_eq!(routes[3].method, "DELETE");
        assert_eq!(routes[3].raw_path, "/sessions/:token");
    }

    #[test]
    fn extracts_nextjs_app_router_api_routes() {
        let dir = make_temp_dir("nextjs_api");
        let route_dir = dir.join("app/api/users/[id]");
        fs::create_dir_all(&route_dir).unwrap();
        fs::write(
            route_dir.join("route.ts"),
            "export async function GET() { return Response.json({}); }\nexport const DELETE = async () => new Response(null);\n",
        )
        .unwrap();

        let scan = scan_project(&dir, &SafetyLimits::default()).unwrap();
        let routes = extract_backend_routes(&scan, 1024 * 1024);
        assert_eq!(routes.len(), 2);
        assert_eq!(routes[0].source_kind, "Next.js API");
        assert_eq!(routes[0].axum_path, "/api/users/{id}");
        assert_eq!(routes[0].method, "GET");
        assert_eq!(routes[1].method, "DELETE");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalizes_dynamic_segments_to_axum_08_syntax() {
        let (p1, params1) = normalize_axum_path("/users/:id/posts/:id");
        assert_eq!(p1, "/users/{id}/posts/{id_2}");
        assert_eq!(params1, vec!["id", "id_2"]);

        let (p2, params2) = normalize_axum_path("/files/<path:subpath>");
        assert_eq!(p2, "/files/{*subpath}");
        assert_eq!(params2, vec!["subpath"]);

        let (p3, params3) = normalize_axum_path("/docs/[...slug]");
        assert_eq!(p3, "/docs/{*slug}");
        assert_eq!(params3, vec!["slug"]);

        let (p4, params4) = normalize_axum_path("/items/<int:item_id>");
        assert_eq!(p4, "/items/{item_id}");
        assert_eq!(params4, vec!["item_id"]);
    }

    #[test]
    fn renders_grouped_axum_router_without_duplicate_paths_and_escapes_hostile_input() {
        let routes = vec![
            BackendRoute {
                source_kind: "Express",
                method: "GET",
                axum_path: "/users/{id}".to_string(),
                raw_path: "/users/:id\n// injected".to_string(),
                params: vec!["id".to_string()],
                source_file: "server.js".to_string(),
                handler_name: "get_users_id".to_string(),
            },
            BackendRoute {
                source_kind: "Express",
                method: "POST",
                axum_path: "/users/{id}".to_string(),
                raw_path: "/users/:id".to_string(),
                params: vec!["id".to_string()],
                source_file: "server.js".to_string(),
                handler_name: "post_users_id".to_string(),
            },
        ];
        let stub = render_axum_router_stub(&routes).unwrap();
        assert!(stub.contains("use axum::extract::Path;"));
        assert!(stub.contains("use axum::{routing::{get, post}, Router};"));
        assert!(stub.contains(".route(\"/users/{id}\", get(get_users_id).post(post_users_id))"));
        assert!(!stub.contains("\n// injected\n"));
        assert!(stub.contains("pub async fn get_users_id(Path(_id): Path<String>)"));
    }
}
