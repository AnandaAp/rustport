//! Target Rust framework catalog with descriptions, pros/cons, and scaffolds.

use std::io::{self, BufRead, IsTerminal, Write};

use crate::json;
use crate::templates;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HtmlTarget {
    DioxusRsx,
    LeptosView,
    YewHtml,
    None,
}

#[derive(Debug, Clone)]
pub struct FrameworkInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub targets: &'static [&'static str],
    pub description: &'static str,
    pub pros: &'static [&'static str],
    pub cons: &'static [&'static str],
    pub best_for: &'static str,
    pub html_target: HtmlTarget,
    pub maturity: &'static str,
}

impl FrameworkInfo {
    pub fn to_json(&self) -> String {
        format!(
            concat!(
                "{{",
                "\"id\": {}, ",
                "\"name\": {}, ",
                "\"category\": {}, ",
                "\"targets\": {}, ",
                "\"description\": {}, ",
                "\"pros\": {}, ",
                "\"cons\": {}, ",
                "\"best_for\": {}, ",
                "\"maturity\": {}, ",
                "\"auto_html_convert\": {}",
                "}}"
            ),
            json::escape(self.id),
            json::escape(self.name),
            json::escape(self.category),
            json::str_array(self.targets),
            json::escape(self.description),
            json::str_array(self.pros),
            json::str_array(self.cons),
            json::escape(self.best_for),
            json::escape(self.maturity),
            !matches!(self.html_target, HtmlTarget::None),
        )
    }

    pub fn cargo_toml(&self, package_name: &str) -> String {
        templates::cargo_toml(self.id, package_name)
    }

    pub fn main_rs(&self, app_title: &str, converted_mods: &[String]) -> String {
        templates::main_rs(self.id, app_title, converted_mods)
    }
}

