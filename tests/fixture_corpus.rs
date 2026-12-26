//! Real-world fixture corpus: small hand-written project trees under
//! `tests/fixtures/` that mimic common starter shapes. Each fixture must
//! scan with the expected stack, and a dry-run port must account for every
//! HTML/JSX/SFC/CSS/asset file (converted, copied, or skipped with reason).

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use rustport::frameworks;
use rustport::porter::{run_port, PortOptions};
use rustport::safety::SafetyLimits;
use rustport::scanner::scan_project;

struct Fixture {
    dir: &'static str,
    expected_stacks: &'static [&'static str],
    expected_modules: &'static [&'static str],
}

const FIXTURES: &[Fixture] = &[
    Fixture {
        dir: "vite-react-ts",
        expected_stacks: &["React (Web)", "Vite (Web)"],
        expected_modules: &["index.rs", "app.rs", "task_card.rs", "main.rs"],
    },
    Fixture {
        dir: "nextjs-app",
        expected_stacks: &["Next.js (Web)", "React (Web)"],
        expected_modules: &["page.rs", "layout.rs", "page_2.rs"],
    },
    Fixture {
        dir: "vue-vite",
        expected_stacks: &["Vue (Web)", "Vite (Web)"],
        expected_modules: &["index.rs", "app.rs", "pantry_row.rs"],
    },
    Fixture {
        dir: "sveltekit",
        expected_stacks: &["SvelteKit (Web)", "Vite (Web)"],
        expected_modules: &["app.rs", "page.rs", "page_2.rs"],
    },
    Fixture {
        dir: "astro-site",
        expected_stacks: &["Astro (Web)"],
        expected_modules: &["base.rs", "index.rs"],
    },
    Fixture {
        dir: "static-site",
        expected_stacks: &["Static HTML/CSS/JS (Web)"],
        expected_modules: &["index.rs"],
    },
];

fn fixture_root(dir: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(dir)
}

fn temp_output(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // Under target/, not std::env::temp_dir(): macOS temp resolves under
    // /var/folders, which the safety rules block as an output prefix.
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("rustport-corpus")
        .join(format!("{label}_{}_{nanos}", std::process::id()))
}

#[test]
fn fixture_corpus_scans_and_ports_with_full_accounting() {
    let fw = frameworks::find("dioxus").expect("dioxus framework");
    for fixture in FIXTURES {
        let source = fixture_root(fixture.dir);
        assert!(source.is_dir(), "missing fixture {}", fixture.dir);

        let scan = scan_project(&source, &SafetyLimits::default())
            .unwrap_or_else(|e| panic!("scan {} failed: {e}", fixture.dir));
        for stack in fixture.expected_stacks {
            assert!(
                scan.detected_stacks.iter().any(|s| s == stack),
                "{}: expected stack {stack:?} in {:?}",
                fixture.dir,
                scan.detected_stacks
            );
        }
        assert!(!scan.truncated, "{}: scan truncated", fixture.dir);
        assert!(
            !scan.html_files.is_empty()
                || !scan.jsx_files.is_empty()
                || !scan.sfc_files.is_empty(),
            "{}: fixture has no convertible markup",
            fixture.dir
        );

        let output = temp_output(fixture.dir);
        let report = run_port(
            &PortOptions {
                source: source.clone(),
                output: output.clone(),
                copy_assets: true,
                files_only: false,
                resume: false,
                exclude: Vec::new(),
                warnings: Vec::new(),
                limits: SafetyLimits {
                    dry_run: true,
                    ..SafetyLimits::default()
                },
            },
            fw,
        )
        .unwrap_or_else(|e| panic!("port {} failed: {e}", fixture.dir));

        // Dry run writes nothing.
        assert!(
            !output.exists(),
            "{}: dry run created output dir",
            fixture.dir
        );
        assert!(!report.truncated, "{}: port truncated", fixture.dir);

        // Full accounting: every scanned markup file converts (dioxus is an
        // HTML-capable target), every CSS/asset file copies, nothing is
        // skipped and nothing silently dropped.
        assert_eq!(
            report.converted_html_count,
            scan.html_files.len(),
            "{}: html accounting",
            fixture.dir
        );
        assert_eq!(
            report.converted_jsx_count,
            scan.jsx_files.len(),
            "{}: jsx accounting",
            fixture.dir
        );
        assert_eq!(
            report.converted_sfc_count,
            scan.sfc_files.len(),
            "{}: sfc accounting",
            fixture.dir
        );
        assert_eq!(
            report.copied_assets_count,
            scan.css_files.len() + scan.asset_files.len(),
            "{}: css/asset accounting",
            fixture.dir
        );
        assert!(
            report.skipped_with_reason.is_empty(),
            "{}: unexpected skips {:?}",
            fixture.dir,
            report.skipped_with_reason
        );
        assert!(
            report.skipped_files.is_empty(),
            "{}: unexpected skipped files {:?}",
            fixture.dir,
            report.skipped_files
        );

        // Converted modules are planned and non-trivial in number.
        let modules: BTreeSet<&str> = report
            .written_files
            .iter()
            .filter_map(|p| p.strip_prefix("src/converted/"))
            .collect();
        for expected in fixture.expected_modules {
            assert!(
                modules.contains(expected),
                "{}: expected module {expected} in {modules:?}",
                fixture.dir
            );
        }
        let converted_total = report.converted_html_count
            + report.converted_jsx_count
            + report.converted_sfc_count;
        assert!(converted_total > 0, "{}: nothing converted", fixture.dir);
        assert_eq!(
            modules.len(),
            converted_total + 1, // + mod.rs
            "{}: module count vs converted count",
            fixture.dir
        );

        let _ = fs::remove_dir_all(&output);
    }
}

