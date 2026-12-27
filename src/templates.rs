//! Scaffold Cargo.toml and src/main.rs templates for supported Rust target frameworks.

use crate::safety;

pub fn cargo_toml(framework_id: &str, package_name: &str) -> String {
    cargo_toml_with_routes(framework_id, package_name, false)
}

fn is_rust_keyword(s: &str) -> bool {
    safety::is_rust_reserved_ident(s)
}

fn sanitize_cargo_pkg_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches(|c| c == '_' || c == '-');
    if trimmed.is_empty() {
        "app".to_string()
    } else if trimmed
        .as_bytes()
        .first()
        .map(|b| b.is_ascii_digit())
        .unwrap_or(false)
        || is_rust_keyword(trimmed)
    {
        format!("app_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn is_safe_mod_ident(raw: &str) -> bool {
    !raw.is_empty()
        && raw != "_"
        && !is_rust_keyword(raw)
        && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !raw
            .as_bytes()
            .first()
            .map(|b| b.is_ascii_digit())
            .unwrap_or(true)
}

fn strip_control_and_bidi(raw: &str) -> String {
    safety::strip_control_and_bidi(raw)
}

fn is_safe_style_path(raw: &str) -> bool {
    // Strip control and BiDi/zero-width chars before inspecting so obfuscated
    // schemes or protocol-relative paths (`\n//evil.com`, `ht\ttps:`) cannot bypass.
    let cleaned = strip_control_and_bidi(raw);
    let trimmed = cleaned.trim();
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed.starts_with("//")
        || trimmed.contains('\\')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || lower.contains("%2e")
        || lower.contains("%2f")
        || lower.contains("%5c")
    {
        return false;
    }
    // Reject URL schemes (`http:`, `data:`, `javascript:`, drive letters) before first `/`
    let first_seg = trimmed.split('/').next().unwrap_or("");
    if first_seg.contains(':') {
        return false;
    }
    !trimmed.split('/').any(|seg| seg == "..")
}

pub fn cargo_toml_with_routes(
    framework_id: &str,
    package_name: &str,
    has_routes: bool,
) -> String {
    cargo_toml_with_options(framework_id, package_name, has_routes, None)
}

pub fn cargo_toml_with_options(
    framework_id: &str,
    package_name: &str,
    has_routes: bool,
    tailwind_css_path: Option<&str>,
) -> String {
    cargo_toml_with_edition(framework_id, package_name, has_routes, tailwind_css_path, "2021")
}

/// Generate a target-crate `Cargo.toml` with explicit Rust edition (`"2021"` or `"2024"`).
/// Any unrecognized edition falls back to `"2021"`.
pub fn cargo_toml_with_edition(
    framework_id: &str,
    package_name: &str,
    has_routes: bool,
    tailwind_css_path: Option<&str>,
    edition: &str,
) -> String {
    let edition = if edition == "2024" { "2024" } else { "2021" };
    let package_name = sanitize_cargo_pkg_name(package_name);
    match framework_id {
        "dioxus" => {
            let features = if has_routes {
                r#"["web", "router"]"#
            } else {
                r#"["web"]"#
            };
            format!(
                r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "{edition}"

[dependencies]
dioxus = {{ version = "0.6", features = {features} }}
"#
            )
        }
        "leptos" => {
            let router = if has_routes {
                r#"leptos_router = "0.7"
"#
            } else {
                ""
            };
            let leptos_meta = match tailwind_css_path {
                Some(path) if is_safe_style_path(path) => {
                    let safe_path = safety::escape_rust_str(&strip_control_and_bidi(path));
                    format!(
                        "\n[package.metadata.leptos]\ntailwind-input-file = \"{safe_path}\"\n"
                    )
                }
                _ => String::new(),
            };
            format!(
                r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "{edition}"

[dependencies]
leptos = {{ version = "0.7", features = ["csr"] }}
{router}{leptos_meta}"#
            )
        }
        "yew" => {
            let router = if has_routes {
                r#"yew-router = "0.18"
"#
            } else {
                ""
            };
            format!(
                r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "{edition}"

[dependencies]
yew = {{ version = "0.21", features = ["csr"] }}
{router}"#
            )
        }
        "egui" => format!(
            r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "{edition}"

[dependencies]
eframe = "0.31"
"#
        ),
        "iced" => format!(
            r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "{edition}"

[dependencies]
iced = "0.13"
"#
        ),
        "slint" => format!(
            r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "{edition}"

[dependencies]
slint = "1.9"

[build-dependencies]
slint-build = "1.9"
"#
        ),
        "tauri" => format!(
            r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "{edition}"

[dependencies]
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
tauri = "2"

[build-dependencies]
tauri-build = "2"
"#
        ),
        "axum" => format!(
            r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "{edition}"

[dependencies]
axum = "0.8"
tokio = {{ version = "1", features = ["rt-multi-thread", "macros", "net"] }}
"#
        ),
        _ => unreachable!("unknown framework id"),
    }
}

/// Generate a root Cargo `[workspace]` `Cargo.toml` referencing `crates/<slug>` members.
pub fn cargo_workspace_root_toml(member_slugs: &[String]) -> String {
    let mut out = String::from("[workspace]\nresolver = \"2\"\nmembers = [\n");
    for slug in member_slugs {
        let safe = sanitize_cargo_pkg_name(slug);
        out.push_str(&format!("  \"crates/{safe}\",\n"));
    }
    out.push_str("]\n");
    out
}

/// Generate a workspace member crate `Cargo.toml` with optional framework dependencies,
/// target-crate `edition`, and internal sibling `{ path = "../<slug>" }` dependencies.
pub fn workspace_member_cargo_toml(
    framework_id: Option<&str>,
    package_name: &str,
    edition: &str,
    sibling_deps: &[String],
) -> String {
    let edition = if edition == "2024" { "2024" } else { "2021" };
    let safe_pkg = sanitize_cargo_pkg_name(package_name);
    let mut base = match framework_id {
        Some(fw_id) => cargo_toml_with_edition(fw_id, &safe_pkg, false, None, edition),
        None => format!(
            "[package]\nname = \"{safe_pkg}\"\nversion = \"0.1.0\"\nedition = \"{edition}\"\n\n[dependencies]\n"
        ),
    };
    if sibling_deps.is_empty() {
        return base;
    }
    let mut dep_lines = String::new();
    for dep in sibling_deps {
        let safe_dep = sanitize_cargo_pkg_name(dep);
        if safe_dep == safe_pkg {
            continue;
        }
        dep_lines.push_str(&format!("{safe_dep} = {{ path = \"../{safe_dep}\" }}\n"));
    }
    if dep_lines.is_empty() {
        return base;
    }
    if let Some(idx) = base.find("\n[build-dependencies]") {
        base.insert_str(idx, &format!("\n{dep_lines}"));
    } else if let Some(idx) = base.find("\n[package.metadata.") {
        base.insert_str(idx, &format!("\n{dep_lines}"));
    } else {
        if !base.ends_with('\n') {
            base.push('\n');
        }
        base.push_str(&dep_lines);
    }
    base
}

/// Generate a starter `src/lib.rs` for a `SharedLib` workspace member crate.
pub fn workspace_shared_lib_rs(crate_name: &str, source_rel: &str) -> String {
    let safe_name = sanitize_cargo_pkg_name(crate_name);
    let safe_rel = safety::escape_rust_str(&strip_control_and_bidi(source_rel));
    format!(
        "// Shared library crate `{safe_name}` ported from `{safe_rel}`.\n\
// TODO(rustport): move shared types, domain models, and utilities here.\n\n\
pub fn crate_banner() -> &'static str {{\n\
    \"{safe_name}\"\n\
}}\n"
    )
}

/// Generate a config-only Tailwind CSS v3 config scanning Rust UI sources (`./src/**/*.rs`).
pub fn tailwind_v3_config() -> String {
    r#"/** @type {import('tailwindcss').Config} */
module.exports = {
  content: ["./src/**/*.rs", "./index.html"],
  theme: {
    extend: {},
  },
  plugins: [],
};
"#
    .to_string()
}

/// Ensure a Tailwind CSS v4 entry stylesheet contains `@source "./src/**/*.rs";`
/// placed after any leading BOM, comments, `@charset`, and `@import` rules so
/// CSS parsers (including Tailwind v4 / LightningCSS) keep `@import` valid.
pub fn ensure_tailwind_v4_source_directive(css: &str) -> String {
    let bytes = css.as_bytes();
    let len = bytes.len();
    // Comment-stripped check to avoid matching `@source` inside /* ... */ comments.
    let mut uncommented = String::with_capacity(len);
    let mut k = 0;
    while k < len {
        if k + 1 < len && bytes[k] == b'/' && bytes[k + 1] == b'*' {
            k += 2;
            while k + 1 < len && !(bytes[k] == b'*' && bytes[k + 1] == b'/') {
                k += 1;
            }
            k = (k + 2).min(len);
        } else if let Some(ch) = css[k..].chars().next() {
            uncommented.push(ch);
            k += ch.len_utf8();
        } else {
            break;
        }
    }
    if uncommented.contains("@source \"./src/**/*.rs\"")
        || uncommented.contains("@source './src/**/*.rs'")
    {
        return css.to_string();
    }

    // Advance past optional UTF-8 BOM, leading whitespace/comments, `@charset`, and `@import`.
    let mut pos = if css.starts_with('\u{FEFF}') { 3 } else { 0 };
    let mut insert_at = pos;
    loop {
        while pos < len && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos + 1 < len && bytes[pos] == b'/' && bytes[pos + 1] == b'*' {
            pos += 2;
            while pos + 1 < len && !(bytes[pos] == b'*' && bytes[pos + 1] == b'/') {
                pos += 1;
            }
            pos = (pos + 2).min(len);
            insert_at = pos;
            continue;
        }
        let rest_lower = if pos + 8 <= len {
            bytes[pos..pos + 8].to_ascii_lowercase()
        } else {
            bytes[pos..].to_ascii_lowercase()
        };
        if rest_lower.starts_with(b"@charset") || rest_lower.starts_with(b"@import") {
            let mut in_quote: Option<u8> = None;
            while pos < len {
                let b = bytes[pos];
                if let Some(q) = in_quote {
                    if b == b'\\' {
                        pos += 1;
                        if let Some(ch) = css[pos..].chars().next() {
                            pos += ch.len_utf8();
                        }
                        continue;
                    }
                    if b == q {
                        in_quote = None;
                    }
                    pos += 1;
                } else if b == b'"' || b == b'\'' {
                    in_quote = Some(b);
                    pos += 1;
                } else if b == b';' {
                    pos += 1;
                    break;
                } else {
                    pos += 1;
                }
            }
            if pos < len && bytes[pos] == b'\r' {
                pos += 1;
            }
            if pos < len && bytes[pos] == b'\n' {
                pos += 1;
            }
            insert_at = pos;
            continue;
        }
        break;
    }

    let mut out = String::with_capacity(css.len() + 32);
    out.push_str(&css[..insert_at]);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("@source \"./src/**/*.rs\";\n");
    out.push_str(&css[insert_at..]);
    out
}

/// Generate a config-only `Dioxus.toml` CSS hook for Tailwind-enabled Dioxus web scaffolds.
pub fn dioxus_toml(package_name: &str, tailwind_css_path: Option<&str>) -> String {
    let safe_pkg = sanitize_cargo_pkg_name(package_name);
    let style_line = match tailwind_css_path {
        Some(path) if is_safe_style_path(path) => {
            let safe_path = safety::escape_rust_str(&strip_control_and_bidi(path));
            format!("style = [\"{safe_path}\"]\n")
        }
        _ => "style = []\n".to_string(),
    };
    format!(
        r#"[application]
name = "{safe_pkg}"

[web.app]
title = "{safe_pkg}"

[web.resource]
{style_line}"#
    )
}

/// Generate a config-only `Trunk.toml` for Tailwind-enabled Yew/Leptos WASM scaffolds.
pub fn trunk_toml(tailwind_version: Option<&str>, tailwind_css_path: Option<&str>) -> String {
    let ver = match tailwind_version {
        Some("v4") => "v4",
        _ => "v3",
    };
    let css_note = match tailwind_css_path {
        Some(path) if is_safe_style_path(path) => {
            let safe_path = safety::escape_rust_str(&strip_control_and_bidi(path));
            format!("# Tailwind {ver} entry: {safe_path}
")
        }
        _ => format!("# Tailwind {ver} detected
"),
    };
    format!(
        r#"{css_note}# Config-only Trunk scaffold generated by rustport (no subprocesses spawned).
[build]
target = "index.html"
dist = "dist"
"#
    )
}

/// A copied global stylesheet or Tailwind entry wired into generated scaffolds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiredStylesheet {
    /// Output-relative path (e.g. `assets/src/globals.css`).
    pub path: String,
    /// True when Tailwind directives (`@tailwind` / `@import "tailwindcss"`) were detected.
    pub is_tailwind: bool,
}

fn escape_html_attr(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control()
                || matches!(
                    c,
                    '\u{061C}'
                        | '\u{200B}'..='\u{200F}'
                        | '\u{2028}'..='\u{202E}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{FEFF}'
                ) => {}
            c => out.push(c),
        }
    }
    out
}

