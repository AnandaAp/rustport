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

#[derive(Debug, Clone, PartialEq, Eq)]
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

    /// Pinned upstream crate minor version for native GUI targets (`eframe` / `iced`).
    pub fn target_crate_version(&self) -> Option<&'static str> {
        match self.id {
            "egui" => Some("0.31"),
            "iced" => Some("0.13"),
            "slint" => Some("1.9"),
            _ => None,
        }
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

/// Choices gathered by the interactive TTY wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InteractiveWizardChoice {
    pub framework: &'static FrameworkInfo,
    pub copy_assets: bool,
    pub dry_run_preview: bool,
}

const MAX_ECHO_CHARS: usize = 64;

/// Sanitize untrusted stdin text before reflecting it in terminal error messages:
/// strips C0/DEL/C1 control chars (including ANSI ESC/OSC/CSI) and Unicode bidi/invisible chars,
/// and caps output length.
fn sanitize_prompt_echo(raw: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut truncated = false;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        // Strip full ANSI CSI (`ESC [ ... <final>`) and OSC (`ESC ] ... BEL/ST`) sequences.
        if c == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for ch in chars.by_ref() {
                        if ('@'..='~').contains(&ch) {
                            break;
                        }
                    }
                    continue;
                }
                Some(']') => {
                    chars.next();
                    while let Some(ch) = chars.next() {
                        if ch == '\x07' {
                            break;
                        }
                        if ch == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                    continue;
                }
                _ => continue,
            }
        }
        if c.is_control()
            || matches!(
                c,
                '\u{061C}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{FEFF}'
            )
        {
            continue;
        }
        if count >= MAX_ECHO_CHARS {
            truncated = true;
            break;
        }
        out.push(c);
        count += 1;
    }
    if truncated {
        out.push_str("...");
    }
    out
}

fn parse_framework_selection(raw: &str) -> Result<&'static FrameworkInfo, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("no framework selected".to_string());
    }
    if let Ok(num) = trimmed.parse::<usize>() {
        if num >= 1 && num <= FRAMEWORKS.len() {
            return Ok(&FRAMEWORKS[num - 1]);
        }
    }
    find(trimmed).ok_or_else(|| {
        let safe = sanitize_prompt_echo(trimmed);
        format!("unknown framework selection: '{safe}'")
    })
}

fn parse_yes_no(raw: &str, default: bool) -> Result<bool, String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    match trimmed.as_str() {
        "" => Ok(default),
        "y" | "yes" => Ok(true),
        "n" | "no" => Ok(false),
        other => {
            let safe = sanitize_prompt_echo(other);
            Err(format!("invalid yes/no response: '{safe}' (expected y or n)"))
        }
    }
}

const MAX_PROMPT_LINE_BYTES: usize = 1024;

fn read_bounded_line<R: BufRead>(reader: &mut R) -> Result<String, String> {
    let mut buf = Vec::new();
    let n = std::io::Read::take(reader, MAX_PROMPT_LINE_BYTES as u64)
        .read_until(b'\n', &mut buf)
        .map_err(|e| format!("failed to read selection: {e}"))?;
    if n == 0 {
        return Err("unexpected EOF on stdin".to_string());
    }
    if buf.len() == MAX_PROMPT_LINE_BYTES && !buf.ends_with(b"\n") {
        return Err(format!(
            "input line exceeds {MAX_PROMPT_LINE_BYTES}-byte limit"
        ));
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn run_interactive_wizard_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    default_copy_assets: bool,
    default_dry_run: bool,
    offer_copy_assets: bool,
    offer_dry_run: bool,
) -> Result<InteractiveWizardChoice, String> {
    let _ = writer.write_all(format_table_human().as_bytes());
    let _ = write!(writer, "Select framework (1-{} or ID): ", FRAMEWORKS.len());
    writer.flush().map_err(|e| e.to_string())?;
    let fw_line = read_bounded_line(reader)?;
    let framework = parse_framework_selection(&fw_line)?;

    let copy_assets = if offer_copy_assets {
        let prompt = if default_copy_assets {
            "Copy CSS and static assets into assets/? [Y/n]: "
        } else {
            "Copy CSS and static assets into assets/? [y/N]: "
        };
        let _ = writer.write_all(prompt.as_bytes());
        writer.flush().map_err(|e| e.to_string())?;
        let line = read_bounded_line(reader)?;
        parse_yes_no(&line, default_copy_assets)?
    } else {
        default_copy_assets
    };

    let dry_run_preview = if offer_dry_run {
        let prompt = if default_dry_run {
            "Run dry-run preview before writing files? [Y/n]: "
        } else {
            "Run dry-run preview before writing files? [y/N]: "
        };
        let _ = writer.write_all(prompt.as_bytes());
        writer.flush().map_err(|e| e.to_string())?;
        let line = read_bounded_line(reader)?;
        parse_yes_no(&line, default_dry_run)?
    } else {
        default_dry_run
    };

    Ok(InteractiveWizardChoice {
        framework,
        copy_assets,
        dry_run_preview,
    })
}

fn run_confirm_write_io<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
) -> Result<bool, String> {
    let _ = writer.write_all(b"Proceed to write files now? [y/N]: ");
    writer.flush().map_err(|e| e.to_string())?;
    let line = read_bounded_line(reader)?;
    parse_yes_no(&line, false)
}