#[test]
fn fixture_corpus_real_port_writes_nonempty_modules() {
    // One real (non-dry-run) port to prove planned modules land with content.
    let fw = frameworks::find("dioxus").expect("dioxus framework");
    let output = temp_output("vite-react-ts-real");
    let report = run_port(
        &PortOptions {
            source: fixture_root("vite-react-ts"),
            output: output.clone(),
            copy_assets: true,
            files_only: false,
            resume: false,
            exclude: Vec::new(),
            warnings: Vec::new(),
            limits: SafetyLimits::default(),
        },
        fw,
    )
    .expect("real port of vite-react-ts");
    assert_eq!(report.converted_jsx_count, 3);
    let app_rs = fs::read_to_string(output.join("src/converted/app.rs")).expect("app.rs written");
    assert!(app_rs.contains("rsx!"), "app.rs missing rsx!: {app_rs}");
    assert!(
        app_rs.contains("Task Board"),
        "app.rs missing heading text: {app_rs}"
    );
    let state = fs::read_to_string(output.join("PORTING_STATE.json")).expect("state written");
    assert!(state.contains("src/converted/app.rs"), "state: {state}");
    let _ = fs::remove_dir_all(&output);
}


/// Verify balanced Rust delimiters (`{}`, `()`, `[]`), closed strings,
/// closed block comments, and zero leaked internal sentinels (`\u{1}`..`\u{3}`).
fn assert_rust_output_syntax_guardrail(label: &str, code: &str) {
    assert!(!code.trim().is_empty(), "{label}: empty output");
    for sentinel in ['\u{1}', '\u{2}', '\u{3}'] {
        assert!(
            !code.contains(sentinel),
            "{label}: leaked internal sentinel {sentinel:?} in:\n{code}"
        );
    }

    let chars: Vec<char> = code.chars().collect();
    let mut i = 0usize;
    let mut stack: Vec<char> = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        // Line comment
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // Block comment (Rust supports nesting)
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            let mut depth = 1usize;
            i += 2;
            while i < chars.len() && depth > 0 {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            assert_eq!(depth, 0, "{label}: unclosed block comment in:\n{code}");
            continue;
        }
        // Double-quoted Rust string literal
        if c == '"' {
            i += 1;
            let mut closed = false;
            while i < chars.len() {
                if chars[i] == '\\' {
                    i += 2;
                    continue;
                }
                if chars[i] == '"' {
                    closed = true;
                    i += 1;
                    break;
                }
                i += 1;
            }
            assert!(closed, "{label}: unclosed string literal in:\n{code}");
            continue;
        }
        match c {
            '{' | '(' | '[' => stack.push(c),
            '}' => {
                assert_eq!(
                    stack.pop(),
                    Some('{'),
                    "{label}: unmatched `}}` in:\n{code}"
                );
            }
            ')' => {
                assert_eq!(
                    stack.pop(),
                    Some('('),
                    "{label}: unmatched `)` in:\n{code}"
                );
            }
            ']' => {
                assert_eq!(
                    stack.pop(),
                    Some('['),
                    "{label}: unmatched `]` in:\n{code}"
                );
            }
            _ => {}
        }
        i += 1;
    }
    assert!(
        stack.is_empty(),
        "{label}: unclosed delimiters {stack:?} in:\n{code}"
    );
}