pub fn index_html(
    framework_id: &str,
    app_title: &str,
    styles: &[WiredStylesheet],
) -> Option<String> {
    if styles.is_empty() || !matches!(framework_id, "leptos" | "yew") {
        return None;
    }
    let safe_title = escape_html_attr(app_title);
    let mut links = String::new();
    for style in styles {
        if !is_safe_style_path(&style.path) {
            continue;
        }
        if style.is_tailwind {
            links.push_str(
                "    <!-- Tailwind entry detected: compile with `npx @tailwindcss/cli` or a Trunk pre-build hook -->\n",
            );
        }
        let href = escape_html_attr(&style.path);
        links.push_str(&format!(
            "    <link data-trunk rel=\"css\" href=\"{href}\" />\n"
        ));
    }
    Some(format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n  <head>\n    <meta charset=\"utf-8\" />\n    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n    <title>{safe_title}</title>\n{links}  </head>\n  <body></body>\n</html>\n"
    ))
}

/// Hard cap on forwarded callbacks declared on Slint's `AppWindow`.
pub const MAX_APPWINDOW_CALLBACKS: usize = 256;

/// One 1-to-1 callback forwarding binding between a converted Slint component and `AppWindow`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlintAppCallbackBinding {
    pub mod_name: String,
    pub comp_callback: String,
    pub app_ident: String,
}