/// Interactive framework picker for human terminal sessions.
/// Returns `Err` if stdin is not a TTY (agent-safety: never hang waiting for input).
pub fn prompt_interactive() -> Result<&'static FrameworkInfo, String> {
    let choice = prompt_interactive_wizard(false, false, false, false)?;
    Ok(choice.framework)
}

/// Enhanced interactive CLI wizard for human terminal sessions: selects target
/// framework, optionally confirms `copy_assets`, and offers a dry-run preview.
/// Prompts are written to stderr so redirected stdout never hides interactive prompts.
/// Strictly fails fast with `Err` on non-TTY stdin (agent-safety: never hangs).
pub fn prompt_interactive_wizard(
    default_copy_assets: bool,
    default_dry_run: bool,
    offer_copy_assets: bool,
    offer_dry_run: bool,
) -> Result<InteractiveWizardChoice, String> {
    if !io::stdin().is_terminal() {
        return Err(
            "non-interactive stdin detected: pass --framework <id> (run `rustport frameworks` to list options)"
                .to_string(),
        );
    }
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stderr = io::stderr().lock();
    run_interactive_wizard_io(
        &mut reader,
        &mut stderr,
        default_copy_assets,
        default_dry_run,
        offer_copy_assets,
        offer_dry_run,
    )
}

/// Prompt the user on a TTY to confirm writing files after an interactive dry-run preview.
/// Returns `Ok(false)` by default on empty input; returns `Err` on non-TTY stdin or EOF.
pub fn prompt_confirm_write() -> Result<bool, String> {
    if !io::stdin().is_terminal() {
        return Err("non-interactive stdin detected: cannot confirm write".to_string());
    }
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stderr = io::stderr().lock();
    run_confirm_write_io(&mut reader, &mut stderr)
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

    #[test]
    fn interactive_wizard_io_parses_framework_assets_and_dry_run_preview() {
        let input = b"axum\ny\n\n";
        let mut reader = io::Cursor::new(&input[..]);
        let mut out = Vec::new();
        let choice = run_interactive_wizard_io(&mut reader, &mut out, false, true, true, true)
            .expect("wizard should succeed");
        assert_eq!(choice.framework.id, "axum");
        assert!(choice.copy_assets);
        assert!(choice.dry_run_preview);

        let input2 = b"1\nn\nn\n";
        let mut reader2 = io::Cursor::new(&input2[..]);
        let mut out2 = Vec::new();
        let choice2 = run_interactive_wizard_io(&mut reader2, &mut out2, true, true, true, true)
            .expect("wizard should succeed");
        assert_eq!(choice2.framework.id, FRAMEWORKS[0].id);
        assert!(!choice2.copy_assets);
        assert!(!choice2.dry_run_preview);

        let bad_yes_no = b"axum\nmaybe\n";
        let mut reader3 = io::Cursor::new(&bad_yes_no[..]);
        let mut out3 = Vec::new();
        assert!(run_interactive_wizard_io(&mut reader3, &mut out3, false, true, true, true).is_err());
    }

    #[test]
    fn interactive_wizard_rejects_eof_oversize_and_handles_confirm_write() {
        // EOF on second prompt must error rather than silently accepting default=true.
        let eof_after_fw = b"axum\n";
        let mut r_eof = io::Cursor::new(&eof_after_fw[..]);
        let mut out = Vec::new();
        let err = run_interactive_wizard_io(&mut r_eof, &mut out, true, true, true, true)
            .expect_err("EOF must abort wizard");
        assert!(err.contains("EOF"), "{err}");

        // Oversized line (>1024 bytes without newline) must error instead of leaking tail.
        let mut big = vec![b'1'; MAX_PROMPT_LINE_BYTES];
        big.extend_from_slice(b"y\n");
        let mut r_big = io::Cursor::new(big);
        let err_big = read_bounded_line(&mut r_big).expect_err("oversize line must fail");
        assert!(err_big.contains("1024-byte"), "{err_big}");

        // Confirm-write defaults to false on empty Enter, true on 'y', and errors on EOF.
        let mut r_enter = io::Cursor::new(&b"\n"[..]);
        assert!(!run_confirm_write_io(&mut r_enter, &mut out).unwrap());
        let mut r_yes = io::Cursor::new(&b"y\n"[..]);
        assert!(run_confirm_write_io(&mut r_yes, &mut out).unwrap());
        let mut r_empty = io::Cursor::new(&b""[..]);
        assert!(run_confirm_write_io(&mut r_empty, &mut out).is_err());

        // Reflected error messages must strip ANSI escapes, control chars, bidi overrides, and cap length.
        let hostile_fw = format!("\x1b[31m\u{202E}{}\n", "x".repeat(120));
        let err_fw = parse_framework_selection(&hostile_fw).unwrap_err();
        assert!(!err_fw.contains('\x1b'), "{err_fw}");
        assert!(!err_fw.contains('\u{202E}'), "{err_fw}");
        assert!(err_fw.contains("..."), "{err_fw}");

        assert!(!err_fw.contains("[31m"), "CSI payload must be stripped: {err_fw}");

        let err_yn = parse_yes_no("\x1b]52;c;bad\x07\u{202E}nope", false).unwrap_err();
        assert!(!err_yn.contains('\x1b'), "{err_yn}");
        assert!(!err_yn.contains('\x07'), "{err_yn}");
        assert!(!err_yn.contains("52;c;bad"), "OSC payload must be stripped: {err_yn}");
        assert!(!err_yn.contains('\u{202E}'), "{err_yn}");
        assert!(err_yn.contains("'nope'"), "{err_yn}");
    }
}
