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
