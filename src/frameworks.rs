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
            matches!(self.html_target, HtmlTarget::None) == false,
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
        description: "Framework pure Rust bergaya React (RSX + hooks) untuk membangun satu codebase yang berjalan di Web (WASM), Desktop, dan Mobile.",
        pros: &[
            "Satu codebase untuk Web (WASM), Desktop, dan Mobile",
            "Sintaks RSX & hooks familiar bagi developer React/JS",
            "Mendukung auto-convert HTML -> RSX dari rustport",
            "Fullstack SSR + server functions tersedia",
        ],
        cons: &[
            "Ekosistem komponen UI siap pakai belum selengkap React/npm",
            "Waktu kompilasi lebih berat dibanding JS/Vite",
            "Ukuran bundle WASM lebih besar dari frontend vanilla JS",
        ],
        best_for: "Aplikasi web & desktop yang ingin 100% pure Rust dari satu codebase.",
        html_target: HtmlTarget::DioxusRsx,
        maturity: "High (active)",
    },
    FrameworkInfo {
        id: "leptos",
        name: "Leptos",
        category: "Web Fullstack (WASM)",
        targets: &["web-wasm", "ssr", "hydration"],
        description: "Framework web pure Rust dengan fine-grained reactive signals (mirip SolidJS), mendukung CSR, SSR, dan hydration.",
        pros: &[
            "Performa web sangat tinggi tanpa virtual DOM",
            "SSR + hydration + server functions terintegrasi",
            "Mendukung auto-convert HTML -> view! dari rustport",
            "Ergonomi state management (signals) sangat rapi",
        ],
        cons: &[
            "Fokus ke Web, bukan GUI desktop native",
            "Kurva belajar macro & lifetime/signals cukup tinggi",
            "Compile time cukup lama untuk project besar",
        ],
        best_for: "Aplikasi web modern / SaaS fullstack 100% Rust + WASM.",
        html_target: HtmlTarget::LeptosView,
        maturity: "High (active)",
    },
    FrameworkInfo {
        id: "yew",
        name: "Yew",
        category: "Web (WASM)",
        targets: &["web-wasm", "ssr"],
        description: "Framework web WASM pure Rust yang matang dengan pola komponen mirip React/Elm dan macro html!.",
        pros: &[
            "Dokumentasi dan contoh komunitas sangat banyak",
            "Pola komponen stabil & mudah dipahami",
            "Mendukung auto-convert HTML -> html! dari rustport",
        ],
        cons: &[
            "Perkembangan fitur baru lebih lambat dari Dioxus/Leptos",
            "Virtual DOM cenderung lebih berat daripada signals Leptos",
            "Tidak menarget desktop native secara langsung",
        ],
        best_for: "SPA web pure Rust yang mengutamakan stabilitas dan referensi komunitas.",
        html_target: HtmlTarget::YewHtml,
        maturity: "Mature",
    },
    FrameworkInfo {
        id: "egui",
        name: "egui (eframe)",
        category: "Desktop + Web WASM (Immediate Mode)",
        targets: &["desktop", "web-wasm"],
        description: "Immediate-mode GUI pure Rust yang super cepat dan bisa dikompilasi ke Desktop native maupun Web (WASM via WebGL/WebGPU).",
        pros: &[
            "Sangat mudah membuat tool, dashboard, inspector, dan editor",
            "Satu codebase jalan di Desktop & Web WASM",
            "Setup minimal dan build cepat untuk kategori GUI Rust",
        ],
        cons: &[
            "Bukan untuk UI HTML/CSS pixel-perfect atau website SEO",
            "Styling kompleks lebih terbatas dibanding web CSS",
            "Kurang cocok untuk aplikasi mobile konsumen",
        ],
        best_for: "Internal tools, debug dashboard, audio/video/3D editor, dev utilities.",
        html_target: HtmlTarget::None,
        maturity: "High (active)",
    },
    FrameworkInfo {
        id: "iced",
        name: "iced",
        category: "Desktop + Web WASM (Retained / Elm-like)",
        targets: &["desktop", "web-wasm"],
        description: "GUI cross-platform pure Rust berarsitektur Elm (State -> Update -> View) dengan renderer GPU native.",
        pros: &[
            "Arsitektur sangat bersih dan predictable (ala Elm)",
            "Rendering native GPU mulus dan hemat RAM",
            "Dipakai oleh proyek besar (mis. COSMIC Desktop)",
        ],
        cons: &[
            "Ekosistem widget lebih kecil dari web/Qt",
            "Perlu desain ulang jika UI asal berbasis HTML/CSS",
            "API masih sering mengalami breaking change antar rilis",
        ],
        best_for: "Aplikasi desktop native modern dengan arsitektur state ketat.",
        html_target: HtmlTarget::None,
        maturity: "Medium-High (active)",
    },
    FrameworkInfo {
        id: "slint",
        name: "Slint",
        category: "Desktop + Embedded + Web WASM",
        targets: &["desktop", "embedded", "web-wasm"],
        description: "Toolkit GUI deklaratif dengan bahasa markup .slint yang terkompilasi ke kode Rust native yang sangat ringan.",
        pros: &[
            "Sangat ringan untuk desktop dan perangkat embedded",
            "Pemisahan tegas antara tampilan (.slint) dan logic (Rust)",
            "Mendukung live preview & toolchain profesional",
        ],
        cons: &[
            "Perlu belajar sintaks DSL .slint tersendiri",
            "Tidak mengonversi HTML/CSS secara langsung",
            "Lisensi komersial perlu diperhatikan untuk kasus tertentu (GPL/Royalty-free)",
        ],
        best_for: "Aplikasi desktop native ringan, kiosk, IoT, dan embedded UI.",
        html_target: HtmlTarget::None,
        maturity: "High (active)",
    },
    FrameworkInfo {
        id: "tauri",
        name: "Tauri v2",
        category: "Hybrid Desktop (Rust backend + Web UI)",
        targets: &["desktop", "mobile"],
        description: "Pengganti Electron super ringan: core/backend di Rust, tampilan tetap memakai Web UI (HTML/CSS/JS/React/Vue) yang sudah ada.",
        pros: &[
            "Paling cepat untuk memporting Electron/Web app dengan UI 100% identik",
            "Ukuran installer & konsumsi RAM jauh lebih kecil dari Electron",
            "Memanfaatkan WebView bawaan OS",
        ],
        cons: &[
            "Bukan 100% pure Rust di lapisan UI (UI tetap HTML/CSS/JS)",
            "Perbedaan minor antar WebView OS (WebKitGTK vs WebView2)",
            "Perlu Node/frontend build jika UI asalnya pakai framework JS",
        ],
        best_for: "Migrasi Electron / web app ke desktop ringan tanpa menulis ulang UI.",
        html_target: HtmlTarget::None,
        maturity: "High (production)",
    },
    FrameworkInfo {
        id: "axum",
        name: "Axum",
        category: "Web Backend / API (serve static UI)",
        targets: &["server", "api", "ssr"],
        description: "Framework HTTP/API async pure Rust di atas Tokio & Tower. Ideal untuk porting backend dulu sambil mempertahankan frontend lama.",
        pros: &[
            "Sangat cepat, hemat RAM, dan aman untuk produksi",
            "Cocok untuk migrasi bertahap (strangler pattern)",
            "Ekosistem middleware Tower sangat matang",
        ],
        cons: &[
            "Hanya lapisan server/API, tidak menyediakan GUI client",
            "Konsep async Tokio/lifetime bisa menantang bagi pemula Rust",
        ],
        best_for: "Porting backend Node/Python/Go/PHP ke Rust dengan UI web tetap.",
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
        out.push_str(&format!("    Targets   : {}\n", fw.targets.join(", ")));
        out.push_str(&format!("    Deskripsi : {}\n", fw.description));
        out.push_str("    Plus      :\n");
        for p in fw.pros {
            out.push_str(&format!("      + {p}\n"));
        }
        out.push_str("    Minus     :\n");
        for c in fw.cons {
            out.push_str(&format!("      - {c}\n"));
        }
        out.push_str(&format!("    Cocok untuk: {}\n\n", fw.best_for));
    }
    out
}

pub fn render_table_human() {
    let mut out = io::stdout().lock();
    let _ = out.write_all(format_table_human().as_bytes()).and_then(|_| out.flush());
}

pub fn render_json() -> String {
    let items: Vec<String> = FRAMEWORKS.iter().map(|f| f.to_json()).collect();
    format!("{{\n  \"frameworks\": [\n    {}\n  ]\n}}", items.join(",\n    "))
}

/// Interactive framework picker for human terminal sessions.
/// Returns `None` if stdin is not a TTY (agent-safety: never hang waiting for input).
pub fn prompt_interactive() -> Result<&'static FrameworkInfo, String> {
    if !io::stdin().is_terminal() {
        return Err(
            "non-interactive stdin detected: pass --framework <id> (run `rustport frameworks` to list options)"
                .to_string(),
        );
    }

    render_table_human();
    print!("Pilih framework (1-{} atau ID): ", FRAMEWORKS.len());
    io::stdout().flush().map_err(|e| e.to_string())?;

    let mut line = String::new();
    let stdin = io::stdin();
    stdin
        .lock()
        .read_line(&mut line)
        .map_err(|e| format!("failed to read selection: {e}"))?;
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
