//! Integration test matrix covering every stack/language detected by `rustport`.
//! Uses only `std` and invokes the compiled `rustport` binary directly.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_rustport")
}

fn temp_root(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // Avoid std::env::temp_dir() because on macOS it resolves under /var/folders,
    // which safety::BLOCKED_OUTPUT_PREFIXES intentionally blocks (/var).
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("rustport-matrix")
        .join(format!("{label}_{}_{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(full, content).unwrap();
}

fn run(args: &[&str]) -> Output {
    Command::new(bin()).args(args).output().expect("failed to run rustport binary")
}

struct Case {
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    expected_stack: &'static str,
    expected_rec: &'static str,
    target_framework: &'static str,
    expect_html_convert: bool,
    expect_converted: &'static [&'static str],
}

const MATRIX: &[Case] = &[
    Case {
        id: "html_static",
        files: &[
            ("index.html", "<!doctype html><html><body><h1>Hello</h1><svg viewBox=\"0 0 24 24\"></svg></body></html>"),
            ("styles.css", "body { color: #fff; }"),
        ],
        expected_stack: "Static HTML/CSS/JS (Web)",
        expected_rec: "dioxus",
        target_framework: "dioxus",
        expect_html_convert: true,
        expect_converted: &["index.rs"],
    },
    Case {
        id: "react_vite",
        files: &[
            ("package.json", r#"{"dependencies":{"react":"19.0.0","vite":"6.0.0"}}"#),
            ("index.html", "<html><body><div id=\"root\"></div></body></html>"),
            ("src/App.tsx", "export function App() { return <h1>React</h1>; }"),
        ],
        expected_stack: "React (Web)",
        expected_rec: "dioxus",
        target_framework: "dioxus",
        expect_html_convert: true,
        expect_converted: &["index.rs", "app.rs"],
    },
    Case {
        id: "nextjs",
        files: &[
            ("package.json", r#"{"dependencies":{"next":"15.0.0","react":"19.0.0"}}"#),
            ("src/app/page.tsx", "export default function Page() { return <main>Next</main>; }"),
        ],
        expected_stack: "Next.js (Web)",
        expected_rec: "leptos",
        target_framework: "leptos",
        expect_html_convert: false,
        expect_converted: &["page.rs"],
    },
    Case {
        id: "vue",
        files: &[
            ("package.json", r#"{"dependencies":{"vue":"3.5.0"}}"#),
            ("index.html", "<html><body><div id=\"app\"></div></body></html>"),
            ("src/App.vue", "<template><h1>Vue</h1></template>"),
        ],
        expected_stack: "Vue (Web)",
        expected_rec: "yew",
        target_framework: "yew",
        expect_html_convert: true,
        expect_converted: &["index.rs"],
    },
    Case {
        id: "svelte",
        files: &[
            ("package.json", r#"{"dependencies":{"svelte":"5.0.0"}}"#),
            ("index.html", "<html><body><main>Svelte</main></body></html>"),
            ("src/App.svelte", "<h1>Svelte</h1>"),
        ],
        expected_stack: "Svelte (Web)",
        expected_rec: "dioxus",
        target_framework: "dioxus",
        expect_html_convert: true,
        expect_converted: &["index.rs"],
    },
    Case {
        id: "electron_desktop",
        files: &[
            ("package.json", r#"{"dependencies":{"electron":"33.0.0"}}"#),
            ("index.html", "<html><body><h1>Desktop</h1></body></html>"),
            ("main.js", "const { app } = require('electron');"),
        ],
        expected_stack: "Electron (Desktop)",
        expected_rec: "tauri",
        target_framework: "tauri",
        expect_html_convert: false,
        expect_converted: &[],
    },
    Case {
        id: "nodejs_backend",
        files: &[
            ("package.json", r#"{"dependencies":{"express":"5.0.0"}}"#),
            ("server.js", "const express = require('express');"),
        ],
        expected_stack: "Node.js Backend",
        expected_rec: "axum",
        target_framework: "axum",
        expect_html_convert: false,
        expect_converted: &[],
    },
    Case {
        id: "python_desktop",
        files: &[
            ("requirements.txt", "PyQt6==6.8.0\n"),
            ("app.py", "from PyQt6.QtWidgets import QApplication\n"),
        ],
        expected_stack: "Python Desktop (Qt/Tk)",
        expected_rec: "egui",
        target_framework: "egui",
        expect_html_convert: false,
        expect_converted: &[],
    },
    Case {
        id: "python_web_backend",
        files: &[
            ("requirements.txt", "fastapi==0.115.0\nuvicorn==0.34.0\n"),
            ("main.py", "from fastapi import FastAPI\napp = FastAPI()\n"),
        ],
        expected_stack: "Python Web Backend",
        expected_rec: "axum",
        target_framework: "axum",
        expect_html_convert: false,
        expect_converted: &[],
    },
    Case {
        id: "go_backend",
        files: &[
            ("go.mod", "module example.com/demo\n\ngo 1.23\n"),
            ("main.go", "package main\nfunc main() {}\n"),
        ],
        expected_stack: "Go",
        expected_rec: "axum",
        target_framework: "axum",
        expect_html_convert: false,
        expect_converted: &[],
    },
    Case {
        id: "cpp_desktop",
        files: &[
            ("CMakeLists.txt", "cmake_minimum_required(VERSION 3.20)\nproject(demo)\n"),
            ("src/main.cpp", "int main() { return 0; }\n"),
        ],
        expected_stack: "C/C++",
        expected_rec: "slint",
        target_framework: "slint",
        expect_html_convert: false,
        expect_converted: &[],
    },
    Case {
        id: "csharp_dotnet",
        files: &[
            ("Program.cs", "class Program { static void Main() {} }\n"),
        ],
        expected_stack: "C#/.NET",
        expected_rec: "iced",
        target_framework: "iced",
        expect_html_convert: false,
        expect_converted: &[],
    },
];

#[test]
fn scans_and_ports_all_supported_languages_and_stacks() {
    for case in MATRIX {
        let base = temp_root(case.id);
        let src = base.join("source");
        let out = base.join("ported");
        fs::create_dir_all(&src).unwrap();

        for (rel, content) in case.files {
            write_file(&src, rel, content);
        }

        // 1. Read-only scan
        let scan_out = run(&["scan", "--source", src.to_str().unwrap(), "--json"]);
        assert_eq!(scan_out.status.code(), Some(0), "scan failed for {}", case.id);
        let scan_json = String::from_utf8_lossy(&scan_out.stdout);
        assert!(
            scan_json.contains(case.expected_stack),
            "[{}] expected stack '{}' in:\n{}",
            case.id,
            case.expected_stack,
            scan_json
        );
        assert!(
            scan_json.contains(&format!("\"{}\"", case.expected_rec)),
            "[{}] expected rec '{}' in:\n{}",
            case.id,
            case.expected_rec,
            scan_json
        );

        // 2. Dry-run port (must not create output directory)
        let dry_out = run(&[
            "port",
            "--source",
            src.to_str().unwrap(),
            "--output",
            out.to_str().unwrap(),
            "--framework",
            case.target_framework,
            "--copy-assets",
            "--dry-run",
            "--json",
        ]);
        assert_eq!(
            dry_out.status.code(),
            Some(0),
            "dry-run failed for {}: {}",
            case.id,
            String::from_utf8_lossy(&dry_out.stderr)
        );
        assert!(!out.exists(), "[{}] dry-run must not write to disk", case.id);

        // 3. Real scaffold port
        let port_out = run(&[
            "port",
            "--source",
            src.to_str().unwrap(),
            "--output",
            out.to_str().unwrap(),
            "--framework",
            case.target_framework,
            "--copy-assets",
            "--json",
        ]);
        assert_eq!(port_out.status.code(), Some(0), "port failed for {}", case.id);
        assert!(out.join("Cargo.toml").is_file(), "[{}] missing Cargo.toml", case.id);
        assert!(out.join("src/main.rs").is_file(), "[{}] missing src/main.rs", case.id);
        assert!(out.join("PORTING_MANIFEST.json").is_file(), "[{}] missing manifest", case.id);
        assert!(out.join("PORTING_PLAN.md").is_file(), "[{}] missing plan", case.id);
        assert!(out.join("PORTING_STATE.json").is_file(), "[{}] missing state", case.id);
        assert_eq!(
            out.join("src/converted/index.rs").is_file(),
            case.expect_html_convert,
            "[{}] unexpected HTML conversion state",
            case.id
        );
        for name in case.expect_converted {
            assert!(
                out.join("src/converted").join(name).is_file(),
                "[{}] missing converted module {name}",
                case.id
            );
        }

        let _ = fs::remove_dir_all(&base);
    }
}

#[test]
fn convert_html_supports_all_markup_targets() {
    let html = r#"<!doctype html><html><body><div class="box"><h1>Hi</h1><svg viewBox="0 0 24 24"></svg></div></body></html>"#;
    let base = temp_root("convert_html");
    let input = base.join("index.html");
    fs::write(&input, html).unwrap();

    let dioxus = run(&[
        "convert-html", "--input", input.to_str().unwrap(), "--target", "dioxus", "--component", "SamplePage",
    ]);
    assert_eq!(dioxus.status.code(), Some(0));
    let dx = String::from_utf8_lossy(&dioxus.stdout);
    assert!(dx.contains("rsx! {") && dx.contains("view_box: \"0 0 24 24\""));

    let leptos = run(&[
        "convert-html", "--input", input.to_str().unwrap(), "--target", "leptos", "--component", "SamplePage",
    ]);
    assert_eq!(leptos.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&leptos.stdout).contains("view! {"));

    let yew = run(&[
        "convert-html", "--input", input.to_str().unwrap(), "--target", "yew", "--component", "SamplePage",
    ]);
    assert_eq!(yew.status.code(), Some(0));
    let yw = String::from_utf8_lossy(&yew.stdout);
    assert!(yw.contains("html! {") && yw.contains("pub fn sample_page() -> Html"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn enforces_safety_blocks_with_exit_code_2() {
    let base = temp_root("safety_cli");
    let src = base.join("source");
    fs::create_dir_all(&src).unwrap();
    write_file(&src, "index.html", "<html><body>Hi</body></html>");

    // Output overlapping source must fail with exit code 2
    let overlap = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        src.to_str().unwrap(),
        "--framework",
        "dioxus",
    ]);
    assert_eq!(overlap.status.code(), Some(2));

    // Parent traversal in output must fail with exit code 2
    let traversal = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        "../unsafe-out",
        "--framework",
        "dioxus",
    ]);
    assert_eq!(traversal.status.code(), Some(2));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn port_files_only_generates_only_rs_files() {
    let base = temp_root("files_only");
    let src_html = base.join("web_src");
    let out_html = base.join("web_rs");
    let src_go = base.join("go_src");
    let out_go = base.join("go_rs");
    fs::create_dir_all(&src_html).unwrap();
    fs::create_dir_all(&src_go).unwrap();

    write_file(&src_html, "index.html", "<html><body><h1>Home</h1></body></html>");
    write_file(&src_html, "about.html", "<html><body><h1>About</h1></body></html>");
    write_file(&src_go, "go.mod", "module example.com/demo\n\ngo 1.23\n");
    write_file(&src_go, "main.go", "package main\nfunc main() {}\n");

    // 1. Conflicting flags must fail with exit code 2
    let conflict = run(&[
        "port",
        "--source",
        src_html.to_str().unwrap(),
        "--output",
        out_html.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--files-only",
        "--copy-assets",
    ]);
    assert_eq!(conflict.status.code(), Some(2));
    assert!(!out_html.exists());

    // 2. Dry-run must not write to disk
    let dry = run(&[
        "port",
        "--source",
        src_html.to_str().unwrap(),
        "--output",
        out_html.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--files-only",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(dry.status.code(), Some(0));
    assert!(!out_html.exists());
    assert!(String::from_utf8_lossy(&dry.stdout).contains("\"files_only\": true"));

    // 3. HTML framework writes only converted .rs files directly in output
    let port_html = run(&[
        "port",
        "--source",
        src_html.to_str().unwrap(),
        "--output",
        out_html.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--files-only",
        "--json",
    ]);
    assert_eq!(port_html.status.code(), Some(0));
    assert!(out_html.join("index.rs").is_file());
    assert!(out_html.join("about.rs").is_file());
    assert!(!out_html.join("Cargo.toml").exists());
    assert!(!out_html.join("src").exists());
    assert!(!out_html.join("PORTING_MANIFEST.json").exists());
    assert!(!out_html.join("PORTING_PLAN.md").exists());
    assert!(!out_html.join("PORTING_STATE.json").exists());

    // 4. Non-HTML framework writes only <pkg_name>.rs directly in output
    let port_go = run(&[
        "port",
        "--source",
        src_go.to_str().unwrap(),
        "--output",
        out_go.to_str().unwrap(),
        "--framework",
        "axum",
        "--files-only",
        "--json",
    ]);
    assert_eq!(port_go.status.code(), Some(0));
    assert!(out_go.join("go_src.rs").is_file());
    assert!(!out_go.join("Cargo.toml").exists());
    assert!(!out_go.join("src").exists());
    assert!(!out_go.join("PORTING_MANIFEST.json").exists());
    assert!(!out_go.join("PORTING_PLAN.md").exists());
    assert!(!out_go.join("PORTING_STATE.json").exists());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn verify_audits_present_gated_artifacts_and_passes_v030_repo_without_ui_hints() {
    let base = std::env::temp_dir().join(format!(
        "rustport_v031_verify_gated_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("src")).unwrap();

    // Minimal v0.3.0-style egui output without src/ui_hints.rs.
    std::fs::write(
        base.join("PORTING_STATE.json"),
        r#"{"schema_version":1,"tool":"rustport","framework":"egui","truncated":false,"converted_modules":[],"preexisting_modules":[],"module_sources":[],"styles":[],"assets":[],"warnings":[],"pending":[]}"#,
    )
    .unwrap();
    std::fs::write(
        base.join("PORTING_MANIFEST.json"),
        r#"{"schema_version":1,"tool":"rustport","framework":{"id":"egui"},"html_files":[],"jsx_files":[],"sfc_files":[],"css_files":[],"asset_files":[],"code_files_pending_port":[],"excluded_files":[],"warnings":[]}"#,
    )
    .unwrap();
    std::fs::write(base.join("src").join("main.rs"), "fn main() {}\n").unwrap();

    // 1. Absent src/ui_hints.rs passes cleanly on upgrade.
    let clean = rustport::verify::verify_port_output(&base, 50).unwrap();
    assert!(clean.passed, "v0.3.0 repo without ui_hints.rs should pass: {:?}", clean.manifest_drift);
    assert_eq!(clean.hook_todo_count, 0);
    assert_eq!(clean.lowering_loss_count, 0);

    // 2. Present src/routes.rs with unbalanced braces and src/commands.rs with TODO(rustport) are audited.
    std::fs::write(base.join("src").join("routes.rs"), "pub fn routes() {\n").unwrap();
    std::fs::write(
        base.join("src").join("commands.rs"),
        "pub fn cmd() { // TODO(rustport): implement handler\n}\n",
    )
    .unwrap();
    let audited = rustport::verify::verify_port_output(&base, 50).unwrap();
    assert!(!audited.passed);
    assert!(
        audited
            .manifest_drift
            .iter()
            .any(|m| m.contains("src/routes.rs") && m.contains("unbalanced")),
        "expected unbalanced delimiter drift: {:?}",
        audited.manifest_drift
    );
    assert_eq!(audited.placeholder_total, 1);
    assert_eq!(audited.placeholders[0].file, "src/commands.rs");

    // 3. Present src/ui_hints.rs, hook TODO count, lowering_losses aggregation,
    //    manifest-registered-but-missing artifact drift, and to_human() parity.
    std::fs::write(
        base.join("PORTING_MANIFEST.json"),
        r#"{"schema_version":1,"tool":"rustport","framework":{"id":"egui"},"html_files":[],"jsx_files":[],"sfc_files":[],"css_files":[],"asset_files":[],"code_files_pending_port":[],"excluded_files":[],"warnings":[],"lowering_losses":[{"category":"css_effect","token":"backdrop-blur","occurrences":3}],"generated_artifacts":["src/routes.rs","src/ui_hints.rs"]}"#,
    )
    .unwrap();
    let _ = std::fs::remove_file(base.join("src").join("routes.rs"));
    std::fs::write(
        base.join("src").join("ui_hints.rs"),
        "pub fn hint() { // TODO(rustport): hook useEffect
}
",
    )
    .unwrap();
    let full_audit = rustport::verify::verify_port_output(&base, 50).unwrap();
    assert!(!full_audit.passed);
    assert_eq!(full_audit.hook_todo_count, 1);
    assert_eq!(full_audit.lowering_loss_count, 3);
    assert!(
        full_audit
            .manifest_drift
            .iter()
            .any(|m| m.contains("src/routes.rs") && m.contains("missing on disk")),
        "expected missing registered artifact drift: {:?}",
        full_audit.manifest_drift
    );
    let human = full_audit.to_human();
    assert!(human.contains("hook todos: 1"), "{human}");
    assert!(human.contains("lowering losses: 3"), "{human}");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn resume_warns_when_manifest_target_crate_version_drifts_from_current_pin() {
    let base = std::env::temp_dir().join(format!(
        "rustport_v031_resume_pin_drift_{}",
        std::process::id()
    ));
    let src = base.join("src_app");
    let out = base.join("out_app");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<h1>Hello</h1>").unwrap();

    let first = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
        "--framework",
        "iced",
        "--json",
    ]);
    assert_eq!(first.status.code(), Some(0));

    // Simulate an older persisted target_crate_version in PORTING_MANIFEST.json.
    let manifest_path = out.join("PORTING_MANIFEST.json");
    let manifest = fs::read_to_string(&manifest_path).unwrap();
    assert!(manifest.contains(r#""target_crate_version": "0.13""#), "{manifest}");
    let drifted = manifest.replace(
        r#""target_crate_version": "0.13""#,
        r#""target_crate_version": "0.12""#,
    );
    fs::write(&manifest_path, drifted).unwrap();

    let resumed = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
        "--framework",
        "iced",
        "--resume",
        "--json",
    ]);
    assert_eq!(resumed.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&resumed.stdout);
    assert!(
        stdout.contains("target_crate_version '0.12'") && stdout.contains("'0.13'"),
        "expected pin drift warning in --resume output: {stdout}"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn web_tailwind_v3_and_v4_preserve_classes_and_write_config_hooks() {
    let base = std::env::temp_dir().join(format!(
        "rustport_v031_tw_web_matrix_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&base);

    // 1. Tailwind v3 project -> dioxus, leptos, yew
    let src_v3 = base.join("src_v3");
    fs::create_dir_all(src_v3.join("src")).unwrap();
    fs::write(src_v3.join("tailwind.config.js"), "module.exports = { content: ['./src/**/*.tsx'] };
").unwrap();
    fs::write(src_v3.join("src").join("styles.css"), "@tailwind base;
@tailwind utilities;
").unwrap();
    fs::write(
        src_v3.join("src").join("Card.tsx"),
        r#"export function Card({ active }: { active: boolean }) {
            return <div className={cn("bg-[#1e293b] w-[320px] dark:hover:bg-slate-800", active && "p-4")}>Hi</div>;
        }"#,
    )
    .unwrap();

    for fw in ["dioxus", "leptos", "yew"] {
        let out = base.join(format!("out_v3_{fw}"));
        let res = run(&[
            "port",
            "--source",
            src_v3.to_str().unwrap(),
            "--output",
            out.to_str().unwrap(),
            "--framework",
            fw,
            "--copy-assets",
            "--json",
        ]);
        assert_eq!(res.status.code(), Some(0), "v3 {fw} failed");
        let manifest = fs::read_to_string(out.join("PORTING_MANIFEST.json")).unwrap();
        assert!(manifest.contains(r#""tailwind_version": "v3""#), "{manifest}");
        let tw_cfg = fs::read_to_string(out.join("tailwind.config.js")).unwrap();
        assert!(tw_cfg.contains("./src/**/*.rs"), "{tw_cfg}");
        let card_rs = fs::read_to_string(out.join("src/converted/card.rs")).unwrap();
        assert!(card_rs.contains("bg-[#1e293b]"), "{card_rs}");
        assert!(card_rs.contains("w-[320px]"), "{card_rs}");
        assert!(card_rs.contains("dark:hover:bg-slate-800"), "{card_rs}");
        if fw == "dioxus" {
            let dioxus_toml = fs::read_to_string(out.join("Dioxus.toml")).unwrap();
            assert!(dioxus_toml.contains("[web.resource]"), "{dioxus_toml}");
        } else if fw == "leptos" {
            let cargo_toml = fs::read_to_string(out.join("Cargo.toml")).unwrap();
            assert!(cargo_toml.contains("[package.metadata.leptos]"), "{cargo_toml}");
            assert!(cargo_toml.contains("tailwind-input-file"), "{cargo_toml}");
        } else {
            let trunk_toml = fs::read_to_string(out.join("Trunk.toml")).unwrap();
            assert!(trunk_toml.contains("Tailwind v3"), "{trunk_toml}");
        }
    }

    // 2. Tailwind v4 project -> @source "./src/**/*.rs"; injected
    let src_v4 = base.join("src_v4");
    fs::create_dir_all(src_v4.join("src")).unwrap();
    fs::write(
        src_v4.join("src").join("app.css"),
        r#"@import "tailwindcss";
@theme { --color-brand: #0ea5e9; }
"#,
    )
    .unwrap();
    fs::write(
        src_v4.join("src").join("index.html"),
        r#"<section class="bg-[#1e293b] w-[320px] dark:hover:bg-slate-800">v4</section>"#,
    )
    .unwrap();
    let out_v4 = base.join("out_v4_dioxus");
    let res_v4 = run(&[
        "port",
        "--source",
        src_v4.to_str().unwrap(),
        "--output",
        out_v4.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--copy-assets",
        "--json",
    ]);
    assert_eq!(res_v4.status.code(), Some(0));
    let manifest_v4 = fs::read_to_string(out_v4.join("PORTING_MANIFEST.json")).unwrap();
    assert!(manifest_v4.contains(r#""tailwind_version": "v4""#), "{manifest_v4}");
    assert!(manifest_v4.contains(r#""cosmetic_breakpoint": 0"#), "{manifest_v4}");
    assert!(manifest_v4.contains(r#""css_effect": 0"#), "{manifest_v4}");
    assert!(manifest_v4.contains(r#""inline_style": 0"#), "{manifest_v4}");
    assert!(manifest_v4.contains(r#""unmapped_token": 0"#), "{manifest_v4}");
    let copied_css = fs::read_to_string(out_v4.join("assets/src/app.css")).unwrap();
    let import_idx = copied_css.find(r#"@import "tailwindcss";"#).expect("missing @import");
    let source_idx = copied_css.find(r#"@source "./src/**/*.rs";"#).expect("missing @source");
    assert!(source_idx > import_idx, "@source must appear after @import:\n{copied_css}");
    assert!(!out_v4.join("tailwind.config.js").exists());

    // 3. Tailwind v4 without --copy-assets emits warning and scaffolds minimal assets/tailwind.css
    let out_v4_no_assets = base.join("out_v4_no_assets");
    let res_no_assets = run(&[
        "port",
        "--source",
        src_v4.to_str().unwrap(),
        "--output",
        out_v4_no_assets.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--json",
    ]);
    assert_eq!(res_no_assets.status.code(), Some(0));
    let no_assets_stdout = String::from_utf8_lossy(&res_no_assets.stdout);
    assert!(no_assets_stdout.contains("--copy-assets omitted"), "{no_assets_stdout}");
    let stub_css = fs::read_to_string(out_v4_no_assets.join("assets/tailwind.css")).unwrap();
    assert!(
        stub_css.find(r#"@source "./src/**/*.rs";"#).unwrap()
            > stub_css.find(r#"@import "tailwindcss";"#).unwrap(),
        "{stub_css}"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn monorepo_workspace_scaffolding_collision_slugs_and_edition_2024() {
    let base = temp_root("v033_ws_matrix");
    let src = base.join("mono");
    let out = base.join("out_ws");
    fs::create_dir_all(&src).unwrap();

    fs::write(
        src.join("package.json"),
        r#"{"name":"mono-root","workspaces":["apps/*","packages/*"]}"#,
    )
    .unwrap();
    fs::write(
        src.join("rustport.toml"),
        "config_version = 2\nedition = \"2024\"\n",
    )
    .unwrap();

    // Colliding basenames (`apps/api` vs `packages/api`) and colliding scoped packages (`@scope/ui` vs `@other/ui`)
    for (rel, pkg) in [
        ("apps/api", r#"{"name":"api","dependencies":{"express":"4.19.0","@scope/ui":"workspace:*"}}"#),
        ("packages/api", r#"{"name":"api"}"#),
        ("packages/ui-a", r#"{"name":"@scope/ui","dependencies":{"react":"19.0.0"}}"#),
        ("packages/ui-b", r#"{"name":"@other/ui","dependencies":{"vue":"3.5.0"}}"#),
    ] {
        fs::create_dir_all(src.join(rel)).unwrap();
        fs::write(src.join(rel).join("package.json"), pkg).unwrap();
    }

    let res = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--workspace",
        "--json",
    ]);
    assert_eq!(
        res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&res.stderr)
    );

    let root_cargo = fs::read_to_string(out.join("Cargo.toml")).unwrap();
    assert!(root_cargo.contains("[workspace]"), "{root_cargo}");
    assert!(root_cargo.contains("crates/apps_api"), "{root_cargo}");
    assert!(root_cargo.contains("crates/packages_api"), "{root_cargo}");
    assert!(root_cargo.contains("crates/scope_ui"), "{root_cargo}");
    assert!(root_cargo.contains("crates/other_ui"), "{root_cargo}");

    let apps_api_cargo = fs::read_to_string(out.join("crates/apps_api/Cargo.toml")).unwrap();
    assert!(apps_api_cargo.contains("edition = \"2024\""), "{apps_api_cargo}");
    assert!(apps_api_cargo.contains("axum = "), "{apps_api_cargo}");
    assert!(
        apps_api_cargo.contains("scope_ui = { path = \"../scope_ui\" }"),
        "expected sibling path dep in apps_api Cargo.toml:\n{apps_api_cargo}"
    );

    let packages_api_cargo = fs::read_to_string(out.join("crates/packages_api/Cargo.toml")).unwrap();
    assert!(packages_api_cargo.contains("edition = \"2024\""), "{packages_api_cargo}");
    assert!(out.join("crates/packages_api/src/lib.rs").is_file());

    let plan = fs::read_to_string(out.join("PORTING_PLAN.md")).unwrap();
    assert!(plan.contains("## Workspace Crates"), "{plan}");
    assert!(plan.contains("apps_api") && plan.contains("packages_api"), "{plan}");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v034_custom_mappings_web_gui_and_slint_appwindow_callbacks() {
    let base = temp_root("v034_e2e_matrix");
    let src = base.join("src_app");
    fs::create_dir_all(src.join("src")).unwrap();
    fs::write(
        src.join("src").join("App.tsx"),
        r#"export function App() {
  return (
    <UiCard>
      <UiLink goTo="javascript:alert(1)">Danger</UiLink>
      <UiButton variant="primary" onClick={handleSave}>Save</UiButton>
    </UiCard>
  );
}"#,
    )
    .unwrap();

    // 1. Self-bootstrapping dry-run discovery without rustport.toml writes nothing
    //    and reports unmapped PascalCase components in JSON output.
    let out_dry = base.join("out_dry");
    let dry = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out_dry.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(
        dry.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&dry.stderr)
    );
    assert!(!out_dry.exists(), "dry-run must not create output dir");
    let dry_stdout = String::from_utf8_lossy(&dry.stdout);
    assert!(dry_stdout.contains("unmapped_components"), "{dry_stdout}");
    assert!(dry_stdout.contains("UiButton"), "{dry_stdout}");
    assert!(dry_stdout.contains("UiLink"), "{dry_stdout}");

    // 2. Add rustport.toml v2 with [mappings.components], [mappings.attributes], [mappings.gui_tags]
    fs::write(
        src.join("rustport.toml"),
        r#"config_version = 2

[mappings.components]
UiCard = "section"
UiLink = "a"
UiButton = "button"

[mappings.attributes]
goTo = "href"
"UiButton.variant" = ""

[mappings.gui_tags]
UiCard = "section"
UiButton = "button"
"#,
    )
    .unwrap();

    // 2a. Web target (dioxus): rewrites run before URL sanitization so javascript: is neutralized.
    let out_web = base.join("out_web");
    let web = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out_web.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--json",
    ]);
    assert_eq!(
        web.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&web.stderr)
    );
    let converted_web = fs::read_to_string(out_web.join("src/converted/app.rs")).unwrap();
    assert!(converted_web.contains("section"), "{converted_web}");
    assert!(converted_web.contains("button"), "{converted_web}");
    assert!(
        !converted_web.contains("javascript:alert"),
        "mapped javascript: URL must be neutralized:\n{converted_web}"
    );
    assert!(
        !converted_web.contains("variant:"),
        "dropped UiButton.variant must not appear:\n{converted_web}"
    );
    let web_manifest = fs::read_to_string(out_web.join("PORTING_MANIFEST.json")).unwrap();
    assert!(web_manifest.contains("custom_mappings_applied"), "{web_manifest}");
    assert!(web_manifest.contains("mappings_fingerprint"), "{web_manifest}");

    // 2b. Native GUI target (egui): [mappings.gui_tags] lowers UiButton to egui::Button.
    let out_egui = base.join("out_egui");
    let egui_res = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out_egui.to_str().unwrap(),
        "--framework",
        "egui",
        "--json",
    ]);
    assert_eq!(
        egui_res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&egui_res.stderr)
    );
    let converted_egui = fs::read_to_string(out_egui.join("src/converted/app.rs")).unwrap();
    assert!(
        converted_egui.contains("egui::Button::new"),
        "expected UiButton mapped to native egui button:\n{converted_egui}"
    );

    // 3. Slint target: AppWindow forwards non-deterministic callback, main.rs wires TODO stub,
    //    and status/verify report slint_callback_todo_count == 1.
    let out_slint = base.join("out_slint");
    let slint_res = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out_slint.to_str().unwrap(),
        "--framework",
        "slint",
        "--json",
    ]);
    assert_eq!(
        slint_res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&slint_res.stderr)
    );
    let app_slint = fs::read_to_string(out_slint.join("ui/app.slint")).unwrap();
    assert!(
        app_slint.contains("callback ") && app_slint.contains("=> { root."),
        "expected forwarded callback in ui/app.slint:\n{app_slint}"
    );
    let main_rs = fs::read_to_string(out_slint.join("src/main.rs")).unwrap();
    assert!(
        main_rs.contains("TODO(rustport): slint-callback"),
        "expected callback TODO stub in src/main.rs:\n{main_rs}"
    );

    let status_res = run(&["status", "--output", out_slint.to_str().unwrap(), "--json"]);
    assert_eq!(status_res.status.code(), Some(0));
    let status_stdout = String::from_utf8_lossy(&status_res.stdout);
    assert!(
        status_stdout.contains(r#""slint_callback_todo_count": 1"#),
        "expected slint_callback_todo_count: 1 in status:\n{status_stdout}"
    );

    let verify_res = run(&["verify", "--output", out_slint.to_str().unwrap(), "--json"]);
    assert_eq!(verify_res.status.code(), Some(0));
    let verify_stdout = String::from_utf8_lossy(&verify_res.stdout);
    assert!(
        verify_stdout.contains(r#""slint_callback_todo_count": 1"#),
        "expected slint_callback_todo_count: 1 in verify:\n{verify_stdout}"
    );

    // 4. --resume adding a 0-callback Slint module must NOT emit a false-positive
    //    slint_callbacks_fingerprint drift warning and must preserve the original fingerprint.
    let manifest_before = fs::read_to_string(out_slint.join("PORTING_MANIFEST.json")).unwrap();
    let fp_line_before = manifest_before
        .lines()
        .find(|l| l.contains("slint_callbacks_fingerprint"))
        .expect("initial slint_callbacks_fingerprint present")
        .to_string();
    fs::write(
        src.join("src/Banner.tsx"),
        "export function Banner() { return <div><span>Static banner</span></div>; }
",
    )
    .unwrap();
    let resume_res = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out_slint.to_str().unwrap(),
        "--framework",
        "slint",
        "--resume",
        "--json",
    ]);
    assert_eq!(
        resume_res.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&resume_res.stderr)
    );
    assert!(
        out_slint.join("ui/converted/banner.slint").exists(),
        "expected resumed 0-callback module ui/converted/banner.slint to be generated"
    );
    let resume_stdout = String::from_utf8_lossy(&resume_res.stdout);
    assert!(
        !resume_stdout.contains("slint_callbacks_fingerprint"),
        "0-callback resumed module must not trigger drift warning:\n{resume_stdout}"
    );
    let manifest_after = fs::read_to_string(out_slint.join("PORTING_MANIFEST.json")).unwrap();
    assert!(
        manifest_after.contains(&fp_line_before),
        "expected preserved {fp_line_before} in PORTING_MANIFEST.json:\n{manifest_after}"
    );

    let _ = fs::remove_dir_all(&base);
}
