//! File-based page-to-route extraction (Next.js App Router, SvelteKit, Astro)
//! and starter router stub generation (`dioxus-router`, `leptos_router`, `yew-router`).

use crate::safety;
use crate::scanner::ProjectScan;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PageRoute {
    pub(crate) source_kind: &'static str,
    /// Normalized URL route path (e.g. `/`, `/about`, `/blog/:slug`, `/docs/*rest`).
    pub(crate) route_path: String,
    /// Sanitized Rust parameter names extracted from dynamic segments.
    pub(crate) params: Vec<String>,
    /// Source-relative page file path (POSIX slashes).
    pub(crate) source_file: String,
    /// Converted Rust module path if this page was converted (`src/converted/...`).
    pub(crate) converted_module: Option<String>,
    /// Unique PascalCase identifier for Rust enum variants / page stubs.
    pub(crate) variant_name: String,
}

/// Extract file-based page routes from the scanned project files and link
/// them to their converted Rust modules when available.
pub(crate) fn extract_page_routes(
    scan: &ProjectScan,
    module_sources: &[(String, String)],
) -> Vec<PageRoute> {
    let mut routes: Vec<PageRoute> = Vec::new();
    let mut seen_paths: Vec<String> = Vec::new();
    let mut used_variants: Vec<String> = vec!["NotFound".to_string()];

    let candidates = scan
        .jsx_files
        .iter()
        .chain(scan.sfc_files.iter())
        .chain(scan.html_files.iter())
        .chain(scan.code_files.iter());

    for rel in candidates {
        let Some((source_kind, route_path, params)) = parse_file_route(rel) else {
            continue;
        };
        if seen_paths.contains(&route_path) {
            continue;
        }
        seen_paths.push(route_path.clone());

        let converted_module = module_sources
            .iter()
            .find(|(_, src)| src == rel)
            .map(|(mod_path, _)| mod_path.clone());

        let base_variant = route_to_variant_name(&route_path);
        let variant_name = unique_variant(&base_variant, &mut used_variants);

        routes.push(PageRoute {
            source_kind,
            route_path,
            params,
            source_file: rel.clone(),
            converted_module,
            variant_name,
        });
    }

    routes.sort_by(|a, b| {
        let a_root = a.route_path == "/";
        let b_root = b.route_path == "/";
        b_root
            .cmp(&a_root)
            .then_with(|| a.route_path.cmp(&b.route_path))
    });
    routes
}

/// Map a source-relative file path to `(framework_label, route_path, params)`
/// if it matches Next.js App Router, SvelteKit, or Astro page conventions.
fn parse_file_route(rel: &str) -> Option<(&'static str, String, Vec<String>)> {
    let norm = rel.replace('\\', "/");

    // 1. Next.js App Router: `app/**/page.{tsx,jsx,ts,js}` or `src/app/**/page.*`
    if let Some(rest) = norm
        .strip_prefix("app/")
        .or_else(|| norm.strip_prefix("src/app/"))
    {
        let file = rest.rsplit('/').next().unwrap_or(rest);
        let is_page = matches!(
            file,
            "page.tsx" | "page.jsx" | "page.ts" | "page.js"
        );
        if is_page {
            let dir = match rest.rfind('/') {
                Some(idx) => &rest[..idx],
                None => "",
            };
            if dir.split('/').any(|seg| seg.starts_with('_')) {
                return None;
            }
            let (path, params) = build_route_path(dir, true);
            return Some(("Next.js App Router", path, params));
        }
    }

    // 2. SvelteKit: `src/routes/**/+page.svelte` or `routes/**/+page.svelte`
    if let Some(rest) = norm
        .strip_prefix("src/routes/")
        .or_else(|| norm.strip_prefix("routes/"))
    {
        let file = rest.rsplit('/').next().unwrap_or(rest);
        if file == "+page.svelte" {
            let dir = match rest.rfind('/') {
                Some(idx) => &rest[..idx],
                None => "",
            };
            let (path, params) = build_route_path(dir, true);
            return Some(("SvelteKit", path, params));
        }
    }

    // 3. Astro: `src/pages/**/*.{astro,html,md,mdx}` or `pages/**/*`
    if let Some(rest) = norm
        .strip_prefix("src/pages/")
        .or_else(|| norm.strip_prefix("pages/"))
    {
        let lower = rest.to_ascii_lowercase();
        let stem = if let Some(s) = lower.strip_suffix(".astro") {
            &rest[..s.len()]
        } else if let Some(s) = lower.strip_suffix(".html") {
            &rest[..s.len()]
        } else if let Some(s) = lower.strip_suffix(".mdx") {
            &rest[..s.len()]
        } else {
            let s = lower.strip_suffix(".md")?;
            &rest[..s.len()]
        };
        if stem.split('/').any(|seg| seg.starts_with('_')) {
            return None;
        }
        let without_index = if stem == "index" {
            ""
        } else if let Some(prefix) = stem.strip_suffix("/index") {
            prefix
        } else {
            stem
        };
        let (path, params) = build_route_path(without_index, false);
        return Some(("Astro", path, params));
    }

    None
}

