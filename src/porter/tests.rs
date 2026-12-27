use super::state::parse_resume_state;
use super::*;
use crate::frameworks;
use std::time::{SystemTime, UNIX_EPOCH};

fn test_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("rustport-porter-tests")
        .join(format!("{label}_{}_{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn converts_idents_to_pascal_case() {
    assert_eq!(to_pascal_case("index"), "Index");
    assert_eq!(to_pascal_case("home_page"), "HomePage");
    assert_eq!(to_pascal_case(""), "Page");
}

#[test]
fn skips_existing_files_without_force_and_enforces_cumulative_max_bytes() {
    let base = test_dir("guards");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&out).unwrap();
    fs::write(src.join("a.css"), "1234567890").unwrap();
    fs::write(src.join("b.css"), "1234567890").unwrap();
    fs::write(out.join("Cargo.toml"), "KEEP_ME").unwrap();

    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: true,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits {
            max_files: 100,
            max_bytes: 15,
            allow_overwrite: false,
            dry_run: false,
        },
    };
    let report = run_port(&opts, fw).unwrap();
    assert_eq!(fs::read_to_string(out.join("Cargo.toml")).unwrap(), "KEEP_ME");
    assert!(report.skipped_files.iter().any(|f| f == "Cargo.toml"));
    assert!(report.copied_assets_count <= 1);
    assert!(report.to_json().contains("\"schema_version\": 1"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn dry_run_copy_assets_writes_nothing() {
    let base = test_dir("dry_assets");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("style.css"), "body{}").unwrap();

    let fw = frameworks::find("axum").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: true,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits {
            dry_run: true,
            ..SafetyLimits::default()
        },
    };
    let report = run_port(&opts, fw).unwrap();
    assert!(!out.exists());
    assert_eq!(report.copied_assets_count, 1);
    assert!(report.written_files.iter().any(|f| f == "assets/style.css"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn writes_porting_state_and_dry_run_plans_it() {
    let base = test_dir("state");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
    fs::write(src.join("app.js"), "console.log(1);").unwrap();
    let fw = frameworks::find("dioxus").unwrap();

    let dry_opts = PortOptions {
        source: src.clone(),
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits {
            dry_run: true,
            ..SafetyLimits::default()
        },
    };
    let dry = run_port(&dry_opts, fw).unwrap();
    assert!(dry.written_files.iter().any(|f| f == "PORTING_STATE.json"));
    assert!(!out.exists(), "dry-run must not write state file");

    let opts = PortOptions {
        limits: SafetyLimits::default(),
        ..dry_opts
    };
    run_port(&opts, fw).unwrap();
    let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
    assert!(state.contains("\"schema_version\": 1"), "{state}");
    assert!(state.contains("\"framework\": \"dioxus\""), "{state}");
    assert!(state.contains("src/converted/index.rs"), "{state}");
    assert!(state.contains("{\"path\": \"app.js\", \"status\": \"pending\"}"), "{state}");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn cumulative_conversion_byte_cap_skips_later_files() {
    let base = test_dir("cumulative_cap");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    // Two HTML files of equal size; cap fits only the first.
    let page = "<html><body><h1>0123456789</h1></body></html>";
    fs::write(src.join("a.html"), page).unwrap();
    fs::write(src.join("b.html"), page).unwrap();

    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits {
            max_bytes: page.len() as u64,
            ..SafetyLimits::default()
        },
    };
    let report = run_port(&opts, fw).unwrap();
    assert_eq!(report.converted_html_count, 1);
    assert!(out.join("src/converted/a.rs").is_file());
    assert!(!out.join("src/converted/b.rs").exists());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn converted_html_count_skips_existing_files_without_force() {
    let base = test_dir("html_skip_count");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(out.join("src/converted")).unwrap();
    fs::write(src.join("index.html"), "<html><body><h1>Hi</h1></body></html>").unwrap();
    fs::write(out.join("src/converted/index.rs"), "// existing").unwrap();

    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out,
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert_eq!(report.converted_html_count, 0);
    assert!(report.skipped_files.iter().any(|f| f == "src/converted/index.rs"));

    let _ = fs::remove_dir_all(&base);
}
#[test]
fn port_json_reports_truncation_and_skipped_reasons() {
    let base = test_dir("honesty");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("a.html"), "<html><body>A</body></html>").unwrap();
    fs::write(src.join("b.html"), "<html><body>B</body></html>").unwrap();
    fs::write(src.join("c.html"), "<html><body>C</body></html>").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out,
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits {
            max_files: 1,
            ..SafetyLimits::default()
        },
    };
    let report = run_port(&opts, fw).unwrap();
    assert!(report.truncated);
    assert!(report.to_json().contains("\"truncated\": true"), "{}", report.to_json());
    assert!(report.format_human().contains("Truncated"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn invalid_utf8_html_is_accounted_not_dropped() {
    let base = test_dir("invalid_utf8");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), b"<html><body>caf\xe9</body></html>").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert_eq!(report.converted_html_count, 0);
    assert!(
        report
            .skipped_with_reason
            .iter()
            .any(|(p, r)| p == "index.html" && r == "invalid_utf8"),
        "{:?}",
        report.skipped_with_reason
    );
    let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
    assert!(state.contains("\"path\": \"index.html\""), "{state}");
    assert!(state.contains("\"reason\": \"invalid_utf8\""), "{state}");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn handwritten_converted_file_not_claimed_as_converted() {
    let base = test_dir("handwritten");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(out.join("src/converted")).unwrap();
    fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
    fs::write(out.join("src/converted/index.rs"), "// handwritten").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    run_port(&opts, fw).unwrap();
    assert_eq!(
        fs::read_to_string(out.join("src/converted/index.rs")).unwrap(),
        "// handwritten"
    );
    let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
    assert!(state.contains("\"converted_modules\": []"), "{state}");
    assert!(
        state.contains("\"preexisting_modules\": [\"src/converted/index.rs\"]"),
        "{state}"
    );
    let _ = fs::remove_dir_all(&base);
}
#[cfg(unix)]
#[test]
fn backslash_filename_reported_faithfully_and_converted() {
    let base = test_dir("backslash");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("back\\slash.html"), "<html><body>Hi</body></html>").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert_eq!(report.scan.html_files, vec!["back\\slash.html".to_string()]);
    assert_eq!(report.converted_html_count, 1);
    assert!(report.skipped_with_reason.is_empty(), "{:?}", report.skipped_with_reason);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn port_converts_vue_sfc_and_accounts_for_it() {
    let base = test_dir("vue_sfc");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        src.join("App.vue"),
        "<script setup>const t = 'x';</script><template><div class=\"app\" v-if=\"ok\"><h1>{{ title }}</h1></div></template>",
    )
    .unwrap();
    fs::write(src.join("Widget.svelte"), "<p on:click={go}>hi</p>").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert_eq!(report.scan.sfc_files.len(), 2, "{:?}", report.scan.sfc_files);
    assert_eq!(report.converted_sfc_count, 2);
    assert!(report.to_json().contains("\"converted_sfc_count\": 2"), "{}", report.to_json());
    let app = fs::read_to_string(out.join("src/converted/app.rs")).unwrap();
    assert!(app.contains("if ok {"), "{app}");
    assert!(app.contains("\"{title}\""), "{app}");
    // Accounting: SFC files are converted, never in skipped_with_reason.
    assert!(
        !report.skipped_with_reason.iter().any(|(p, _)| p.ends_with(".vue") || p.ends_with(".svelte")),
        "{:?}",
        report.skipped_with_reason
    );
    let manifest = fs::read_to_string(out.join("PORTING_MANIFEST.json")).unwrap();
    assert!(manifest.contains("\"sfc_files\""), "{manifest}");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn port_sfc_skipped_with_reason_for_non_html_target() {
    let base = test_dir("vue_sfc_axum");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("App.vue"), "<template><p>hi</p></template>").unwrap();
    let fw = frameworks::find("axum").unwrap();
    let opts = PortOptions {
        source: src,
        output: out,
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert_eq!(report.converted_sfc_count, 0);
    assert!(
        report
            .skipped_with_reason
            .iter()
            .any(|(p, r)| p == "App.vue" && r == "framework_no_html_target"),
        "{:?}",
        report.skipped_with_reason
    );
    let _ = fs::remove_dir_all(&base);
}

fn resume_opts(src: PathBuf, out: PathBuf, limits: SafetyLimits) -> PortOptions {
    PortOptions {
        source: src,
        output: out,
        copy_assets: false,
        files_only: false,
        resume: true,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits,
    }
}

#[test]
fn resume_skips_done_modules_and_reports_counts() {
    let base = test_dir("resume_done");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let first = PortOptions {
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        ..resume_opts(src.clone(), out.clone(), SafetyLimits::default())
    };
    run_port(&first, fw).unwrap();
    // Hand-edit the converted module; resume must not touch it.
    let module = out.join("src/converted/index.rs");
    let edited = format!("{}// hand edit\n", fs::read_to_string(&module).unwrap());
    fs::write(&module, &edited).unwrap();
    // A new source file appears between runs.
    fs::write(src.join("about.html"), "<html><body>About</body></html>").unwrap();

    let report = run_port(
        &resume_opts(src, out.clone(), SafetyLimits::default()),
        fw,
    )
    .unwrap();
    assert!(report.resumed);
    assert_eq!(report.already_done, 1);
    assert_eq!(report.newly_converted, 1);
    assert!(report.to_json().contains("\"resumed\": true"), "{}", report.to_json());
    assert!(report.to_json().contains("\"already_done\": 1"), "{}", report.to_json());
    assert_eq!(fs::read_to_string(&module).unwrap(), edited);
    assert!(out.join("src/converted/about.rs").is_file());
    let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
    assert!(state.contains("src/converted/index.rs"), "{state}");
    assert!(state.contains("src/converted/about.rs"), "{state}");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resume_retries_skipped_after_cap_raised() {
    let base = test_dir("resume_retry");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    let page = "<html><body><h1>0123456789</h1></body></html>";
    fs::write(src.join("a.html"), page).unwrap();
    fs::write(src.join("b.html"), page).unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let first = PortOptions {
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        ..resume_opts(
            src.clone(),
            out.clone(),
            SafetyLimits {
                max_bytes: page.len() as u64 + 1,
                ..SafetyLimits::default()
            },
        )
    };
    let first_report = run_port(&first, fw).unwrap();
    assert_eq!(first_report.converted_html_count, 1);
    assert!(
        first_report
            .skipped_with_reason
            .iter()
            .any(|(p, r)| p == "b.html" && r == "byte_cap_exceeded"),
        "{:?}",
        first_report.skipped_with_reason
    );

    let report = run_port(
        &resume_opts(src, out.clone(), SafetyLimits::default()),
        fw,
    )
    .unwrap();
    assert!(report.resumed);
    assert_eq!(report.already_done, 1);
    assert_eq!(report.retried, 1);
    assert_eq!(report.newly_converted, 1);
    assert!(out.join("src/converted/b.rs").is_file());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resume_malformed_state_errors_and_leaves_state_untouched() {
    let base = test_dir("resume_malformed");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&out).unwrap();
    fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
    fs::write(out.join("PORTING_STATE.json"), "{not json").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let err = run_port(&resume_opts(src, out.clone(), SafetyLimits::default()), fw)
        .expect_err("malformed state must fail");
    assert_eq!(err.kind, crate::safety::ErrorKind::Safety);
    assert_eq!(
        fs::read_to_string(out.join("PORTING_STATE.json")).unwrap(),
        "{not json"
    );
    assert!(!out.join("Cargo.toml").exists(), "nothing written on state failure");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resume_traversal_state_entries_rejected() {
    let base = test_dir("resume_traversal");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::create_dir_all(&out).unwrap();
    fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    for state in [
        r#"{"schema_version":1,"framework":"dioxus","converted_modules":["../evil.rs"],"preexisting_modules":[],"pending":[]}"#,
        r#"{"schema_version":1,"framework":"dioxus","converted_modules":[],"preexisting_modules":[],"pending":[{"path":"../../etc/passwd","status":"skipped","reason":"x"}]}"#,
        r#"{"schema_version":1,"framework":"leptos","converted_modules":[],"preexisting_modules":[],"pending":[]}"#,
    ] {
        fs::write(out.join("PORTING_STATE.json"), state).unwrap();
        let err = run_port(
            &resume_opts(src.clone(), out.clone(), SafetyLimits::default()),
            fw,
        )
        .expect_err("hostile state must fail");
        assert_eq!(err.kind, crate::safety::ErrorKind::Safety, "{state}");
        assert_eq!(
            fs::read_to_string(out.join("PORTING_STATE.json")).unwrap(),
            state
        );
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resume_dry_run_plans_without_writing() {
    let base = test_dir("resume_dry");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let first = PortOptions {
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        ..resume_opts(src.clone(), out.clone(), SafetyLimits::default())
    };
    run_port(&first, fw).unwrap();
    let state_before = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
    fs::write(src.join("new.html"), "<html><body>New</body></html>").unwrap();
    let report = run_port(
        &resume_opts(
            src,
            out.clone(),
            SafetyLimits {
                dry_run: true,
                ..SafetyLimits::default()
            },
        ),
        fw,
    )
    .unwrap();
    assert!(report.resumed);
    assert_eq!(report.already_done, 1);
    assert_eq!(report.newly_converted, 1);
    assert!(!out.join("src/converted/new.rs").exists());
    assert_eq!(
        fs::read_to_string(out.join("PORTING_STATE.json")).unwrap(),
        state_before
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn css_copied_with_mapping_plan_section_and_module_header() {
    let base = test_dir("css_pipeline");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(src.join("components")).unwrap();
    fs::write(
        src.join("App.vue"),
        "<template><div class=\"app\">hi</div></template>",
    )
    .unwrap();
    fs::write(src.join("plain.html"), "<html><body>plain</body></html>").unwrap();
    fs::write(
        src.join("components/Card.vue"),
        "<template><section class=\"card\">c</section></template>",
    )
    .unwrap();
    fs::write(src.join("style.css"), ".app { color: red; }").unwrap();
    fs::write(src.join("components/card.css"), ".card { color: blue; }").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: true,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert_eq!(report.copied_assets_count, 2);
    assert!(out.join("assets/style.css").is_file());
    assert!(out.join("assets/components/card.css").is_file());

    let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
    assert!(state.contains("\"styles\""), "{state}");
    assert!(state.contains("\"source\": \"style.css\""), "{state}");
    assert!(state.contains("\"copied_to\": \"assets/style.css\""), "{state}");
    // Root stylesheet used by class-referencing modules only.
    assert!(state.contains("src/converted/app.rs"), "{state}");
    assert!(state.contains("src/converted/card.rs"), "{state}");
    let styles_part = state.split("\"styles\"").nth(1).unwrap();
    assert!(!styles_part.contains("plain.rs"), "{state}");

    let plan = fs::read_to_string(out.join("PORTING_PLAN.md")).unwrap();
    assert!(plan.contains("## Styles"), "{plan}");
    assert!(plan.contains("`style.css` -> `assets/style.css`"), "{plan}");
    assert!(plan.contains("used by:"), "{plan}");

    let app = fs::read_to_string(out.join("src/converted/app.rs")).unwrap();
    assert!(
        app.starts_with("// Stylesheet: assets/style.css (copied from style.css)"),
        "{app}"
    );
    let card = fs::read_to_string(out.join("src/converted/card.rs")).unwrap();
    assert!(card.contains("// Stylesheet: assets/style.css"), "{card}");
    assert!(
        card.contains("// Stylesheet: assets/components/card.css (copied from components/card.css)"),
        "{card}"
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn no_css_project_has_empty_styles_and_no_plan_section() {
    let base = test_dir("no_css");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body class=\"x\">Hi</body></html>").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: true,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    run_port(&opts, fw).unwrap();
    let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
    assert!(state.contains("\"styles\": []"), "{state}");
    let plan = fs::read_to_string(out.join("PORTING_PLAN.md")).unwrap();
    assert!(!plan.contains("## Styles"), "{plan}");
    let module = fs::read_to_string(out.join("src/converted/index.rs")).unwrap();
    assert!(!module.contains("Stylesheet:"), "{module}");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn css_not_copied_still_accounted_and_unmapped() {
    let base = test_dir("css_not_copied");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body class=\"x\">Hi</body></html>").unwrap();
    fs::write(src.join("style.css"), ".x {}").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert!(
        report
            .skipped_with_reason
            .iter()
            .any(|(p, r)| p == "style.css" && r == "copy_assets_not_requested"),
        "{:?}",
        report.skipped_with_reason
    );
    let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
    assert!(state.contains("\"styles\": []"), "{state}");
    let module = fs::read_to_string(out.join("src/converted/index.rs")).unwrap();
    assert!(!module.contains("Stylesheet:"), "{module}");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn asset_pipeline_copies_referenced_and_public_with_rewrites() {
    let base = test_dir("asset_pipeline");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(src.join("src/assets")).unwrap();
    fs::create_dir_all(src.join("public")).unwrap();
    fs::create_dir_all(src.join("src/fonts")).unwrap();
    fs::write(
        src.join("src/App.tsx"),
        "export default function App() { return <main><img src=\"/logo.png\" /><img src=\"./assets/hero image.png\" /></main>; }",
    )
    .unwrap();
    fs::write(src.join("src/style.css"), "@font-face { src: url(./fonts/main.woff2); } body { color: red; }").unwrap();
    fs::write(src.join("public/logo.png"), b"logo").unwrap();
    fs::write(src.join("public/unused.txt"), b"unused").unwrap();
    fs::write(src.join("src/assets/hero image.png"), b"hero").unwrap();
    fs::write(src.join("src/fonts/main.woff2"), b"font").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: true,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    // Relative structure preserved under assets/.
    assert!(out.join("assets/public/logo.png").is_file());
    assert!(out.join("assets/public/unused.txt").is_file(), "unreferenced public asset copied");
    assert!(out.join("assets/src/fonts/main.woff2").is_file());
    assert!(out.join("assets/src/style.css").is_file());
    // Reference rewritten in generated code (simple string match).
    let module = fs::read_to_string(out.join("src/converted/app.rs")).unwrap();
    assert!(module.contains("assets/public/logo.png"), "{module}");
    assert!(!module.contains("\"/logo.png\""), "{module}");
    // State records assets with referenced_by.
    let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
    assert!(state.contains("\"assets\""), "{state}");
    assert!(state.contains("src/converted/app.rs"), "{state}");
    let logo = report.assets.iter().find(|a| a.source == "public/logo.png").unwrap();
    assert_eq!(logo.copied_to, "assets/public/logo.png");
    assert_eq!(logo.referenced_by, vec!["src/converted/app.rs"]);
    let font = report.assets.iter().find(|a| a.source == "src/fonts/main.woff2").unwrap();
    assert_eq!(font.referenced_by, vec!["src/style.css"]);
    let _ = fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn asset_names_sanitized_and_case_collisions_deduped() {
    let base = test_dir("asset_names");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(src.join("public")).unwrap();
    fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
    // Legal on Linux, hostile on Windows / case-insensitive disks.
    fs::write(src.join("public/CON.png"), b"a").unwrap();
    fs::write(src.join("public/Logo.png"), b"b").unwrap();
    fs::write(src.join("public/logo.PNG"), b"c").unwrap();
    fs::write(src.join("public/trailing... .png"), b"d").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: true,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    let targets: Vec<&str> = report.assets.iter().map(|a| a.copied_to.as_str()).collect();
    assert!(targets.contains(&"assets/public/CON_.png"), "{targets:?}");
    let lowers: Vec<String> = targets.iter().map(|s| s.to_lowercase()).collect();
    let mut deduped = lowers.clone();
    deduped.sort();
    deduped.dedup();
    assert_eq!(deduped.len(), lowers.len(), "{targets:?}");
    for target in &targets {
        assert!(out.join(target).is_file(), "{target}");
        assert!(!target.contains("..."), "{target}");
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn excluded_files_accounted_in_port_report_and_state() {
    let base = test_dir("excluded_port");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
    fs::write(src.join("debug.log"), "x").unwrap();
    let fw = frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: true,
        files_only: false,
        resume: false,
        exclude: vec!["*.log".to_string()],
        warnings: vec!["unknown config key 'x' ignored".to_string()],
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert_eq!(report.scan.excluded_files, vec!["debug.log"]);
    assert!(report
        .skipped_with_reason
        .contains(&("debug.log".to_string(), "excluded_by_config".to_string())));
    assert!(report.to_json().contains("unknown config key"));
    let state = fs::read_to_string(out.join("PORTING_STATE.json")).unwrap();
    assert!(state.contains("excluded_by_config"), "{state}");
    assert!(!out.join("assets/debug.log").exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resume_state_backslash_traversal_rejected() {
    let bad = r#"{"schema_version":1,"framework":"dioxus","pending":[{"path":"..\\evil.txt","status":"skipped"}]}"#;
    assert!(parse_resume_state(bad, "dioxus").is_err());
    let bad2 = r#"{"schema_version":1,"framework":"dioxus","assets":[{"source":"a.png","copied_to":"assets/../../evil.png","referenced_by":[]}]}"#;
    assert!(parse_resume_state(bad2, "dioxus").is_err());
    let dup = r#"{"schema_version":1,"schema_version":1,"framework":"dioxus"}"#;
    assert!(parse_resume_state(dup, "dioxus").is_err());
    // A Unix backslash filename stays legal.
    let ok = r#"{"schema_version":1,"framework":"dioxus","pending":[{"path":"back\\slash.html","status":"skipped"}]}"#;
    assert!(parse_resume_state(ok, "dioxus").is_ok());
}

#[test]
fn css_and_tailwind_wiring_in_main_rs_and_index_html() {
    let base = test_dir("css-tailwind-wiring");
    let src = base.join("src_app");
    fs::create_dir_all(src.join("src")).unwrap();
    fs::write(
        src.join("src/globals.css"),
        "@import \"tailwindcss\";\nbody { margin: 0; }\n",
    )
    .unwrap();
    fs::write(src.join("src/Card.module.css"), ".card { padding: 8px; }\n").unwrap();
    fs::write(src.join("src/App.tsx"), "export function App() { return <div className=\"card\">Hi</div>; }").unwrap();

    // Dioxus wires global Tailwind CSS into src/main.rs via asset! + document::Stylesheet,
    // and skips *.module.css from global wiring.
    let dioxus_out = base.join("out_dioxus");
    let dioxus_fw = frameworks::find("dioxus").unwrap();
    let dioxus_opts = PortOptions {
        source: src.clone(),
        output: dioxus_out.clone(),
        copy_assets: true,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let _ = run_port(&dioxus_opts, dioxus_fw).unwrap();
    let d_main = fs::read_to_string(dioxus_out.join("src/main.rs")).unwrap();
    assert!(d_main.contains("asset!(\"/assets/src/globals.css\")"), "{d_main}");
    assert!(d_main.contains("document::Stylesheet { href: STYLE_0 }"), "{d_main}");
    assert!(d_main.contains("Tailwind entry detected"), "{d_main}");
    assert!(!d_main.contains("Card.module.css"), "{d_main}");
    assert!(!dioxus_out.join("index.html").exists());
    let d_plan = fs::read_to_string(dioxus_out.join("PORTING_PLAN.md")).unwrap();
    assert!(d_plan.contains("[Tailwind entry]"), "{d_plan}");

    // Leptos & Yew generate index.html with Trunk CSS links and note it in src/main.rs.
    for fw_id in ["leptos", "yew"] {
        let out = base.join(format!("out_{fw_id}"));
        let fw = frameworks::find(fw_id).unwrap();
        let opts = PortOptions {
            source: src.clone(),
            output: out.clone(),
            copy_assets: true,
            files_only: false,
            resume: false,
            exclude: Vec::new(),
            warnings: Vec::new(),
            limits: SafetyLimits::default(),
        };
        let report = run_port(&opts, fw).unwrap();
        assert!(report.written_files.iter().any(|f| f == "index.html"), "{fw_id}: {:?}", report.written_files);
        let html = fs::read_to_string(out.join("index.html")).unwrap();
        assert!(html.contains("<link data-trunk rel=\"css\" href=\"assets/src/globals.css\" />"), "{fw_id}: {html}");
        assert!(html.contains("Tailwind entry detected"), "{fw_id}: {html}");
        assert!(!html.contains("Card.module.css"), "{fw_id}: {html}");
        let main = fs::read_to_string(out.join("src/main.rs")).unwrap();
        assert!(main.contains("Stylesheets wired in index.html"), "{fw_id}: {main}");
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn file_based_page_to_route_wiring_generates_plan_table_and_router_stubs() {
    let base = test_dir("page-to-route-wiring");
    let cases = [
        ("tests/fixtures/nextjs-app", "dioxus", "/about", "pub enum Route", "Next.js App Router"),
        ("tests/fixtures/sveltekit", "leptos", "/about", "pub fn AppRouter()", "SvelteKit"),
        ("tests/fixtures/astro-site", "yew", "/", "pub fn switch(routes: Route)", "Astro"),
    ];

    for (fixture, fw_id, expected_route, expected_stub, expected_kind) in cases {
        let out = base.join(format!("out_{fw_id}"));
        let fw = frameworks::find(fw_id).unwrap();
        let opts = PortOptions {
            source: PathBuf::from(fixture),
            output: out.clone(),
            copy_assets: true,
            files_only: false,
            resume: false,
            exclude: Vec::new(),
            warnings: Vec::new(),
            limits: SafetyLimits::default(),
        };
        let report = run_port(&opts, fw).unwrap();
        assert!(report.written_files.iter().any(|f| f == "src/routes.rs"), "{fw_id}: {:?}", report.written_files);
        let plan = fs::read_to_string(out.join("PORTING_PLAN.md")).unwrap();
        assert!(plan.contains("## Routes"), "{fw_id}:\n{plan}");
        assert!(plan.contains(&format!("| `{expected_route}` |")), "{fw_id}:\n{plan}");
        assert!(plan.contains(expected_kind), "{fw_id}:\n{plan}");
        let routes_rs = fs::read_to_string(out.join("src/routes.rs")).unwrap();
        assert!(routes_rs.contains(expected_stub), "{fw_id}:\n{routes_rs}");
        let main_rs = fs::read_to_string(out.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("pub mod routes;"), "{fw_id}:\n{main_rs}");
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn read_port_status_summarizes_progress_next_batch_and_rejects_bad_state() {
    let dir = test_dir("port_status_reader");
    let src = dir.join("src_app");
    let out = dir.join("out_app");
    fs::create_dir_all(src.join("src")).unwrap();
    fs::write(
        src.join("package.json"),
        r#"{"dependencies":{"react":"18.0.0"}}"#,
    )
    .unwrap();
    fs::write(src.join("src/App.tsx"), "export default function App() { return <h1>Hi</h1>; }").unwrap();
    fs::write(src.join("src/api.ts"), "export const API = '/v1';").unwrap();
    fs::write(src.join("src/store.ts"), "export const state = {};").unwrap();
    fs::write(src.join("src/utils.ts"), "export const add = (a: number, b: number) => a + b;").unwrap();

    let fw = crate::frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src.clone(),
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: vec![],
        warnings: vec![],
        limits: SafetyLimits::default(),
    };
    run_port(&opts, fw).unwrap();

    // Read status with limit=2: pending has 3 TS files, next_batch must be capped at 2.
    let status = read_port_status(&out, 2).unwrap();
    assert_eq!(status.framework, "dioxus");
    assert_eq!(status.converted_modules.len(), 1);
    assert_eq!(status.pending_files.len(), 4);
    assert_eq!(status.next_batch.len(), 2);
    assert_eq!(status.percent_done(), 20);

    let parsed = crate::json::parse(&status.to_json()).unwrap();
    assert!(matches!(parsed.get("schema_version"), Some(crate::json::Value::Number(n)) if *n == 1.0));
    assert!(matches!(parsed.get("counts").and_then(|c| c.get("percent_done")), Some(crate::json::Value::Number(n)) if *n == 20.0));
    let human = status.to_human();
    assert!(human.contains("20% done"));
    assert!(human.contains("next batch to port (2 shown)"));

    // Invalid limit rejected.
    assert!(read_port_status(&out, 0).is_err());
    assert!(read_port_status(&out, MAX_STATUS_BATCH_LIMIT + 1).is_err());

    // Missing PORTING_STATE.json rejected cleanly.
    let empty = dir.join("empty_out");
    fs::create_dir_all(&empty).unwrap();
    let err = read_port_status(&empty, 10).unwrap_err();
    assert!(err.message.contains("no PORTING_STATE.json found"));

    // Traversal inside PORTING_STATE.json rejected cleanly.
    let bad = dir.join("bad_out");
    fs::create_dir_all(&bad).unwrap();
    fs::write(
        bad.join("PORTING_STATE.json"),
        r#"{"schema_version":1,"framework":"dioxus","converted_modules":["src/converted/app.rs"],"pending":[{"path":"../evil.ts","status":"pending"}]}"#,
    )
    .unwrap();
    let bad_err = read_port_status(&bad, 10).unwrap_err();
    assert!(bad_err.message.contains("unsafe pending path"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn selective_port_with_only_filters_accounts_resumes_and_blocks_hostile_patterns() {
    let dir = test_dir("selective_only");
    let src = dir.join("src_app");
    let out = dir.join("out_app");
    fs::create_dir_all(src.join("src/pages")).unwrap();
    fs::create_dir_all(src.join("src/components")).unwrap();
    fs::write(
        src.join("package.json"),
        r#"{"dependencies":{"react":"18.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        src.join("src/pages/Home.tsx"),
        "export default function Home() { return <h1>Home</h1>; }",
    )
    .unwrap();
    fs::write(
        src.join("src/pages/About.tsx"),
        "export default function About() { return <h1>About</h1>; }",
    )
    .unwrap();
    fs::write(
        src.join("src/components/Badge.tsx"),
        "export default function Badge() { return <span>New</span>; }",
    )
    .unwrap();

    let fw = crate::frameworks::find("dioxus").unwrap();
    let opts = PortOptions {
        source: src.clone(),
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: vec![],
        warnings: vec![],
        limits: SafetyLimits::default(),
    };

    // Hostile traversal or absolute patterns blocked (exit 2)
    assert!(run_port_with_only(&opts, fw, &["../evil.tsx".to_string()]).is_err());
    assert!(run_port_with_only(&opts, fw, &["/etc/passwd".to_string()]).is_err());

    // Batch 1: only src/pages/*.tsx (2 converted, Badge.tsx recorded as filtered_by_only)
    let r1 = run_port_with_only(&opts, fw, &["src/pages/*.tsx".to_string()]).unwrap();
    assert_eq!(r1.converted_jsx_count, 2);
    assert!(
        r1.skipped_with_reason
            .iter()
            .any(|(p, r)| p == "src/components/Badge.tsx" && r == "filtered_by_only")
    );

    // Batch 2: --resume + --file ./src/components/Badge.tsx (leaves 2 pages already_done, converts Badge)
    let mut resume_opts = opts.clone();
    resume_opts.resume = true;
    let r2 = run_port_with_only(
        &resume_opts,
        fw,
        &["./src/components/Badge.tsx".to_string()],
    )
    .unwrap();
    assert_eq!(r2.already_done, 2);
    assert_eq!(r2.newly_converted, 1);
    assert_eq!(r2.converted_jsx_count, 1);

    let _ = fs::remove_dir_all(&dir);
}


#[test]
fn axum_port_extracts_backend_routes_into_router_and_plan() {
    let base = test_dir("axum_backend_routes");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(src.join("app/api/orders/[orderId]")).unwrap();
    fs::write(
        src.join("server.js"),
        "const app = express();\napp.get('/health', health);\napp.post('/users/:id', updateUser);\napp.get('/users/:id', getUser);\n",
    )
    .unwrap();
    fs::write(
        src.join("api.py"),
        "from fastapi import FastAPI\napp = FastAPI()\n@app.delete('/items/{item_id}')\nasync def del_item(item_id: int):\n    pass\n",
    )
    .unwrap();
    fs::write(
        src.join("flask_app.py"),
        "from flask import Flask\napp = Flask(__name__)\n@app.route('/legacy/<int:num>', methods=['GET', 'PUT'])\ndef legacy(num):\n    return str(num)\n",
    )
    .unwrap();
    fs::write(
        src.join("main.go"),
        "package main\nfunc main() {\n    r.PATCH(\"/go/widgets/:slug\", patchWidget)\n}\n",
    )
    .unwrap();
    fs::write(
        src.join("app/api/orders/[orderId]/route.ts"),
        "export async function GET() { return Response.json({}); }\nexport async function POST() { return Response.json({}); }\n",
    )
    .unwrap();

    let fw = frameworks::find("axum").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert!(
        report.written_files.iter().any(|f| f == "src/routes.rs"),
        "{:?}",
        report.written_files
    );

    let routes_rs = fs::read_to_string(out.join("src/routes.rs")).unwrap();
    assert!(routes_rs.contains("pub fn api_router() -> Router"), "{routes_rs}");
    assert!(routes_rs.contains(".route(\"/health\", get("), "{routes_rs}");
    // Same path `/users/{id}` must chain `.post(...)` on a single `.route(...)` call.
    assert!(
        routes_rs.contains(".route(\"/users/{id}\", get(get_users_id).post(post_users_id))"),
        "{routes_rs}"
    );
    assert!(routes_rs.contains(".route(\"/items/{item_id}\", delete("), "{routes_rs}");
    assert!(routes_rs.contains(".route(\"/legacy/{num}\", get("), "{routes_rs}");
    assert!(routes_rs.contains(".route(\"/go/widgets/{slug}\", patch("), "{routes_rs}");
    assert!(
        routes_rs.contains(".route(\"/api/orders/{order_id}\", get("),
        "{routes_rs}"
    );

    let main_rs = fs::read_to_string(out.join("src/main.rs")).unwrap();
    assert!(main_rs.contains("pub mod routes;"), "{main_rs}");
    assert!(main_rs.contains("let app = routes::api_router();"), "{main_rs}");

    let plan_md = fs::read_to_string(out.join("PORTING_PLAN.md")).unwrap();
    assert!(plan_md.contains("## Backend Routes"), "{plan_md}");
    assert!(plan_md.contains("`/users/{id}`"), "{plan_md}");
    assert!(plan_md.contains("Express"), "{plan_md}");
    assert!(plan_md.contains("FastAPI"), "{plan_md}");
    assert!(plan_md.contains("Flask"), "{plan_md}");
    assert!(plan_md.contains("Go"), "{plan_md}");
    assert!(plan_md.contains("Next.js API"), "{plan_md}");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn axum_port_without_routes_keeps_default_root_main_rs() {
    let base = test_dir("axum_no_routes");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("helper.js"), "export function add(a, b) { return a + b; }\n").unwrap();

    let fw = frameworks::find("axum").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert!(!report.written_files.iter().any(|f| f == "src/routes.rs"));
    let main_rs = fs::read_to_string(out.join("src/main.rs")).unwrap();
    assert!(!main_rs.contains("pub mod routes;"), "{main_rs}");
    assert!(main_rs.contains("Router::new().route(\"/\", get(root))"), "{main_rs}");
    let _ = fs::remove_dir_all(&base);
}


#[test]
fn axum_port_respects_only_filter() {
    let base = test_dir("axum_only_filter");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("allowed.js"), "app.get('/allowed', h);\n").unwrap();
    fs::write(src.join("ignored.js"), "app.get('/ignored', h);\n").unwrap();

    let fw = frameworks::find("axum").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port_with_only(&opts, fw, &["allowed.js".to_string()]).unwrap();
    assert!(report.written_files.iter().any(|f| f == "src/routes.rs"));
    let routes_rs = fs::read_to_string(out.join("src/routes.rs")).unwrap();
    assert!(routes_rs.contains("/allowed"), "{routes_rs}");
    assert!(!routes_rs.contains("/ignored"), "{routes_rs}");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn tauri_port_extracts_electron_ipc_into_commands_and_plan() {
    let base = test_dir("tauri_electron_ipc");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(src.join("electron")).unwrap();
    fs::write(
        src.join("electron/main.ts"),
        "const { ipcMain } = require('electron');\n\
         ipcMain.handle('notes:save', async (_e, note) => save(note));\n\
         ipcMain.on('window:close', () => win.close());\n",
    )
    .unwrap();
    fs::write(
        src.join("preload.ts"),
        "const { ipcRenderer } = require('electron');\n\
         export const saveNote = (n: unknown) => ipcRenderer.invoke('notes:save', n);\n",
    )
    .unwrap();

    let fw = frameworks::find("tauri").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert!(
        report.written_files.iter().any(|f| f == "src/commands.rs"),
        "{:?}",
        report.written_files
    );

    let cmds_rs = fs::read_to_string(out.join("src/commands.rs")).unwrap();
    assert!(cmds_rs.contains("#[tauri::command]"), "{cmds_rs}");
    assert!(cmds_rs.contains("pub async fn notes_save("), "{cmds_rs}");
    assert!(cmds_rs.contains("pub async fn window_close("), "{cmds_rs}");
    assert!(cmds_rs.contains("tauri::generate_handler!["), "{cmds_rs}");

    let main_rs = fs::read_to_string(out.join("src/main.rs")).unwrap();
    assert!(main_rs.contains("pub mod commands;"), "{main_rs}");
    assert!(main_rs.contains(".invoke_handler(commands::invoke_handler())"), "{main_rs}");

    let plan_md = fs::read_to_string(out.join("PORTING_PLAN.md")).unwrap();
    assert!(plan_md.contains("## Tauri IPC Commands"), "{plan_md}");
    assert!(plan_md.contains("`notes:save`"), "{plan_md}");
    assert!(plan_md.contains("handle + invoke"), "{plan_md}");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn tauri_port_without_ipc_keeps_default_greet_main_rs() {
    let base = test_dir("tauri_no_ipc");
    let src = base.join("src");
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("utils.ts"), "export const double = (x: number) => x * 2;\n").unwrap();

    let fw = frameworks::find("tauri").unwrap();
    let opts = PortOptions {
        source: src,
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
        limits: SafetyLimits::default(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert!(!report.written_files.iter().any(|f| f == "src/commands.rs"));
    let main_rs = fs::read_to_string(out.join("src/main.rs")).unwrap();
    assert!(!main_rs.contains("pub mod commands;"), "{main_rs}");
    assert!(main_rs.contains("fn greet(name: &str)"), "{main_rs}");
    let _ = fs::remove_dir_all(&base);

}

#[test]
fn derive_workspace_crate_slugs_dedupes_hyphen_vs_underscore_collisions() {
    let members = vec![
        scanner::WorkspaceMember {
            rel_path: "packages/a".to_string(),
            package_name: Some("a".to_string()),
            role: scanner::MemberRole::SharedLib,
            detected_stacks: vec![],
            internal_deps: vec![],
        },
        scanner::WorkspaceMember {
            rel_path: "packages/b".to_string(),
            package_name: Some("b".to_string()),
            role: scanner::MemberRole::SharedLib,
            detected_stacks: vec![],
            internal_deps: vec![],
        },
    ];
    let cfg = crate::config::parse_config(
        "config_version = 2\n[workspace.members.\"packages/a\"]\ncrate_name = \"core-lib\"\n[workspace.members.\"packages/b\"]\ncrate_name = \"core_lib\"\n",
    )
    .unwrap();
    let slugs = super::derive_workspace_crate_slugs(&members, &cfg);
    assert_eq!(slugs.len(), 2);
    assert_ne!(
        slugs[0].to_ascii_lowercase().replace('-', "_"),
        slugs[1].to_ascii_lowercase().replace('-', "_"),
        "slugs collided after Cargo -/_ normalization: {:?}",
        slugs
    );
}

#[test]
fn custom_mappings_dry_run_discovery_zero_hit_levenshtein_and_resume_drift() {
    let base = test_dir("mappings_e2e");
    let src = base.join("src_app");
    let out = base.join("out_app");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        src.join("App.jsx"),
        r#"export default function App() {
  return <CardShell><UiButton variant="solid">Save</UiButton><UnmappedTag /></CardShell>;
}"#,
    )
    .unwrap();
    let fw = crate::frameworks::find("dioxus").unwrap();

    // 1. Dry-run without mappings discovers unrecognized PascalCase tags without writing files.
    let dry_cfg = crate::config::Config::default();
    let dry_opts = PortOptions {
        source: src.clone(),
        output: out.clone(),
        copy_assets: false,
        files_only: false,
        resume: false,
        limits: SafetyLimits {
            dry_run: true,
            ..SafetyLimits::default()
        },
        exclude: Vec::new(),
        warnings: Vec::new(),
    };
    let dry_report = run_port_with_config(&dry_opts, fw, &[], &dry_cfg, None, false).unwrap();
    assert!(!out.exists());
    assert!(
        dry_report.unmapped_components.iter().any(|u| u.tag == "CardShell"),
        "expected CardShell in dry-run unmapped_components: {:?}",
        dry_report.unmapped_components
    );

    // 2. Real port with live mapping + near-miss typo rule -> emits manifest stats & Levenshtein hint.
    let cfg_v1 = crate::config::parse_config(
        r#"
config_version = 2
[mappings.components]
UiButton = "button"
CardShll = "section"
[mappings.attributes]
"UiButton.variant" = ""
"#,
    )
    .unwrap();
    let live_opts = PortOptions {
        limits: SafetyLimits::default(),
        ..dry_opts.clone()
    };
    let live_report = run_port_with_config(&live_opts, fw, &[], &cfg_v1, None, false).unwrap();
    assert_eq!(live_report.custom_mappings_applied.components, 1);
    assert_eq!(live_report.custom_mappings_applied.attributes, 1);
    assert_eq!(live_report.custom_mappings_applied.total(), 2);
    assert!(
        live_report
            .warnings
            .iter()
            .any(|w| w.contains("unused mapping in this port run: mappings.components.CardShll")
                && w.contains("did you mean 'CardShell'?")),
        "expected Levenshtein typo hint, got: {:?}",
        live_report.warnings
    );
    let manifest_text = fs::read_to_string(out.join("PORTING_MANIFEST.json")).unwrap();
    assert!(manifest_text.contains("\"custom_mappings_applied\""));
    assert!(manifest_text.contains("\"mappings_fingerprint\""));
    assert!(manifest_text.contains("\"unmapped_components\""));

    // 3. --resume after editing [mappings.*] emits non-fatal drift warning and preserves converted module.
    let cfg_v2 = crate::config::parse_config(
        r#"
config_version = 2
[mappings.components]
UiButton = "button"
CardShell = "section"
"#,
    )
    .unwrap();
    let resume_opts = PortOptions {
        resume: true,
        ..live_opts
    };
    let resume_report = run_port_with_config(&resume_opts, fw, &[], &cfg_v2, None, false).unwrap();
    assert!(resume_report.resumed);
    assert!(
        resume_report
            .warnings
            .iter()
            .any(|w| w.contains("mappings_fingerprint")),
        "expected mappings_fingerprint drift warning on --resume: {:?}",
        resume_report.warnings
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn slint_appwindow_callback_forwarding_status_verify_and_resume_drift() {
    let base = std::env::temp_dir().join(format!(
        "rustport_slint_callbacks_{}",
        std::process::id()
    ));
    let src = base.join("src_app");
    let out = base.join("out_slint");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(src.join("src")).unwrap();
    fs::write(
        src.join("package.json"),
        r#"{"name":"slint-cb-demo","dependencies":{"react":"18.3.0"}}"#,
    )
    .unwrap();
    fs::write(
        src.join("src/Toolbar.tsx"),
        r#"export function Toolbar() {
  const [open, setOpen] = useState(false);
  const [count, setCount] = useState(0);
  return (
    <div>
      <button onClick={() => setOpen(!open)}>Toggle</button>
      <button onClick={() => setCount(7)}>Set</button>
      <button onClick={handleSave}>Save</button>
      <button onClick={handleExport}>Export</button>
    </div>
  );
}
"#,
    )
    .unwrap();

    let fw = frameworks::find("slint").unwrap();
    let opts = PortOptions {
        source: src.clone(),
        output: out.clone(),
        limits: SafetyLimits::default(),
        files_only: false,
        copy_assets: false,
        resume: false,
        exclude: Vec::new(),
        warnings: Vec::new(),
    };
    let report = run_port(&opts, fw).unwrap();
    assert!(!report.written_files.is_empty());

    let app_slint = fs::read_to_string(out.join("ui/app.slint")).unwrap();
    let main_rs = fs::read_to_string(out.join("src/main.rs")).unwrap();
    let manifest = fs::read_to_string(out.join("PORTING_MANIFEST.json")).unwrap();

    assert!(app_slint.contains("callback toolbar_"), "{app_slint}");
    assert!(app_slint.contains("=> { root.toolbar_"), "{app_slint}");
    assert_eq!(
        main_rs.matches("// TODO(rustport): slint-callback").count(),
        2,
        "expected 2 non-deterministic callback stubs in main.rs: {main_rs}"
    );
    assert!(
        manifest.contains("\"slint_callbacks_fingerprint\""),
        "manifest must persist slint_callbacks_fingerprint: {manifest}"
    );

    // Status and verify must report aligned hook_todo_count and slint_callback_todo_count == 2
    let status = read_port_status(&out, DEFAULT_STATUS_BATCH_LIMIT).unwrap();
    let verify = crate::verify::verify_port_output(&out, crate::verify::DEFAULT_VERIFY_LIMIT).unwrap();
    assert!(verify.passed, "fresh Slint port must pass verify: {verify:?}");
    assert_eq!(status.hook_todo_count, verify.hook_todo_count);
    assert_eq!(status.slint_callback_todo_count, 2);
    assert_eq!(verify.slint_callback_todo_count, 2);
    assert!(status.to_json().contains("\"slint_callback_todo_count\": 2"));
    assert!(verify.to_json().contains("\"slint_callback_todo_count\": 2"));

    // Add a second component with a new callback and run --resume without --force.
    // Existing ui/app.slint and src/main.rs must remain untouched, and a non-fatal drift warning must fire.
    fs::write(
        src.join("src/Sidebar.tsx"),
        r#"export function Sidebar() {
  return <button onClick={handleArchive}>Archive</button>;
}
"#,
    )
    .unwrap();
    let resume_opts = PortOptions {
        resume: true,
        ..opts
    };
    let resume_report = run_port(&resume_opts, fw).unwrap();
    assert!(resume_report.resumed);
    assert_eq!(
        fs::read_to_string(out.join("ui/app.slint")).unwrap(),
        app_slint,
        "existing ui/app.slint must remain untouched on --resume without --force"
    );
    assert_eq!(
        fs::read_to_string(out.join("src/main.rs")).unwrap(),
        main_rs,
        "existing src/main.rs must remain untouched on --resume without --force"
    );
    assert!(
        resume_report
            .warnings
            .iter()
            .any(|w| w.contains("slint_callbacks_fingerprint") && w.contains("--force")),
        "expected slint_callbacks_fingerprint drift warning on --resume: {:?}",
        resume_report.warnings
    );

    // 4. --resume --force with a newly added 0-callback component overwrites entrypoints
    //    and must clear the stale slint_callbacks_fingerprint in PORTING_MANIFEST.json.
    fs::write(
        src.join("src/Banner.tsx"),
        "export function Banner() { return <div><p>Static</p></div>; }\n",
    )
    .unwrap();
    let force_opts = PortOptions {
        limits: SafetyLimits {
            allow_overwrite: true,
            ..resume_opts.limits
        },
        ..resume_opts
    };
    let force_report = run_port(&force_opts, fw).unwrap();
    assert!(!force_report.dry_run);
    let manifest_after_force = fs::read_to_string(out.join("PORTING_MANIFEST.json")).unwrap();
    assert!(
        !manifest_after_force.contains("\"slint_callbacks_fingerprint\""),
        "forced overwrite with 0-callback batch must not preserve stale slint_callbacks_fingerprint:\n{manifest_after_force}"
    );

    let _ = fs::remove_dir_all(&base);
}