/// Deterministic `AppWindow` callback forwarding plan shared by `ui/app.slint` and `src/main.rs`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlintAppCallbackPlan {
    pub bindings: Vec<SlintAppCallbackBinding>,
    pub overflow_count: usize,
}

impl SlintAppCallbackPlan {
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty() && self.overflow_count == 0
    }

    /// Pure-`std` FNV-1a 64-bit hex digest of planned bindings and overflow count (`None` when empty).
    pub fn fingerprint(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let mut h: u64 = 0xcbf29ce484222325;
        let mix = |hash: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *hash ^= u64::from(b);
                *hash = hash.wrapping_mul(0x100000001b3);
            }
        };
        for b in &self.bindings {
            mix(&mut h, b"B\x1f");
            mix(&mut h, b.mod_name.as_bytes());
            mix(&mut h, b"\x1e");
            mix(&mut h, b.comp_callback.as_bytes());
            mix(&mut h, b"\x1e");
            mix(&mut h, b.app_ident.as_bytes());
            mix(&mut h, b"\n");
        }
        if self.overflow_count > 0 {
            mix(&mut h, b"O\x1f");
            mix(&mut h, self.overflow_count.to_string().as_bytes());
            mix(&mut h, b"\n");
        }
        Some(format!("{h:016x}"))
    }
}

/// Plan deterministic, collision-free `AppWindow` callback identifiers from converted Slint interfaces.
fn is_valid_slint_callback_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub fn plan_slint_app_callbacks(
    interfaces: &[crate::gui_emit::SlintComponentInterface],
) -> SlintAppCallbackPlan {
    let mut sorted: Vec<&crate::gui_emit::SlintComponentInterface> = interfaces.iter().collect();
    sorted.sort_by(|a, b| {
        a.mod_name
            .cmp(&b.mod_name)
            .then_with(|| a.comp_ident.cmp(&b.comp_ident))
    });

    let mut used_canonical: std::collections::HashSet<String> = [
        "title",
        "icon",
        "default_font_size",
        "no_frame",
        "always_on_top",
        "close_requested",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();

    let mut bindings = Vec::new();
    let mut overflow_count = 0usize;

    for iface in sorted {
        for cb_ident in &iface.callbacks {
            if !is_valid_slint_callback_ident(cb_ident) {
                continue;
            }
            if bindings.len() >= MAX_APPWINDOW_CALLBACKS {
                overflow_count += 1;
                continue;
            }
            let raw = format!("{}_{}", iface.mod_name, cb_ident);
            let mut app_ident = crate::gui_emit::sanitize_slint_ident(&raw, &mut used_canonical);
            if crate::safety::is_rust_reserved_ident(&app_ident) {
                let fallback = format!("{app_ident}_cb");
                app_ident = crate::gui_emit::sanitize_slint_ident(&fallback, &mut used_canonical);
            }
            bindings.push(SlintAppCallbackBinding {
                mod_name: iface.mod_name.clone(),
                comp_callback: cb_ident.clone(),
                app_ident,
            });
        }
    }

    SlintAppCallbackPlan {
        bindings,
        overflow_count,
    }
}

/// Options for rendering `src/main.rs` via [`main_rs_with_options`].
#[derive(Debug, Clone, Copy)]
pub struct MainRsOptions<'a> {
    pub framework_id: &'a str,
    pub app_title: &'a str,
    pub converted_mods: &'a [String],
    pub styles: &'a [WiredStylesheet],
    pub slint_callbacks: Option<&'a SlintAppCallbackPlan>,
}

pub fn main_rs(framework_id: &str, app_title: &str, converted_mods: &[String]) -> String {
    main_rs_with_options(&MainRsOptions {
        framework_id,
        app_title,
        converted_mods,
        styles: &[],
        slint_callbacks: None,
    })
}