#[test]
fn fixture_corpus_converted_outputs_have_balanced_syntax() {
    let targets = [
        ("dioxus", "rsx!", "#[component]"),
        ("leptos", "view!", "#[component]"),
        ("yew", "html!", "#[function_component("),
    ];
    for (fw_id, macro_marker, attr_marker) in targets {
        let fw = frameworks::find(fw_id).expect("known target");
        for fixture in FIXTURES {
            let output = temp_output(&format!("syntax_{fw_id}_{}", fixture.dir));
            let report = run_port(
                &PortOptions {
                    source: fixture_root(fixture.dir),
                    output: output.clone(),
                    copy_assets: true,
                    files_only: false,
                    resume: false,
                    exclude: Vec::new(),
                    warnings: Vec::new(),
                    limits: SafetyLimits::default(),
                },
                fw,
            )
            .unwrap_or_else(|e| panic!("port {fw_id}/{} failed: {e}", fixture.dir));

            let mut checked = 0usize;
            for rel in &report.written_files {
                if let Some(name) = rel.strip_prefix("src/converted/") {
                    if name == "mod.rs" {
                        continue;
                    }
                    let full = output.join(rel);
                    let content = fs::read_to_string(&full)
                        .unwrap_or_else(|e| panic!("read {rel} failed: {e}"));
                    let label = format!("{fw_id}/{}/{rel}", fixture.dir);
                    assert_rust_output_syntax_guardrail(&label, &content);
                    assert!(
                        content.contains(macro_marker),
                        "{label}: missing {macro_marker}"
                    );
                    assert!(
                        content.contains(attr_marker),
                        "{label}: missing {attr_marker}"
                    );
                    if fixture.dir == "vite-react-ts" && name == "task_card.rs" {
                        assert!(
                            content.contains("title: String"),
                            "{label}: missing extracted title prop:\n{content}"
                        );
                        assert!(
                            content.contains("done: bool"),
                            "{label}: missing extracted done prop:\n{content}"
                        );
                        match fw_id {
                            "dioxus" => assert!(content.contains("checked: done,"), "{label}:\n{content}"),
                            "leptos" => assert!(content.contains("checked=move || done"), "{label}:\n{content}"),
                            "yew" => {
                                assert!(content.contains("checked={done}"), "{label}:\n{content}");
                                assert!(content.contains("let title = props.title.clone();"), "{label}:\n{content}");
                                assert!(content.contains("let done = props.done;"), "{label}:\n{content}");
                            }
                            _ => {}
                        }
                    }
                    checked += 1;
                }
            }
            assert!(checked > 0, "{fw_id}/{}: no converted modules checked", fixture.dir);
            let _ = fs::remove_dir_all(&output);
        }
    }
}