fn build_route_path(dir: &str, skip_route_groups: bool) -> (String, Vec<String>) {
    let mut segments: Vec<String> = Vec::new();
    let mut params: Vec<String> = Vec::new();

    for seg in dir.split('/').filter(|s| !s.is_empty()) {
        // Next.js / SvelteKit route groups `(marketing)` do not appear in URLs.
        if skip_route_groups && seg.starts_with('(') && seg.ends_with(')') {
            continue;
        }
        // Catch-all `[[...slug]]` or `[...slug]`.
        if let Some(inner) = seg
            .strip_prefix("[[...")
            .and_then(|s| s.strip_suffix("]]"))
            .or_else(|| seg.strip_prefix("[...").and_then(|s| s.strip_suffix(']')))
        {
            let param = sanitize_route_param(inner, &mut params);
            segments.push(format!("*{param}"));
            continue;
        }
        // Dynamic segment `[id]` or SvelteKit matcher `[id=integer]`.
        if let Some(inner) = seg.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let raw_name = inner.split('=').next().unwrap_or(inner);
            let param = sanitize_route_param(raw_name, &mut params);
            segments.push(format!(":{param}"));
            continue;
        }
        segments.push(seg.to_string());
    }

    if segments.is_empty() {
        ("/".to_string(), params)
    } else {
        (format!("/{}", segments.join("/")), params)
    }
}

fn sanitize_route_param(raw: &str, params: &mut Vec<String>) -> String {
    let base = safety::sanitize_ident(raw);
    let mut candidate = base.clone();
    let mut n = 2usize;
    while params.contains(&candidate) {
        candidate = format!("{base}_{n}");
        n += 1;
    }
    params.push(candidate.clone());
    candidate
}

fn route_to_variant_name(route_path: &str) -> String {
    if route_path == "/" {
        return "Home".to_string();
    }
    let mut out = String::new();
    for seg in route_path.split('/').filter(|s| !s.is_empty()) {
        let clean = seg.trim_start_matches([':', '*']);
        for part in clean.split(|c: char| !c.is_ascii_alphanumeric()) {
            if part.is_empty() {
                continue;
            }
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                out.push(first.to_ascii_uppercase());
                out.push_str(chars.as_str());
            }
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        format!("Route{out}")
    } else if safety::is_rust_keyword(&out) {
        format!("{out}Route")
    } else {
        out
    }
}

fn unique_variant(base: &str, used: &mut Vec<String>) -> String {
    let mut cand = base.to_string();
    let mut n = 2usize;
    while used.contains(&cand) {
        cand = format!("{base}{n}");
        n += 1;
    }
    used.push(cand.clone());
    cand
}

/// Generate a starter `src/routes.rs` stub for Dioxus, Leptos, or Yew when
/// file-based page routes were detected.
pub(crate) fn render_router_stub(framework_id: &str, routes: &[PageRoute]) -> Option<String> {
    if routes.is_empty() {
        return None;
    }
    match framework_id {
        "dioxus" => Some(render_dioxus_router(routes)),
        "leptos" => Some(render_leptos_router(routes)),
        "yew" => Some(render_yew_router(routes)),
        _ => None,
    }
}

fn is_catch_all_param(route_path: &str, param: &str) -> bool {
    route_path
        .split('/')
        .any(|seg| seg.strip_prefix('*') == Some(param))
}