pub fn main_rs_with_options(opts: &MainRsOptions<'_>) -> String {
    let framework_id = opts.framework_id;
    let app_title = opts.app_title;
    let converted_mods = opts.converted_mods;
    let styles = opts.styles;
    let mod_decls = converted_mods
        .iter()
        .filter(|m| is_safe_mod_ident(m))
        .map(|m| format!("pub mod {m};"))
        .collect::<Vec<_>>()
        .join("\n");
    let safe_title = safety::escape_rust_str(app_title);
    let safe_fmt_title = safety::escape_rust_format_str(app_title);

    match framework_id {
        "dioxus" => {
            let mut style_consts = String::new();
            let mut style_links = String::new();
            for (idx, style) in styles.iter().enumerate() {
                if !is_safe_style_path(&style.path) {
                    continue;
                }
                if style.is_tailwind {
                    style_consts.push_str(
                        "// Tailwind entry detected: compile with `npx @tailwindcss/cli` before bundling.\n",
                    );
                }
                let clean_path = strip_control_and_bidi(&style.path);
                let asset_path = safety::escape_rust_str(&format!(
                    "/{}",
                    clean_path.trim().trim_start_matches('/')
                ));
                style_consts.push_str(&format!(
                    "const STYLE_{idx}: Asset = asset!(\"{asset_path}\");\n"
                ));
                style_links.push_str(&format!(
                    "        document::Stylesheet {{ href: STYLE_{idx} }}\n"
                ));
            }
            if !style_consts.is_empty() {
                style_consts.push('\n');
            }
            format!(
                r#"use dioxus::prelude::*;

{mod_decls}

{style_consts}fn main() {{
    dioxus::launch(App);
}}

#[component]
fn App() -> Element {{
    rsx! {{
{style_links}        main {{
            h1 {{ "{safe_fmt_title}" }}
            p {{ "Ported scaffold generated by rustport (Dioxus RSX / WASM + Desktop)." }}
        }}
    }}
}}
"#
            )
        }
        "leptos" => {
            let style_note = format_index_html_style_note(styles);
            format!(
                r#"{style_note}use leptos::prelude::*;

{mod_decls}

fn main() {{
    mount_to_body(|| {{
        view! {{
            <main>
                <h1>"{safe_title}"</h1>
                <p>"Ported scaffold generated by rustport (Leptos CSR / WASM)."</p>
            </main>
        }}
    }});
}}
"#
            )
        }
        "yew" => {
            let style_note = format_index_html_style_note(styles);
            format!(
                r#"{style_note}use yew::prelude::*;

{mod_decls}

#[function_component(App)]
fn app() -> Html {{
    html! {{
        <main>
            <h1>{{ "{safe_title}" }}</h1>
            <p>{{ "Ported scaffold generated by rustport (Yew CSR / WASM)." }}</p>
        </main>
    }}
}}

fn main() {{
    yew::Renderer::<App>::new().render();
}}
"#
            )
        }
        "egui" => {
            let mut extra_mods = String::new();
            if converted_mods.iter().any(|m| m == "converted") {
                extra_mods.push_str("pub mod converted;\n");
            }
            if converted_mods.iter().any(|m| m == "ui_hints") {
                extra_mods.push_str("pub mod ui_hints;\n");
            }
            if !extra_mods.is_empty() {
                extra_mods.push('\n');
            }
            format!(
                r#"use eframe::egui;

{extra_mods}struct App;

impl eframe::App for App {{
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {{
        egui::CentralPanel::default().show(ctx, |ui| {{
            ui.heading("{safe_title}");
            ui.label("Ported scaffold generated by rustport (egui / eframe).");
        }});
    }}
}}

fn main() -> eframe::Result {{
    let options = eframe::NativeOptions::default();
    eframe::run_native(
        "{safe_title}",
        options,
        Box::new(|_cc| Ok(Box::new(App))),
    )
}}
"#
            )
        }
        "iced" => {
            let mut extra_mods = String::new();
            if converted_mods.iter().any(|m| m == "converted") {
                extra_mods.push_str("pub mod converted;\n");
            }
            if converted_mods.iter().any(|m| m == "ui_hints") {
                extra_mods.push_str("pub mod ui_hints;\n");
            }
            if !extra_mods.is_empty() {
                extra_mods.push('\n');
            }
            format!(
                r#"use iced::widget::{{column, text}};
use iced::{{Element, Task}};

{extra_mods}#[derive(Default)]
struct App;

#[derive(Debug, Clone)]
enum Message {{}}

impl App {{
    fn update(&mut self, _message: Message) -> Task<Message> {{
        Task::none()
    }}

    fn view(&self) -> Element<'_, Message> {{
        column![
            text("{safe_title}").size(28),
            text("Ported scaffold generated by rustport (iced)."),
        ]
        .padding(24)
        .spacing(12)
        .into()
    }}
}}

pub fn main() -> iced::Result {{
    iced::application("{safe_title}", App::update, App::view).run()
}}
"#
            )
        }
        "slint" => {
            let ui_hints_mod = if converted_mods.iter().any(|m| m == "ui_hints") {
                "pub mod ui_hints;\n\n"
            } else {
                ""
            };
            let mut callback_stubs = String::new();
            if let Some(plan) = opts.slint_callbacks {
                for binding in &plan.bindings {
                    let valid_mod = !binding.mod_name.is_empty()
                        && binding.mod_name.len() <= 128
                        && binding
                            .mod_name
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_')
                        && !crate::paths::is_windows_reserved(&binding.mod_name);
                    if !valid_mod
                        || !is_valid_slint_callback_ident(&binding.comp_callback)
                        || !is_valid_slint_callback_ident(&binding.app_ident)
                        || binding.app_ident.contains('-')
                    {
                        continue;
                    }
                    callback_stubs.push_str(&format!(
                        "    app.on_{}(|| {{\n        // TODO(rustport): slint-callback\n    }});\n",
                        binding.app_ident
                    ));
                }
                if plan.overflow_count > 0 {
                    callback_stubs.push_str(&format!(
                        "    // TODO(rustport): {} additional callbacks omitted (cap {MAX_APPWINDOW_CALLBACKS})\n",
                        plan.overflow_count
                    ));
                }
            }
            format!(
                r#"{ui_hints_mod}slint::include_modules!();

fn main() -> Result<(), slint::PlatformError> {{
    let app = AppWindow::new()?;
{callback_stubs}    app.run()
}}
"#
            )
        }
        "tauri" => {
            if converted_mods.iter().any(|m| m == "commands") {
                let comment_title: String = safe_title
                    .chars()
                    .filter(|&c| {
                        !c.is_control()
                            && !matches!(
                                c,
                                '\u{061C}'
                                    | '\u{200B}'..='\u{200F}'
                                    | '\u{2028}'..='\u{202E}'
                                    | '\u{2066}'..='\u{2069}'
                                    | '\u{FEFF}'
                            )
                    })
                    .collect();
                format!(
                    r#"pub mod commands;

// Ported with rustport ({comment_title}).
// TODO(security): Restrict IPC access via Tauri 2 capabilities (`src-tauri/capabilities/*.json`),
// configure a strict CSP in `tauri.conf.json`, keep `withGlobalTauri: false`, and validate all
// IPC arguments/paths inside every handler in `src/commands.rs`.
fn main() {{
    tauri::Builder::default()
        .invoke_handler(commands::invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}}
"#
                )
            } else {
                format!(
                    r#"#[tauri::command]
fn greet(name: &str) -> String {{
    format!("Hello, {{name}}! Ported with rustport ({safe_fmt_title}).")
}}

fn main() {{
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![greet])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}}
"#
                )
            }
        }
        "axum" => {
            if converted_mods.iter().any(|m| m == "routes") {
                format!(
                    r#"pub mod routes;

#[tokio::main]
async fn main() {{
    // TODO(security): Wire authentication/authorization, CORS, request timeouts, rate limiting,
    // and explicit body-size limits before exposing this service beyond loopback (`127.0.0.1`).
    let app = routes::api_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .expect("bind failed");
    let _ = std::io::Write::write_all(
        &mut std::io::stdout(),
        "{safe_title} — listening on http://127.0.0.1:3000\n".as_bytes(),
    );
    axum::serve(listener, app).await.expect("server error");
}}
"#
                )
            } else {
                format!(
                    r#"use axum::{{routing::get, Router}};

async fn root() -> &'static str {{
    "{safe_title} — ported scaffold generated by rustport (Axum)."
}}

#[tokio::main]
async fn main() {{
    let app = Router::new().route("/", get(root));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .expect("bind failed");
    let _ = std::io::Write::write_all(&mut std::io::stdout(), b"Listening on http://127.0.0.1:3000\n");
    axum::serve(listener, app).await.expect("server error");
}}
"#
                )
            }
        }
        _ => unreachable!("unknown framework id"),
    }
}