#[test]
fn direct_jsx_and_sfc_converters_pass_syntax_guardrail() {
    use rustport::frameworks::HtmlTarget;
    use rustport::jsx_convert::convert_jsx;
    use rustport::sfc_convert::{convert_sfc, SfcFormat};

    let tsx_sample = r#"
        interface CardProps {
            title: string;
            tags: string[];
            active?: boolean;
            href: string;
        }
        export function Card({ title, tags, active = false, href }: CardProps) {
            return (
                <article className={`card ${active}`} data-count={tags}>
                    <a href={href} title={title}>{title}</a>
                    <input type="checkbox" checked={active} disabled={!active} />
                </article>
            );
        }
    "#;
    let vue_sample = "<script setup>const n = 1;</script><template><div class=\"box\" v-if=\"ok\"><p>{{ title }}</p></div></template>";
    let svelte_sample = "<script>let count = 0;</script><button on:click={inc}>{count}</button>";
    let astro_sample = "---\nconst title = 'Hi';\n---\n<main><h1>{title}</h1></main>";

    for target in [
        HtmlTarget::DioxusRsx,
        HtmlTarget::LeptosView,
        HtmlTarget::YewHtml,
    ] {
        let jsx_out = convert_jsx(tsx_sample, target, "Card");
        assert_rust_output_syntax_guardrail(&format!("jsx/{target:?}"), &jsx_out);
        let vue_out = convert_sfc(vue_sample, SfcFormat::Vue, target, "VueBox");
        assert_rust_output_syntax_guardrail(&format!("vue/{target:?}"), &vue_out);
        let svelte_out = convert_sfc(svelte_sample, SfcFormat::Svelte, target, "SvelteBtn");
        assert_rust_output_syntax_guardrail(&format!("svelte/{target:?}"), &svelte_out);
        let astro_out = convert_sfc(astro_sample, SfcFormat::Astro, target, "AstroMain");
        assert_rust_output_syntax_guardrail(&format!("astro/{target:?}"), &astro_out);
    }
}
struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn fixture_corpus_express_api_to_axum() {
    let axum_fw = frameworks::find("axum").expect("axum framework");
    let express_src = fixture_root("express-api");
    let express_scan =
        scan_project(&express_src, &SafetyLimits::default()).expect("scan express-api");
    assert!(
        express_scan
            .detected_stacks
            .iter()
            .any(|s| s == "Node.js Backend"),
        "expected Node.js Backend stack in {:?}",
        express_scan.detected_stacks
    );
    let axum_out = TempDirGuard(temp_output("express-api-axum"));
    let axum_report = run_port(
        &PortOptions {
            source: express_src,
            output: axum_out.0.clone(),
            copy_assets: false,
            files_only: false,
            resume: false,
            exclude: Vec::new(),
            warnings: Vec::new(),
            limits: SafetyLimits::default(),
        },
        axum_fw,
    )
    .expect("real port express-api -> axum");
    assert!(
        axum_report
            .written_files
            .iter()
            .any(|f| f == "src/routes.rs"),
        "written: {:?}",
        axum_report.written_files
    );
    let routes_rs = fs::read_to_string(axum_out.0.join("src/routes.rs")).expect("routes.rs");
    assert_rust_output_syntax_guardrail("express-api/src/routes.rs", &routes_rs);
    // All 4 routes + HTTP verbs must be present.
    assert!(routes_rs.contains("\"/health\""), "{routes_rs}");
    assert!(routes_rs.contains("get(get_health)"), "{routes_rs}");
    assert!(routes_rs.contains("\"/users\""), "{routes_rs}");
    assert!(routes_rs.contains("post(post_users)"), "{routes_rs}");
    assert!(routes_rs.contains("\"/users/{id}\""), "{routes_rs}");
    assert!(routes_rs.contains("get(get_users_id)"), "{routes_rs}");
    assert!(routes_rs.contains("delete(delete_users_id)"), "{routes_rs}");
    // Template literal fake routes and client calls must be suppressed.
    assert!(!routes_rs.contains("fake-open"), "{routes_rs}");
    assert!(!routes_rs.contains("fake-inside-template"), "{routes_rs}");
    assert!(!routes_rs.contains("external/ignore"), "{routes_rs}");

    let axum_status = rustport::porter::read_port_status(&axum_out.0, 10).expect("axum status");
    assert_eq!(axum_status.framework, "axum");
    assert!(!axum_status.truncated);
    assert!(
        !axum_status.pending_files.is_empty(),
        "expected JS backend files tracked as pending: {:?}",
        axum_status
    );
}

#[test]
fn fixture_corpus_electron_app_to_tauri() {
    let tauri_fw = frameworks::find("tauri").expect("tauri framework");
    let electron_src = fixture_root("electron-app");
    let electron_scan =
        scan_project(&electron_src, &SafetyLimits::default()).expect("scan electron-app");
    assert!(
        electron_scan
            .detected_stacks
            .iter()
            .any(|s| s.contains("Electron")),
        "expected Electron stack in {:?}",
        electron_scan.detected_stacks
    );
    let tauri_out = TempDirGuard(temp_output("electron-app-tauri"));
    let tauri_report = run_port(
        &PortOptions {
            source: electron_src,
            output: tauri_out.0.clone(),
            copy_assets: false,
            files_only: false,
            resume: false,
            exclude: Vec::new(),
            warnings: Vec::new(),
            limits: SafetyLimits::default(),
        },
        tauri_fw,
    )
    .expect("real port electron-app -> tauri");
    assert!(
        tauri_report
            .written_files
            .iter()
            .any(|f| f == "src/commands.rs"),
        "written: {:?}",
        tauri_report.written_files
    );
    let commands_rs =
        fs::read_to_string(tauri_out.0.join("src/commands.rs")).expect("commands.rs");
    assert_rust_output_syntax_guardrail("electron-app/src/commands.rs", &commands_rs);
    // Deduplicated across main.ts + preload.ts: each handler emitted exactly once.
    assert_eq!(
        commands_rs.matches("pub async fn files_read").count(),
        1,
        "{commands_rs}"
    );
    assert_eq!(
        commands_rs.matches("pub async fn app_quit").count(),
        1,
        "{commands_rs}"
    );
    assert_eq!(
        commands_rs.matches("pub async fn app_version").count(),
        1,
        "{commands_rs}"
    );
    // Template literal fake channels must not leak in either normalized or raw form.
    assert!(!commands_rs.contains("fake_open"), "{commands_rs}");
    assert!(!commands_rs.contains("fake:open"), "{commands_rs}");
    assert!(!commands_rs.contains("fake_multiline"), "{commands_rs}");
    assert!(!commands_rs.contains("fake:multiline"), "{commands_rs}");

    let tauri_status = rustport::porter::read_port_status(&tauri_out.0, 10).expect("tauri status");
    assert_eq!(tauri_status.framework, "tauri");
    assert!(!tauri_status.truncated);
    assert!(
        !tauri_status.pending_files.is_empty(),
        "expected TS desktop files tracked as pending: {:?}",
        tauri_status
    );
}