fn dioxus_route_attr(route: &PageRoute) -> String {
    // Dioxus router uses `/:..param` for catch-all segments.
    let path = route
        .route_path
        .split('/')
        .map(|seg| {
            if let Some(rest) = seg.strip_prefix('*') {
                format!(":..{rest}")
            } else {
                seg.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("/");
    safety::escape_rust_str(&path)
}

fn render_dioxus_router(routes: &[PageRoute]) -> String {
    let mut out = String::from(
        "//! Starter router stub generated by rustport from file-based pages.\n\
         //! Enable Dioxus router in Cargo.toml: `dioxus = { version = \"0.6\", features = [\"web\", \"router\"] }`.\n\n\
         use dioxus::prelude::*;\n\n\
         #[derive(Debug, Clone, PartialEq, Routable)]\n\
         pub enum Route {\n",
    );
    for r in routes {
        let attr_path = dioxus_route_attr(r);
        let fields = if r.params.is_empty() {
            String::new()
        } else {
            let f = r
                .params
                .iter()
                .map(|p| {
                    if is_catch_all_param(&r.route_path, p) {
                        format!("{p}: Vec<String>")
                    } else {
                        format!("{p}: String")
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!(" {f} ")
        };
        out.push_str(&format!("    #[route(\"{attr_path}\")]\n"));
        out.push_str(&format!("    {} {{{fields}}},\n", r.variant_name));
    }
    out.push_str("}\n");

    for r in routes {
        let params_sig = r
            .params
            .iter()
            .map(|p| {
                if is_catch_all_param(&r.route_path, p) {
                    format!("{p}: Vec<String>")
                } else {
                    format!("{p}: String")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let target_hint = r
            .converted_module
            .as_deref()
            .unwrap_or(r.source_file.as_str());
        let safe_path = safety::escape_rust_format_str(&r.route_path);
        let safe_hint = safety::escape_rust_str(target_hint);
        out.push_str(&format!(
            "\n#[component]\nfn {}({params_sig}) -> Element {{\n    // TODO wire converted page from {safe_hint}\n    rsx! {{\n        main {{\n            h1 {{ \"{safe_path}\" }}\n        }}\n    }}\n}}\n",
            r.variant_name
        ));
    }
    out
}

fn render_leptos_router(routes: &[PageRoute]) -> String {
    let mut out = String::from(
        "//! Starter router stub generated by rustport from file-based pages.\n\
         //! Add `leptos_router = \"0.7\"` to Cargo.toml to enable `<Router>` and `<Routes>`.\n\n\
         use leptos::prelude::*;\n\
         use leptos_router::components::{Route, Router, Routes};\n\
         use leptos_router::path;\n\n\
         #[component]\n\
         pub fn AppRouter() -> impl IntoView {\n\
         \x20   view! {\n\
         \x20       <Router>\n\
         \x20           <Routes fallback=|| \"Not found.\">\n",
    );
    for r in routes {
        let safe_path = safety::escape_rust_str(&r.route_path);
        out.push_str(&format!(
            "                <Route path=path!(\"{safe_path}\") view={}Page />\n",
            r.variant_name
        ));
    }
    out.push_str("            </Routes>\n        </Router>\n    }\n}\n");

    for r in routes {
        let target_hint = r
            .converted_module
            .as_deref()
            .unwrap_or(r.source_file.as_str());
        let safe_path = safety::escape_rust_str(&r.route_path);
        let safe_hint = safety::escape_rust_str(target_hint);
        out.push_str(&format!(
            "\n#[component]\nfn {}Page() -> impl IntoView {{\n    // TODO wire converted page from {safe_hint}\n    view! {{\n        <main>\n            <h1>\"{safe_path}\"</h1>\n        </main>\n    }}\n}}\n",
            r.variant_name
        ));
    }
    out
}

fn render_yew_router(routes: &[PageRoute]) -> String {
    let mut out = String::from(
        "//! Starter router stub generated by rustport from file-based pages.\n\
         //! Add `yew-router = \"0.18\"` to Cargo.toml to enable `Routable` and `<Switch<Route>>`.\n\n\
         use yew::prelude::*;\n\
         use yew_router::prelude::*;\n\n\
         #[derive(Clone, Routable, PartialEq)]\n\
         pub enum Route {\n",
    );
    for r in routes {
        let safe_path = safety::escape_rust_str(&r.route_path);
        out.push_str(&format!("    #[at(\"{safe_path}\")]\n"));
        if r.params.is_empty() {
            out.push_str(&format!("    {},\n", r.variant_name));
        } else {
            let fields = r
                .params
                .iter()
                .map(|p| format!("{p}: String"))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("    {} {{ {fields} }},\n", r.variant_name));
        }
    }
    let not_found_path = if routes.iter().any(|r| r.route_path == "/404") {
        "/_not_found"
    } else {
        "/404"
    };
    out.push_str(&format!(
        "    #[not_found]\n    #[at(\"{not_found_path}\")]\n    NotFound,\n}}\n\n"
    ));
    out.push_str("pub fn switch(routes: Route) -> Html {\n    match routes {\n");
    for r in routes {
        let target_hint = r
            .converted_module
            .as_deref()
            .unwrap_or(r.source_file.as_str());
        let safe_path = safety::escape_rust_str(&r.route_path);
        let safe_hint = safety::escape_rust_str(target_hint);
        let pat = if r.params.is_empty() {
            format!("Route::{}", r.variant_name)
        } else {
            format!("Route::{} {{ .. }}", r.variant_name)
        };
        out.push_str(&format!(
            "        {pat} => {{\n            // TODO wire converted page from {safe_hint}\n            html! {{ <main><h1>{{ \"{safe_path}\" }}</h1></main> }}\n        }}\n"
        ));
    }
    out.push_str(
        "        Route::NotFound => html! { <main><h1>{ \"404 Not Found\" }</h1></main> },\n\
         \x20   }\n\
         }\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nextjs_sveltekit_and_astro_file_routes() {
        assert_eq!(
            parse_file_route("app/page.tsx"),
            Some(("Next.js App Router", "/".to_string(), vec![]))
        );
        assert_eq!(
            parse_file_route("src/app/(marketing)/blog/[slug]/page.tsx"),
            Some(("Next.js App Router", "/blog/:slug".to_string(), vec!["slug".to_string()]))
        );
        assert_eq!(
            parse_file_route("app/docs/[...parts]/page.tsx"),
            Some(("Next.js App Router", "/docs/*parts".to_string(), vec!["parts".to_string()]))
        );
        assert_eq!(
            parse_file_route("src/routes/+page.svelte"),
            Some(("SvelteKit", "/".to_string(), vec![]))
        );
        assert_eq!(
            parse_file_route("src/routes/(app)/items/[id=integer]/+page.svelte"),
            Some(("SvelteKit", "/items/:id".to_string(), vec!["id".to_string()]))
        );
        assert_eq!(
            parse_file_route("src/pages/index.astro"),
            Some(("Astro", "/".to_string(), vec![]))
        );
        assert_eq!(
            parse_file_route("src/pages/posts/[slug].astro"),
            Some(("Astro", "/posts/:slug".to_string(), vec!["slug".to_string()]))
        );
        assert_eq!(parse_file_route("app/layout.tsx"), None);
        assert_eq!(parse_file_route("src/components/Card.tsx"), None);
    }

    #[test]
    fn renders_router_stubs_for_all_web_targets() {
        let routes = vec![
            PageRoute {
                source_kind: "Next.js App Router",
                route_path: "/".to_string(),
                params: vec![],
                source_file: "app/page.tsx".to_string(),
                converted_module: Some("src/converted/page.rs".to_string()),
                variant_name: "Home".to_string(),
            },
            PageRoute {
                source_kind: "Next.js App Router",
                route_path: "/blog/:slug".to_string(),
                params: vec!["slug".to_string()],
                source_file: "app/blog/[slug]/page.tsx".to_string(),
                converted_module: Some("src/converted/page_2.rs".to_string()),
                variant_name: "BlogSlug".to_string(),
            },
        ];

        let dioxus = render_router_stub("dioxus", &routes).unwrap();
        assert!(dioxus.contains("pub enum Route"), "{dioxus}");
        assert!(dioxus.contains("#[route(\"/blog/:slug\")]"), "{dioxus}");
        assert!(dioxus.contains("BlogSlug { slug: String }"), "{dioxus}");

        let leptos = render_router_stub("leptos", &routes).unwrap();
        assert!(leptos.contains("pub fn AppRouter()"), "{leptos}");
        assert!(leptos.contains("<Route path=path!(\"/blog/:slug\") view=BlogSlugPage />"), "{leptos}");

        let yew = render_router_stub("yew", &routes).unwrap();
        assert!(yew.contains("#[at(\"/blog/:slug\")]"), "{yew}");
        assert!(yew.contains("pub fn switch(routes: Route) -> Html"), "{yew}");

        assert!(render_router_stub("axum", &routes).is_none());
    }

    #[test]
    fn hardens_private_routes_not_found_collision_and_catchall_prefixes() {
        assert_eq!(parse_file_route("app/_components/page.tsx"), None);
        assert_eq!(parse_file_route("src/pages/_draft.astro"), None);
        assert_eq!(parse_file_route("src/pages/blog/_wip.md"), None);

        assert!(!is_catch_all_param("/items/:id/*id_2", "id"));
        assert!(is_catch_all_param("/items/:id/*id_2", "id_2"));

        let scan = ProjectScan {
            root: std::path::PathBuf::from("."),
            project_name: "route-hardening".to_string(),
            detected_stacks: vec!["Next.js".to_string()],
            recommended_frameworks: vec![],
            total_files: 5,
            total_bytes: 0,
            skipped_symlinks: 0,
            skipped_dirs: 0,
            truncated: false,
            by_extension: std::collections::BTreeMap::new(),
            html_files: vec![],
            jsx_files: vec![
                "app/404/page.tsx".to_string(),
                "app/_private/page.tsx".to_string(),
                "app/docs/[id]/[...id]/page.tsx".to_string(),
                "app/not-found/page.tsx".to_string(),
                "app/page.tsx".to_string(),
            ],
            sfc_files: vec![],
            css_files: vec![],
            asset_files: vec![],
            code_files: vec![],
            other_files: vec![],
            excluded_files: vec![],
            warnings: vec![],
            tailwind_version: None,
            workspace: None,
        };

        let routes = extract_page_routes(&scan, &[]);
        assert!(routes.iter().all(|r| !r.source_file.contains("_private")));
        let nf = routes.iter().find(|r| r.route_path == "/not-found").unwrap();
        assert_ne!(nf.variant_name, "NotFound", "must not collide with Yew NotFound");

        let dioxus = render_router_stub("dioxus", &routes).unwrap();
        assert!(
            dioxus.contains("id: String, id_2: Vec<String>"),
            "catch-all prefix check must keep id as String and id_2 as Vec<String>:\n{dioxus}"
        );

        let yew = render_router_stub("yew", &routes).unwrap();
        assert_eq!(yew.matches("#[at(\"/404\")]").count(), 1, "{yew}");
        assert!(yew.contains("#[at(\"/_not_found\")]"), "{yew}");
    }

    #[test]
    fn mutated_file_routes_never_panics_seeded_lcg() {
        let prefixes = [
            "app/",
            "src/app/",
            "src/routes/",
            "src/pages/",
            "pages/",
        ];
        let segs = [
            "blog",
            "[id]",
            "[...slug]",
            "[[...opt]]",
            "(group)",
            "_private",
            "404",
            "not-found",
            "a-b.c",
            "🦀",
            "x:y",
            "type",
            "match",
            "[",
            "]",
            "[[",
            "]]",
            "[]",
            "[...",
            "(",
            ")",
            "..",
            ".",
            "\\",
            "\"",
            "\n",
            "\0",
        ];
        let leaves = [
            "page.tsx",
            "page.jsx",
            "+page.svelte",
            "index.astro",
            "about.astro",
            "bad.txt",
        ];
        let mut seed: u64 = 0x0040_07E5_0242;
        let next = |s: &mut u64| -> usize {
            *s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (*s >> 33) as usize
        };

        let mut jsx_files = Vec::new();
        let mut sfc_files = Vec::new();
        for _ in 0..256 {
            let prefix = prefixes[next(&mut seed) % prefixes.len()];
            let depth = next(&mut seed) % 5;
            let mut path = String::from(prefix);
            for _ in 0..depth {
                path.push_str(segs[next(&mut seed) % segs.len()]);
                path.push('/');
            }
            let leaf = leaves[next(&mut seed) % leaves.len()];
            path.push_str(leaf);
            let _ = parse_file_route(&path);
            if leaf.ends_with(".tsx") || leaf.ends_with(".jsx") {
                jsx_files.push(path);
            } else if leaf.ends_with(".svelte") || leaf.ends_with(".astro") {
                sfc_files.push(path);
            }
        }

        let scan = ProjectScan {
            root: std::path::PathBuf::from("."),
            project_name: "fuzz-routes".to_string(),
            detected_stacks: vec!["Next.js".to_string()],
            recommended_frameworks: vec![],
            total_files: jsx_files.len() + sfc_files.len(),
            total_bytes: 0,
            skipped_symlinks: 0,
            skipped_dirs: 0,
            truncated: false,
            by_extension: std::collections::BTreeMap::new(),
            html_files: vec![],
            jsx_files,
            sfc_files,
            css_files: vec![],
            asset_files: vec![],
            code_files: vec![],
            other_files: vec![],
            excluded_files: vec![],
            warnings: vec![],
            tailwind_version: None,
            workspace: None,
        };

        let routes = extract_page_routes(&scan, &[]);
        assert!(!routes.is_empty(), "expected non-empty extracted routes");
        for fw in ["dioxus", "leptos", "yew"] {
            let code = render_router_stub(fw, &routes)
                .unwrap_or_else(|| panic!("expected Some(code) for {fw}"));
            assert!(!code.contains('\u{1}'));
            assert!(!code.contains('\u{2}'));
            assert!(!code.contains('\0'));
        }
    }
}
