//! Scaffold Cargo.toml and src/main.rs templates for supported Rust target frameworks.

use crate::safety;

pub fn cargo_toml(framework_id: &str, package_name: &str) -> String {
    cargo_toml_with_routes(framework_id, package_name, false)
}

pub fn cargo_toml_with_routes(
    framework_id: &str,
    package_name: &str,
    has_routes: bool,
) -> String {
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
edition = "2021"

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
            format!(
                r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "2021"

[dependencies]
leptos = {{ version = "0.7", features = ["csr"] }}
{router}"#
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
edition = "2021"

[dependencies]
yew = {{ version = "0.21", features = ["csr"] }}
{router}"#
            )
        }
        "egui" => format!(
            r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "2021"

[dependencies]
eframe = "0.31"
"#
        ),
        "iced" => format!(
            r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "2021"

[dependencies]
iced = "0.13"
"#
        ),
        "slint" => format!(
            r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "2021"

[dependencies]
slint = "1.9"
"#
        ),
        "tauri" => format!(
            r#"[package]
name = "{package_name}"
version = "0.1.0"
edition = "2021"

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
edition = "2021"

[dependencies]
axum = "0.8"
tokio = {{ version = "1", features = ["full"] }}
"#
        ),
        _ => unreachable!("unknown framework id"),
    }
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
            c if c.is_control() => {}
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

pub fn main_rs(framework_id: &str, app_title: &str, converted_mods: &[String]) -> String {
    main_rs_with_styles(framework_id, app_title, converted_mods, &[])
}

pub fn main_rs_with_styles(
    framework_id: &str,
    app_title: &str,
    converted_mods: &[String],
    styles: &[WiredStylesheet],
) -> String {
    let mod_decls = converted_mods
        .iter()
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
                if style.is_tailwind {
                    style_consts.push_str(
                        "// Tailwind entry detected: compile with `npx @tailwindcss/cli` before bundling.\n",
                    );
                }
                let asset_path = safety::escape_rust_str(&format!(
                    "/{}",
                    style.path.trim_start_matches('/')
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
            let ui_hints_mod = if converted_mods.iter().any(|m| m == "ui_hints") {
                "pub mod ui_hints;\n\n"
            } else {
                ""
            };
            format!(
                r#"use eframe::egui;

{ui_hints_mod}struct App;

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
            let ui_hints_mod = if converted_mods.iter().any(|m| m == "ui_hints") {
                "pub mod ui_hints;\n\n"
            } else {
                ""
            };
            format!(
                r#"use iced::widget::{{column, text}};
use iced::Element;

{ui_hints_mod}#[derive(Default)]
struct App;

#[derive(Debug, Clone)]
enum Message {{}}

impl App {{
    fn update(&mut self, _message: Message) {{}}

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
    iced::run("{safe_title}", App::update, App::view)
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
            format!(
                r#"{ui_hints_mod}slint::slint! {{
    export component AppWindow inherits Window {{
        title: "{safe_title}";
        width: 640px;
        height: 400px;
        VerticalLayout {{
            padding: 24px;
            Text {{ text: "{safe_title}"; font-size: 24px; }}
            Text {{ text: "Ported scaffold generated by rustport (Slint)."; }}
        }}
    }}
}}

fn main() -> Result<(), slint::PlatformError> {{
    let app = AppWindow::new()?;
    app.run()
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

        let dioxus = main_rs_with_styles("dioxus", "Shop", &[], &styles);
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
            let main = main_rs_with_styles(fw, "Shop", &[], &styles);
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
    #[should_panic(expected = "unknown framework id")]
    fn unknown_framework_id_panics() {
        let _ = cargo_toml("nope", "demo_app");
    }
}