#[test]
fn fixture_corpus_native_gui_egui_and_iced_have_balanced_syntax() {
    for (fw_id, marker) in [
        ("egui", "pub fn show(&mut self, ui: &mut egui::Ui)"),
        ("iced", "pub fn view(&self) -> Element<'_, Message>"),
    ] {
        let fw = frameworks::find(fw_id).expect("known native gui target");
        for fixture in FIXTURES {
            let output = temp_output(&format!("native_gui_{fw_id}_{}", fixture.dir));
            let report = run_port(
                &PortOptions {
                    source: fixture_root(fixture.dir),
                    output: output.clone(),
                    copy_assets: false,
                    files_only: false,
                    resume: false,
                    exclude: Vec::new(),
                    warnings: Vec::new(),
                    limits: SafetyLimits::default(),
                },
                fw,
            )
            .unwrap_or_else(|e| panic!("native gui port {fw_id}/{} failed: {e}", fixture.dir));

            let mut checked = 0usize;
            for rel in &report.written_files {
                if let Some(name) = rel.strip_prefix("src/converted/") {
                    if name == "mod.rs" {
                        continue;
                    }
                    let content = fs::read_to_string(output.join(rel)).unwrap();
                    let label = format!("{fw_id}/{}/{rel}", fixture.dir);
                    assert_rust_output_syntax_guardrail(&label, &content);
                    assert!(content.contains(marker), "{label}: missing {marker}");
                    checked += 1;
                }
            }
            assert!(checked > 0, "{fw_id}/{}: no converted modules checked", fixture.dir);
            let _ = fs::remove_dir_all(&output);
        }
    }
}


#[test]
fn fixture_corpus_native_gui_slint_layout_and_verify() {
    let fw = frameworks::find("slint").expect("slint framework");
    for fixture in FIXTURES {
        let output = temp_output(&format!("native_gui_slint_{}", fixture.dir));
        let report = run_port(
            &PortOptions {
                source: fixture_root(fixture.dir),
                output: output.clone(),
                copy_assets: false,
                files_only: false,
                resume: false,
                exclude: Vec::new(),
                warnings: Vec::new(),
                limits: SafetyLimits::default(),
            },
            fw,
        )
        .unwrap_or_else(|e| panic!("slint port {} failed: {e}", fixture.dir));

        assert!(output.join("build.rs").is_file(), "missing build.rs for {}", fixture.dir);
        assert!(output.join("ui/app.slint").is_file(), "missing ui/app.slint for {}", fixture.dir);
        let cargo = fs::read_to_string(output.join("Cargo.toml")).unwrap();
        assert!(cargo.contains("slint = \"1.9\""), "{cargo}");
        assert!(cargo.contains("slint-build = \"1.9\""), "{cargo}");
        let main_rs = fs::read_to_string(output.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("slint::include_modules!();"), "{main_rs}");
        assert!(!output.join("src/converted/mod.rs").exists(), "slint must not emit src/converted/mod.rs");

        let slint_mods: Vec<&String> = report
            .written_files
            .iter()
            .filter(|rel| rel.starts_with("ui/converted/") && rel.ends_with(".slint"))
            .collect();
        assert!(!slint_mods.is_empty(), "{}: expected ui/converted/*.slint modules", fixture.dir);

        let verify = rustport::verify::verify_port_output(&output, 50)
            .unwrap_or_else(|e| panic!("verify slint {} failed: {e}", fixture.dir));
        assert!(
            verify.passed,
            "verify slint {} failed: drift={:?} missing={:?} orphan={:?} symlinks={:?}",
            fixture.dir, verify.manifest_drift, verify.missing_modules,
            verify.orphaned_modules, verify.symlink_violations
        );
        let _ = fs::remove_dir_all(&output);
    }
}