pub const FRAMEWORKS: &[FrameworkInfo] = &[
    FrameworkInfo {
        id: "dioxus",
        name: "Dioxus",
        category: "Cross-platform (Web WASM + Desktop + Mobile)",
        targets: &["web-wasm", "desktop", "mobile", "ssr"],
        description: "React-inspired pure Rust framework (RSX + hooks) for building a single codebase targeting Web (WASM), Desktop, and Mobile.",
        pros: &[
            "Single codebase for Web (WASM), Desktop, and Mobile",
            "RSX syntax and hooks feel familiar to React/JS developers",
            "Supports automatic HTML/JSX/SFC -> RSX conversion in rustport",
            "Fullstack SSR and server functions available out of the box",
        ],
        cons: &[
            "Ready-made UI component ecosystem is smaller than React/npm",
            "Compile times are heavier than JS/Vite toolchains",
            "WASM bundle size is larger than vanilla JS frontends",
        ],
        best_for: "Web and desktop apps aiming for a 100% pure Rust single codebase.",
        html_target: HtmlTarget::DioxusRsx,
        maturity: "High (active)",
    },
    FrameworkInfo {
        id: "leptos",
        name: "Leptos",
        category: "Web Fullstack (WASM)",
        targets: &["web-wasm", "ssr", "hydration"],
        description: "Pure Rust web framework with fine-grained reactive signals (similar to SolidJS), supporting CSR, SSR, and hydration.",
        pros: &[
            "High web runtime performance without a virtual DOM",
            "Integrated SSR, hydration, and server functions",
            "Supports automatic HTML/JSX/SFC -> view! conversion in rustport",
            "Clean, ergonomic signal-based state management",
        ],
        cons: &[
            "Web-focused rather than native desktop GUI",
            "Steeper learning curve for macros, lifetimes, and signals",
            "Longer compile times on large projects",
        ],
        best_for: "Modern fullstack web apps and SaaS built 100% in Rust + WASM.",
        html_target: HtmlTarget::LeptosView,
        maturity: "High (active)",
    },
    FrameworkInfo {
        id: "yew",
        name: "Yew",
        category: "Web (WASM)",
        targets: &["web-wasm", "ssr"],
        description: "Mature pure Rust WASM web framework with React/Elm-inspired component patterns and the html! macro.",
        pros: &[
            "Extensive community documentation and real-world examples",
            "Stable, straightforward component architecture",
            "Supports automatic HTML/JSX/SFC -> html! conversion in rustport",
        ],
        cons: &[
            "Feature cadence is slower than Dioxus and Leptos",
            "Virtual DOM overhead is heavier than fine-grained signals",
            "Does not target native desktop directly",
        ],
        best_for: "Pure Rust web SPAs prioritizing stability and community references.",
        html_target: HtmlTarget::YewHtml,
        maturity: "Mature",
    },
    FrameworkInfo {
        id: "egui",
        name: "egui (eframe)",
        category: "Desktop + Web WASM (Immediate Mode)",
        targets: &["desktop", "web-wasm"],
        description: "Fast pure Rust immediate-mode GUI that compiles cleanly to native Desktop and Web (WASM via WebGL/WebGPU).",
        pros: &[
            "Fast to build internal tools, dashboards, inspectors, and editors",
            "Runs on both native Desktop and Web WASM from one codebase",
            "Minimal setup and fast iteration for a Rust GUI framework",
        ],
        cons: &[
            "Not suited for pixel-perfect HTML/CSS layouts or SEO websites",
            "Complex visual styling is more limited than web CSS",
            "Less suited for consumer mobile apps",
        ],
        best_for: "Internal tools, debug dashboards, audio/video/3D editors, and dev utilities.",
        html_target: HtmlTarget::None,
        maturity: "High (active)",
    },
    FrameworkInfo {
        id: "iced",
        name: "iced",
        category: "Desktop + Web WASM (Retained / Elm-like)",
        targets: &["desktop", "web-wasm"],
        description: "Cross-platform pure Rust GUI using an Elm-inspired architecture (State -> Update -> View) with a native GPU renderer.",
        pros: &[
            "Clean, predictable Elm-style unidirectional state architecture",
            "Smooth native GPU rendering with low memory usage",
            "Battle-tested in large projects (e.g. COSMIC Desktop)",
        ],
        cons: &[
            "Smaller widget ecosystem than web or Qt",
            "Requires UI redesign when porting from HTML/CSS",
            "API still sees breaking changes across releases",
        ],
        best_for: "Modern native desktop apps with strict, predictable state management.",
        html_target: HtmlTarget::None,
        maturity: "Medium-High (active)",
    },
    FrameworkInfo {
        id: "slint",
        name: "Slint",
        category: "Desktop + Embedded + Web WASM",
        targets: &["desktop", "embedded", "web-wasm"],
        description: "Declarative GUI toolkit using the .slint markup language compiled to lightweight native Rust code.",
        pros: &[
            "Very lightweight footprint for desktop and embedded devices",
            "Clear separation between UI markup (.slint) and Rust logic",
            "Live preview and strong tooling support",
        ],
        cons: &[
            "Requires learning the .slint DSL",
            "Does not convert HTML/CSS directly",
            "Commercial licensing terms should be reviewed (GPL / Royalty-free)",
        ],
        best_for: "Lightweight native desktop apps, kiosks, IoT, and embedded UIs.",
        html_target: HtmlTarget::None,
        maturity: "High (active)",
    },
    FrameworkInfo {
        id: "tauri",
        name: "Tauri v2",
        category: "Hybrid Desktop (Rust backend + Web UI)",
        targets: &["desktop", "mobile"],
        description: "Lightweight Electron alternative: Rust core/backend paired with your existing Web UI (HTML/CSS/JS/React/Vue).",
        pros: &[
            "Fastest migration path for Electron/Web apps while keeping the UI identical",
            "Much smaller installer size and RAM footprint than Electron",
            "Uses the operating system's native WebView",
        ],
        cons: &[
            "UI layer remains HTML/CSS/JS rather than 100% pure Rust",
            "Minor rendering differences across OS WebViews (WebKitGTK vs WebView2)",
            "Still requires a frontend build step if the UI uses a JS framework",
        ],
        best_for: "Migrating Electron or web apps to lightweight desktop without rewriting the UI.",
        html_target: HtmlTarget::None,
        maturity: "High (production)",
    },
    FrameworkInfo {
        id: "axum",
        name: "Axum",
        category: "Web Backend / API (serve static UI)",
        targets: &["server", "api", "ssr"],
        description: "Pure Rust async HTTP/API framework built on Tokio and Tower. Ideal for porting the backend first while keeping the existing frontend.",
        pros: &[
            "Fast, memory-efficient, and production-hardened",
            "Great fit for incremental migration (strangler pattern)",
            "Mature Tower middleware ecosystem",
        ],
        cons: &[
            "Server/API layer only; does not provide a client GUI",
            "Async Tokio and lifetime concepts have an initial learning curve",
        ],
        best_for: "Porting Node/Python/Go/PHP backends to Rust while preserving the web UI.",
        html_target: HtmlTarget::None,
        maturity: "High (production)",
    },
];