fn format_index_html_style_note(styles: &[WiredStylesheet]) -> String {
    if styles.is_empty() {
        return String::new();
    }
    let list = styles
        .iter()
        .map(|s| {
            let safe = safety::escape_rust_str(&s.path);
            if s.is_tailwind {
                format!("{safe} (Tailwind)")
            } else {
                safe
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("// Stylesheets wired in index.html: {list}\n")
}

/// Standard `build.rs` for Slint 1.9 (`slint-build = "1.9"`).
pub fn slint_build_rs() -> &'static str {
    "fn main() {\n    slint_build::compile(\"ui/app.slint\").unwrap();\n}\n"
}

/// Standard `ui/app.slint` entrypoint importing converted components with sorted POSIX `/` paths.
/// Rejects unsafe module names and aliases colliding PascalCase component identifiers.
pub fn slint_app_file(
    app_title: &str,
    converted_mods: &[String],
    slint_callbacks: Option<&SlintAppCallbackPlan>,
) -> String {
    let safe_title = crate::gui_emit::escape_slint_string(app_title);
    let mut sorted_mods: Vec<&str> = converted_mods
        .iter()
        .map(String::as_str)
        .filter(|m| {
            !m.is_empty()
                && m.len() <= 128
                && m.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !crate::paths::is_windows_reserved(m)
        })
        .collect();
    sorted_mods.sort_unstable();
    sorted_mods.dedup();

    let mut used_aliases: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut resolved: Vec<(&str, String, String)> = Vec::with_capacity(sorted_mods.len());
    for m in &sorted_mods {
        let comp = crate::gui_emit::slint_component_ident(m);
        let mut local_name = comp.clone();
        if !used_aliases.insert(local_name.to_ascii_lowercase()) {
            let mut idx = 2usize;
            loop {
                let candidate = format!("{comp}{idx}");
                if used_aliases.insert(candidate.to_ascii_lowercase()) {
                    local_name = candidate;
                    break;
                }
                idx += 1;
            }
        }
        resolved.push((m, comp, local_name));
    }

    let mut out = String::from("// Auto-generated by rustport (slint 1.9).\n");
    for (m, comp, local_name) in &resolved {
        if comp == local_name {
            out.push_str(&format!(
                "import {{ {comp} }} from \"./converted/{m}.slint\";\n"
            ));
        } else {
            out.push_str(&format!(
                "import {{ {comp} as {local_name} }} from \"./converted/{m}.slint\";\n"
            ));
        }
    }
    if !resolved.is_empty() {
        out.push('\n');
    }
    out.push_str(&format!(
        "export component AppWindow inherits Window {{\n\
         \x20\x20\x20\x20title: \"{safe_title}\";\n\
         \x20\x20\x20\x20width: 800px;\n\
         \x20\x20\x20\x20height: 600px;\n"
    ));
    let resolved_mods: std::collections::HashSet<&str> =
        resolved.iter().map(|(m, _, _)| *m).collect();
    if let Some(plan) = slint_callbacks {
        for binding in &plan.bindings {
            if !resolved_mods.contains(binding.mod_name.as_str())
                || !is_valid_slint_callback_ident(&binding.comp_callback)
                || !is_valid_slint_callback_ident(&binding.app_ident)
                || binding.app_ident.contains('-')
            {
                continue;
            }
            out.push_str(&format!("    callback {}();\n", binding.app_ident));
        }
        if plan.overflow_count > 0 {
            out.push_str(&format!(
                "    // TODO(rustport): {} additional callbacks omitted (cap {MAX_APPWINDOW_CALLBACKS})\n",
                plan.overflow_count
            ));
        }
    }
    out.push_str(&format!(
        "    VerticalLayout {{\n\
         \x20\x20\x20\x20\x20\x20\x20\x20padding: 24px;\n\
         \x20\x20\x20\x20\x20\x20\x20\x20spacing: 12px;\n\
         \x20\x20\x20\x20\x20\x20\x20\x20Text {{ text: \"{safe_title}\"; font-size: 24px; }}\n"
    ));
    if resolved.is_empty() {
        out.push_str("        Text { text: \"Ported scaffold generated by rustport (Slint).\"; }\n");
    } else {
        for (m, _, local_name) in &resolved {
            let comp_bindings: Vec<&SlintAppCallbackBinding> = slint_callbacks
                .map(|plan| {
                    plan.bindings
                        .iter()
                        .filter(|b| {
                            b.mod_name == *m
                                && is_valid_slint_callback_ident(&b.comp_callback)
                                && is_valid_slint_callback_ident(&b.app_ident)
                                && !b.app_ident.contains('-')
                        })
                        .collect()
                })
                .unwrap_or_default();
            if comp_bindings.is_empty() {
                out.push_str(&format!("        {local_name} {{ }}\n"));
            } else {
                out.push_str(&format!("        {local_name} {{\n"));
                for b in comp_bindings {
                    out.push_str(&format!(
                        "            {} => {{ root.{}(); }}\n",
                        b.comp_callback, b.app_ident
                    ));
                }
                out.push_str("        }\n");
            }
        }
    }
    out.push_str("    }\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDS: &[&str] = &[
        "dioxus", "leptos", "yew", "egui", "iced", "slint", "tauri", "axum",
    ];

    #[test]
    fn cargo_toml_per_framework() {
        let expected_dep = [
            ("dioxus", "dioxus = { version = \"0.6\""),
            ("leptos", "leptos = { version = \"0.7\""),
            ("yew", "yew = { version = \"0.21\""),
            ("egui", "eframe = \"0.31\""),
            ("iced", "iced = \"0.13\""),
            ("slint", "slint = \"1.9\""),
            ("tauri", "tauri = \"2\""),
            ("axum", "axum = \"0.8\""),
        ];
        for (id, dep) in expected_dep {
            let toml = cargo_toml(id, "demo_app");
            assert!(toml.contains("name = \"demo_app\""), "{id}: {toml}");
            assert!(toml.contains("[dependencies]"), "{id}: {toml}");
            assert!(toml.contains(dep), "{id}: {toml}");
        }
        assert!(cargo_toml("tauri", "demo_app").contains("[build-dependencies]"));
        let slint_toml = cargo_toml("slint", "demo_app");
        assert!(slint_toml.contains("[build-dependencies]"), "{slint_toml}");
        assert!(slint_toml.contains("slint-build = \"1.9\""), "{slint_toml}");
        let slint_main = main_rs("slint", "Demo", &[]);
        assert!(slint_main.contains("slint::include_modules!();"), "{slint_main}");
        assert!(!slint_main.contains("slint::slint!"), "{slint_main}");
        assert!(slint_build_rs().contains("slint_build::compile(\"ui/app.slint\")"));
        let app_slint = slint_app_file(
            "Demo \\{x}",
            &["z_card".to_string(), "a_header".to_string(), "app_window".to_string()],
            None,
        );
        let a_pos = app_slint.find("import { AHeader } from \"./converted/a_header.slint\";").expect("a");
        let z_pos = app_slint.find("import { ZCard } from \"./converted/z_card.slint\";").expect("z");
        assert!(a_pos < z_pos, "imports must be sorted: {app_slint}");
        assert!(app_slint.contains("import { AppWindowComponent } from \"./converted/app_window.slint\";"), "{app_slint}");
        assert!(!app_slint.contains("\\{x}"), "title interpolation leaked: {app_slint}");
    }

    #[test]
    fn main_rs_per_framework_with_mods_and_escaped_title() {
        for id in IDS {
            let main = main_rs(id, "Bad \" {title}", &["converted".to_string()]);
            assert!(main.contains("fn main"), "{id}: {main}");
            assert!(!main.contains("Bad \" {title}"), "{id} title not escaped: {main}");
        }
        let dioxus = main_rs("dioxus", "Demo", &["converted".to_string()]);
        assert!(dioxus.contains("pub mod converted;"));
        assert!(dioxus.contains("dioxus::launch(App)"));
        let axum = main_rs("axum", "Demo", &[]);
        assert!(axum.contains("127.0.0.1:3000"));
        assert!(!axum.contains("println!"), "scaffold must stay BrokenPipe-safe");
    }


    #[test]
    fn wires_global_css_and_tailwind_per_web_framework() {
        let styles = vec![
            WiredStylesheet {
                path: "assets/src/globals.css".to_string(),
                is_tailwind: true,
            },
            WiredStylesheet {
                path: "assets/src/theme.css".to_string(),
                is_tailwind: false,
            },
        ];

        let dioxus = main_rs_with_options(&MainRsOptions { framework_id: "dioxus", app_title: "Shop", converted_mods: &[], styles: &styles, slint_callbacks: None });
        assert!(dioxus.contains("const STYLE_0: Asset = asset!(\"/assets/src/globals.css\");"), "{dioxus}");
        assert!(dioxus.contains("document::Stylesheet { href: STYLE_0 }"), "{dioxus}");
        assert!(dioxus.contains("document::Stylesheet { href: STYLE_1 }"), "{dioxus}");
        assert!(dioxus.contains("Tailwind entry detected"), "{dioxus}");
        assert!(index_html("dioxus", "Shop", &styles).is_none());

        for fw in ["leptos", "yew"] {
            let html = index_html(fw, "Shop <Demo>", &styles).expect("index.html");
            assert!(html.contains("<title>Shop &lt;Demo&gt;</title>"), "{html}");
            assert!(html.contains("<link data-trunk rel=\"css\" href=\"assets/src/globals.css\" />"), "{html}");
            assert!(html.contains("<link data-trunk rel=\"css\" href=\"assets/src/theme.css\" />"), "{html}");
            assert!(html.contains("Tailwind entry detected"), "{html}");
            let main = main_rs_with_options(&MainRsOptions { framework_id: fw, app_title: "Shop", converted_mods: &[], styles: &styles, slint_callbacks: None });
            assert!(main.contains("Stylesheets wired in index.html"), "{main}");
            assert!(main.contains("(Tailwind)"), "{main}");
        }
        assert!(index_html("leptos", "Shop", &[]).is_none());
    }

    #[test]
    fn index_html_escapes_single_quotes_and_strips_control_chars() {
        let styles = vec![WiredStylesheet {
            path: "assets/a'b\r\n<script>.css".to_string(),
            is_tailwind: false,
        }];
        let html = index_html("leptos", "My 'App'\n<title>", &styles).unwrap();
        assert!(html.contains("<title>My &#39;App&#39;&lt;title&gt;</title>"), "{html}");
        assert!(
            html.contains("href=\"assets/a&#39;b&lt;script&gt;.css\""),
            "{html}"
        );
    }

    #[test]
    fn hardens_public_template_apis_against_toml_mod_and_style_injection() {
        let toml = cargo_toml("axum", "evil\"\n[dependencies]\nbackdoor = \"1\"");
        assert!(!toml.contains("backdoor = \"1\""), "{toml}");
        assert!(toml.contains(r#"tokio = { version = "1", features = ["rt-multi-thread", "macros", "net"] }"#), "{toml}");

        let main = main_rs(
            "dioxus",
            "Demo",
            &[
                "valid_mod".to_string(),
                "bad; fn pwn() {}".to_string(),
                "#[path = \"x\"] evil".to_string(),
            ],
        );
        assert!(main.contains("pub mod valid_mod;"), "{main}");
        assert!(!main.contains("fn pwn"), "{main}");
        assert!(!main.contains("#[path"), "{main}");

        let styles = vec![
            WiredStylesheet { path: "../../etc/passwd".to_string(), is_tailwind: false },
            WiredStylesheet { path: "https://evil.example/a.css".to_string(), is_tailwind: false },
            WiredStylesheet { path: "assets/safe.css".to_string(), is_tailwind: false },
        ];
        let html = index_html("leptos", "App\u{202E}Title", &styles).unwrap();
        assert!(!html.contains("etc/passwd"), "{html}");
        assert!(!html.contains("evil.example"), "{html}");
        assert!(!html.contains('\u{202E}'), "{html}");
        assert!(html.contains("assets/safe.css"), "{html}");

        let dioxus = main_rs_with_options(&MainRsOptions { framework_id: "dioxus", app_title: "App", converted_mods: &[], styles: &styles, slint_callbacks: None });
        assert!(!dioxus.contains("etc/passwd"), "{dioxus}");
        assert!(!dioxus.contains("evil.example"), "{dioxus}");
        assert!(dioxus.contains("assets/safe.css"), "{dioxus}");

        let axum_main = main_rs("axum", "Api", &["routes".to_string()]);
        assert!(axum_main.contains("TODO(security):"), "{axum_main}");
        let tauri_main = main_rs("tauri", "Desktop", &["commands".to_string()]);
        assert!(tauri_main.contains("TODO(security):"), "{tauri_main}");

        // Edge cases: empty/punctuation/keyword package names, keyword/wildcard mod idents, whitespace/quote style paths
        assert_eq!(sanitize_cargo_pkg_name(""), "app");
        assert_eq!(sanitize_cargo_pkg_name("!!!"), "app");
        assert_eq!(sanitize_cargo_pkg_name("type"), "app_type");
        assert_eq!(sanitize_cargo_pkg_name("fn"), "app_fn");
        assert!(!is_safe_mod_ident("_"));
        assert!(!is_safe_mod_ident("type"));
        assert!(!is_safe_mod_ident("super"));
        assert!(!is_safe_mod_ident("crate"));
        assert!(!is_safe_style_path(" //evil.com/a.css"));
        assert!(!is_safe_style_path("\t\n//evil.com/a.css"));
        assert!(!is_safe_style_path("\u{200B}//evil.com/a.css"));
        assert!(!is_safe_style_path("ht\ttps://evil.com/a.css"));
        assert!(!is_safe_style_path("assets/%2e%2e/secret.css"));
        assert!(!is_safe_style_path("assets/%2Fsecret.css"));
        assert!(!is_safe_style_path("assets/%5c../secret.css"));
        let bidi_styles = [WiredStylesheet {
            path: "assets/a\u{202E}b.css".to_string(),
            is_tailwind: false,
        }];
        let bidi_dioxus = main_rs_with_options(&MainRsOptions {
            framework_id: "dioxus",
            app_title: "App",
            converted_mods: &[],
            styles: &bidi_styles,
            slint_callbacks: None,
        });
        assert!(!bidi_dioxus.contains('\u{202E}'), "{bidi_dioxus}");
        assert!(bidi_dioxus.contains("asset!(\"/assets/ab.css\")"), "{bidi_dioxus}");
    }

    #[test]
    #[should_panic(expected = "unknown framework id")]
    fn unknown_framework_id_panics() {
        let _ = cargo_toml("nope", "demo_app");
    }

    #[test]
    fn tailwind_v4_source_directive_handles_multibyte_escape_in_import() {
        let css = "@import \"a\\\u{00e9}\";\nbody { color: red; }\n";
        let out = ensure_tailwind_v4_source_directive(css);
        assert!(out.contains("@source \"./src/**/*.rs\";"), "{out}");
        let unclosed = "@import \"a\\\u{00e9}";
        let out2 = ensure_tailwind_v4_source_directive(unclosed);
        assert!(out2.contains("@source \"./src/**/*.rs\";"), "{out2}");
    }

    #[test]
    fn pins_eframe_031_and_iced_013_application_task() {
        let egui_toml = cargo_toml("egui", "demo_egui");
        assert!(egui_toml.contains("eframe = \"0.31\""), "{egui_toml}");

        let iced_toml = cargo_toml("iced", "demo_iced");
        assert!(iced_toml.contains("iced = \"0.13\""), "{iced_toml}");

        let iced_main = main_rs("iced", "Demo Iced", &[]);
        assert!(iced_main.contains("use iced::{Element, Task};"), "{iced_main}");
        assert!(iced_main.contains("Task::none()"), "{iced_main}");
        assert!(
            iced_main.contains("iced::application(\"Demo Iced\", App::update, App::view).run()"),
            "{iced_main}"
        );
    }

    #[test]
    fn slint_app_file_validates_mods_and_aliases_collisions() {
        let slint = slint_app_file(
            "App",
            &[
                "../evil\"".to_string(),
                "con".to_string(),
                "a_b".to_string(),
                "ab".to_string(),
            ],
            None,
        );
        assert!(!slint.contains("evil"), "unsafe module leaked: {slint}");
        assert!(!slint.contains("con.slint"), "Windows reserved mod leaked: {slint}");
        assert!(slint.contains("import { AB } from \"./converted/a_b.slint\";"), "{slint}");
        assert!(slint.contains("import { Ab as AB2 } from \"./converted/ab.slint\";")
            || slint.contains("import { AB as AB2 } from \"./converted/ab.slint\";")
            || slint.contains("as Ab2")
            || slint.contains("as AB2"), "{slint}");
    }

    #[test]
    fn plan_slint_app_callbacks_and_slint_app_file_skip_hostile_callback_idents() {
        let ifaces = vec![crate::gui_emit::SlintComponentInterface {
            mod_name: "card".to_string(),
            comp_ident: "Card".to_string(),
            callbacks: vec![
                "on_save".to_string(),
                "evil(); } Window { /*".to_string(),
                "".to_string(),
                "123bad".to_string(),
            ],
        }];
        let plan = plan_slint_app_callbacks(&ifaces);
        assert_eq!(plan.bindings.len(), 1);
        assert_eq!(plan.bindings[0].comp_callback, "on_save");

        let hostile_plan = SlintAppCallbackPlan {
            bindings: vec![SlintAppCallbackBinding {
                mod_name: "card".to_string(),
                comp_callback: "x => { evil(); }\n//".to_string(),
                app_ident: "card_x".to_string(),
            }],
            overflow_count: 0,
        };
        let app = slint_app_file("Demo", &["card".to_string()], Some(&hostile_plan));
        assert!(!app.contains("evil()"), "{app}");
    }

    #[test]
    fn plan_slint_app_callbacks_deduplicates_collisions_keywords_and_caps_at_256() {
        use crate::gui_emit::SlintComponentInterface;

        let interfaces = vec![
            SlintComponentInterface {
                mod_name: "a_b".to_string(),
                comp_ident: "AB".to_string(),
                callbacks: vec!["c".to_string(), "foo-bar".to_string()],
            },
            SlintComponentInterface {
                mod_name: "a".to_string(),
                comp_ident: "A".to_string(),
                callbacks: vec!["b_c".to_string(), "b_foo_bar".to_string()],
            },
            SlintComponentInterface {
                mod_name: "".to_string(),
                comp_ident: "Component".to_string(),
                callbacks: vec!["title".to_string(), "match".to_string(), "close_requested".to_string()],
            },
        ];

        let plan = plan_slint_app_callbacks(&interfaces);
        assert_eq!(plan.overflow_count, 0);
        assert_eq!(plan.bindings.len(), 7);

        let app_idents: std::collections::HashSet<&str> =
            plan.bindings.iter().map(|b| b.app_ident.as_str()).collect();
        assert_eq!(app_idents.len(), 7, "all AppWindow callback idents must be distinct: {:?}", plan.bindings);
        assert!(!app_idents.contains("title"), "Window built-in must not collide: {:?}", plan.bindings);
        assert!(!app_idents.contains("close_requested"), "Window built-in must not collide: {:?}", plan.bindings);
        assert!(!app_idents.contains("match"), "Rust keyword must not collide: {:?}", plan.bindings);

        // Verify deterministic sorting by mod_name ("", "a", "a_b") -> a.b_c gets a_b_c, a_b.c gets a_b_c_2
        let a_binding = plan.bindings.iter().find(|b| b.mod_name == "a" && b.comp_callback == "b_c").unwrap();
        let ab_binding = plan.bindings.iter().find(|b| b.mod_name == "a_b" && b.comp_callback == "c").unwrap();
        assert_eq!(a_binding.app_ident, "a_b_c");
        assert_eq!(ab_binding.app_ident, "a_b_c_2");

        // Verify 1-to-1 matching between ui/app.slint and src/main.rs
        let mods = vec!["a".to_string(), "a_b".to_string()];
        let app_slint = slint_app_file("Demo", &mods, Some(&plan));
        let main = main_rs_with_options(&MainRsOptions {
            framework_id: "slint",
            app_title: "Demo",
            converted_mods: &mods,
            styles: &[],
            slint_callbacks: Some(&plan),
        });
        assert!(app_slint.contains("callback a_b_c();"), "{app_slint}");
        assert!(app_slint.contains("callback a_b_c_2();"), "{app_slint}");
        assert!(app_slint.contains("b_c => { root.a_b_c(); }"), "{app_slint}");
        assert!(app_slint.contains("c => { root.a_b_c_2(); }"), "{app_slint}");
        assert!(main.contains("app.on_a_b_c(|| {"), "{main}");
        assert!(main.contains("app.on_a_b_c_2(|| {"), "{main}");
        assert!(main.contains("// TODO(rustport): slint-callback"), "{main}");

        // Verify > 256 cap truncation
        let many_cbs: Vec<String> = (0..260).map(|i| format!("act_{i}")).collect();
        let big_plan = plan_slint_app_callbacks(&[SlintComponentInterface {
            mod_name: "panel".to_string(),
            comp_ident: "Panel".to_string(),
            callbacks: many_cbs,
        }]);
        assert_eq!(big_plan.bindings.len(), MAX_APPWINDOW_CALLBACKS);
        assert_eq!(big_plan.overflow_count, 4);
        assert!(big_plan.fingerprint().is_some());

        let big_slint = slint_app_file("Big", &["panel".to_string()], Some(&big_plan));
        let big_main = main_rs_with_options(&MainRsOptions {
            framework_id: "slint",
            app_title: "Big",
            converted_mods: &["panel".to_string()],
            styles: &[],
            slint_callbacks: Some(&big_plan),
        });
        assert_eq!(
            big_slint.matches("additional callbacks omitted (cap 256)").count(),
            1,
            "{big_slint}"
        );
        assert_eq!(
            big_main.matches("additional callbacks omitted (cap 256)").count(),
            1,
            "{big_main}"
        );
    }

    #[test]
    fn slint_app_file_skips_hostile_callback_idents() {
        let hostile_plan = SlintAppCallbackPlan {
            bindings: vec![
                SlintAppCallbackBinding {
                    mod_name: "hero".to_string(),
                    comp_callback: "save_clicked".to_string(),
                    app_ident: "ok(); } // injected".to_string(),
                },
                SlintAppCallbackBinding {
                    mod_name: "hero".to_string(),
                    comp_callback: "bad => { panic }".to_string(),
                    app_ident: "hero_dangling".to_string(),
                },
                SlintAppCallbackBinding {
                    mod_name: "hero".to_string(),
                    comp_callback: "valid_cb".to_string(),
                    app_ident: "hero_valid_cb".to_string(),
                },
                SlintAppCallbackBinding {
                    mod_name: "only_bad".to_string(),
                    comp_callback: "evil();".to_string(),
                    app_ident: "only_bad_evil".to_string(),
                },
            ],
            overflow_count: 0,
        };
        let app_slint = slint_app_file(
            "Demo",
            &["hero".to_string(), "only_bad".to_string()],
            Some(&hostile_plan),
        );
        assert!(!app_slint.contains("injected"), "{app_slint}");
        assert!(!app_slint.contains("hero_dangling"), "{app_slint}");
        assert!(!app_slint.contains("panic"), "{app_slint}");
        assert!(!app_slint.contains("only_bad_evil"), "{app_slint}");
        assert!(app_slint.contains("callback hero_valid_cb();"), "{app_slint}");
        assert!(app_slint.contains("valid_cb => { root.hero_valid_cb(); }"), "{app_slint}");
        assert!(app_slint.contains("OnlyBad { }"), "{app_slint}");
    }

    #[test]
    fn main_rs_and_slint_app_file_skip_unresolved_empty_and_hyphenated_callback_idents() {
        let plan = SlintAppCallbackPlan {
            bindings: vec![
                SlintAppCallbackBinding {
                    mod_name: "hero".to_string(),
                    comp_callback: "on_save".to_string(),
                    app_ident: "hero_on_save".to_string(),
                },
                SlintAppCallbackBinding {
                    mod_name: "hero".to_string(),
                    comp_callback: "bad-cb".to_string(),
                    app_ident: "hero-bad".to_string(),
                },
                SlintAppCallbackBinding {
                    mod_name: "".to_string(),
                    comp_callback: "orphan".to_string(),
                    app_ident: "orphan_cb".to_string(),
                },
                SlintAppCallbackBinding {
                    mod_name: "missing_mod".to_string(),
                    comp_callback: "click".to_string(),
                    app_ident: "missing_click".to_string(),
                },
            ],
            overflow_count: 0,
        };
        let mods = vec!["hero".to_string()];
        let app = slint_app_file("Demo", &mods, Some(&plan));
        assert!(app.contains("callback hero_on_save();"), "{app}");
        assert!(!app.contains("hero-bad"), "{app}");
        assert!(!app.contains("orphan_cb"), "{app}");
        assert!(!app.contains("missing_click"), "{app}");

        let main = main_rs_with_options(&MainRsOptions {
            framework_id: "slint",
            app_title: "Demo",
            converted_mods: &[],
            styles: &[],
            slint_callbacks: Some(&plan),
        });
        assert!(main.contains("app.on_hero_on_save(|| {"), "{main}");
        assert!(!main.contains("hero-bad"), "{main}");
        assert!(!main.contains("orphan_cb"), "{main}");
    }
}