pub fn find(id: &str) -> Option<&'static FrameworkInfo> {
    let needle = id.trim().to_ascii_lowercase();
    FRAMEWORKS.iter().find(|f| f.id == needle)
}

pub fn format_table_human() -> String {
    let mut out = String::from("Available target Rust frameworks:\n\n");
    for (idx, fw) in FRAMEWORKS.iter().enumerate() {
        out.push_str(&format!(
            "[{n}] {name} ({id}) — {cat}\n",
            n = idx + 1,
            name = fw.name,
            id = fw.id,
            cat = fw.category
        ));
        out.push_str(&format!("    Targets     : {}\n", fw.targets.join(", ")));
        out.push_str(&format!("    Description : {}\n", fw.description));
        out.push_str("    Pros        :\n");
        for p in fw.pros {
            out.push_str(&format!("      + {p}\n"));
        }
        out.push_str("    Cons        :\n");
        for c in fw.cons {
            out.push_str(&format!("      - {c}\n"));
        }
        out.push_str(&format!("    Best for    : {}\n\n", fw.best_for));
    }
    out
}

pub fn render_json() -> String {
    let items: Vec<String> = FRAMEWORKS.iter().map(|f| f.to_json()).collect();
    format!(
        "{{\n  \"schema_version\": 1,\n  \"frameworks\": [\n    {}\n  ]\n}}",
        items.join(",\n    ")
    )
}

/// Interactive framework picker for human terminal sessions.
/// Returns `Err` if stdin is not a TTY (agent-safety: never hang waiting for input).
pub fn prompt_interactive() -> Result<&'static FrameworkInfo, String> {
    if !io::stdin().is_terminal() {
        return Err(
            "non-interactive stdin detected: pass --framework <id> (run `rustport frameworks` to list options)"
                .to_string(),
        );
    }

    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(format_table_human().as_bytes());
    let _ = write!(stdout, "Select framework (1-{} or ID): ", FRAMEWORKS.len());
    stdout.flush().map_err(|e| e.to_string())?;
    drop(stdout);

    let mut buf = Vec::new();
    let stdin = io::stdin();
    std::io::Read::take(stdin.lock(), 1024)
        .read_until(b'\n', &mut buf)
        .map_err(|e| format!("failed to read selection: {e}"))?;
    let line = String::from_utf8_lossy(&buf);
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err("no framework selected".to_string());
    }
    if let Ok(num) = trimmed.parse::<usize>() {
        if num >= 1 && num <= FRAMEWORKS.len() {
            return Ok(&FRAMEWORKS[num - 1]);
        }
    }
    find(trimmed).ok_or_else(|| format!("unknown framework selection: '{trimmed}'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_known_frameworks() {
        assert!(find("dioxus").is_some());
        assert!(find("LEPTOS").is_some());
        assert!(find("nonexistent").is_none());
    }

    #[test]
    fn generates_valid_cargo_toml_and_main() {
        for fw in FRAMEWORKS {
            let cargo = fw.cargo_toml("demo_app");
            assert!(cargo.contains("name = \"demo_app\""));
            let main = fw.main_rs("Demo App", &[]);
            assert!(main.contains("fn main"));
        }
    }
}
