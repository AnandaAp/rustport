//! CLI instrumentation tests: flags, exit codes, JSON schema, stdin, and security guardrails.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_rustport")
}

fn temp_root(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("rustport-cli-inst")
        .join(format!("{label}_{}_{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(args: &[&str]) -> Output {
    Command::new(bin()).args(args).output().expect("failed to execute rustport")
}

#[test]
fn version_and_help_flags_exit_zero() {
    let ver = run(&["--version"]);
    assert_eq!(ver.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&ver.stdout).contains(env!("CARGO_PKG_VERSION")));

    for args in [
        &["--help"][..],
        &["frameworks", "--help"][..],
        &["scan", "--help"][..],
        &["convert-html", "--help"][..],
        &["convert-jsx", "--help"][..],
        &["port", "--help"][..],
        &["completions", "--help"][..],
        &["setup", "--help"][..],
        &["doctor", "--help"][..],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(0), "help failed for {args:?}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("USAGE:"));
        assert!(stdout.contains("convert-jsx"));
    }
}

#[test]
fn invalid_usage_and_limits_exit_two() {
    for args in [
        &["unknown-cmd"][..],
        &["scan"][..],
        &["scan", "--source", ".", "--max-files", "abc"][..],
        &["scan", "--source", ".", "--max-bytes", "-1"][..],
        &["port", "--source", "."][..],
        &["convert-html", "--target", "invalid"][..],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "expected exit 2 for {args:?}");
    }
}

#[test]
fn json_outputs_include_schema_version() {
    let base = temp_root("schema");
    let src = base.join("app");
    let out = base.join("ported");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body><h1>Ok</h1></body></html>").unwrap();

    let scan = run(&["scan", "--source", src.to_str().unwrap(), "--json"]);
    assert_eq!(scan.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&scan.stdout).contains("\"schema_version\": 1"));

    let port = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--json",
    ]);
    assert_eq!(port.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&port.stdout).contains("\"schema_version\": 1"));
    let manifest = fs::read_to_string(out.join("PORTING_MANIFEST.json")).unwrap();
    assert!(manifest.contains("\"schema_version\": 1"));

    let _ = fs::remove_dir_all(&base);
}

fn json_keys(value: &rustport::json::Value) -> Vec<String> {
    match value {
        rustport::json::Value::Object(pairs) => {
            pairs.iter().map(|(k, _)| k.clone()).collect()
        }
        other => panic!("expected JSON object, got {other:?}"),
    }
}

fn parse_stdout_json(out: &Output) -> rustport::json::Value {
    assert_eq!(out.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&out.stderr));
    rustport::json::parse(&String::from_utf8_lossy(&out.stdout)).expect("valid JSON stdout")
}

/// Snapshot-style schema guard (docs/JSON_SCHEMA.md): exact top-level key
/// sets, in order, for scan/port/doctor/frameworks JSON on a fixture.
/// Adding, removing, or reordering a field must update the doc and this
/// test in the same change.
#[test]
fn json_schema_key_sets_are_stable() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vite-react-ts");
    let fixture = fixture.to_str().unwrap();

    let scan = parse_stdout_json(&run(&["scan", "--source", fixture, "--json"]));
    assert_eq!(
        json_keys(&scan),
        [
            "schema_version", "root", "project_name", "detected_stacks",
            "recommended_frameworks", "total_files", "total_bytes",
            "skipped_symlinks", "skipped_dirs", "truncated", "by_extension",
            "html_files", "jsx_files", "sfc_files", "css_files", "asset_files",
            "code_files_count", "other_files", "excluded_files", "warnings",
        ]
    );
    assert_eq!(scan.get("schema_version"), Some(&rustport::json::Value::Number(1.0)));

    let base = temp_root("schema_keys");
    let out_dir = base.join("ported");
    let port = parse_stdout_json(&run(&[
        "port",
        "--source",
        fixture,
        "--output",
        out_dir.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--dry-run",
        "--json",
    ]));
    assert_eq!(
        json_keys(&port),
        [
            "schema_version", "dry_run", "files_only", "framework", "output_dir",
            "detected_stacks", "converted_html_count", "converted_jsx_count",
            "converted_sfc_count", "copied_assets_count", "truncated", "resumed",
            "already_done", "retried", "newly_converted", "written_files",
            "skipped_files", "skipped_with_reason", "excluded_files",
            "warnings", "assets", "unmapped_components",
        ]
    );
    assert_eq!(port.get("schema_version"), Some(&rustport::json::Value::Number(1.0)));
    assert_eq!(port.get("dry_run"), Some(&rustport::json::Value::Bool(true)));
    assert!(!out_dir.exists(), "dry-run must not write");
    let _ = fs::remove_dir_all(&base);

    let doctor = parse_stdout_json(&run(&["doctor", "--json"]));
    assert_eq!(
        json_keys(&doctor),
        ["schema_version", "version", "frameworks", "ok", "checks"]
    );
    if let Some(rustport::json::Value::Array(checks)) = doctor.get("checks") {
        assert!(!checks.is_empty());
        assert_eq!(json_keys(&checks[0]), ["name", "passed", "detail"]);
    } else {
        panic!("doctor checks array missing");
    }

    let frameworks = parse_stdout_json(&run(&["frameworks", "--json"]));
    assert_eq!(json_keys(&frameworks), ["schema_version", "frameworks"]);
    if let Some(rustport::json::Value::Array(items)) = frameworks.get("frameworks") {
        assert_eq!(items.len(), 8);
        assert_eq!(
            json_keys(&items[0]),
            [
                "id", "name", "category", "targets", "description", "pros", "cons",
                "best_for", "maturity", "auto_html_convert",
            ]
        );
    } else {
        panic!("frameworks array missing");
    }

    let setup = parse_stdout_json(&run(&["setup", "--agent", "all", "--mcp", "--dry-run", "--json"]));
    assert_eq!(
        json_keys(&setup),
        [
            "schema_version", "tool", "command", "scope", "config_dir", "marker_path",
            "dry_run", "mcp", "plugin", "install_mode", "items",
        ]
    );
    assert_eq!(setup.get("schema_version"), Some(&rustport::json::Value::Number(1.0)));
    assert_eq!(setup.get("scope"), Some(&rustport::json::Value::String("project".into())));
    assert_eq!(setup.get("dry_run"), Some(&rustport::json::Value::Bool(true)));
    assert_eq!(setup.get("mcp"), Some(&rustport::json::Value::Bool(true)));
    assert_eq!(setup.get("plugin"), Some(&rustport::json::Value::Bool(false)));
    if let Some(rustport::json::Value::Array(items)) = setup.get("items") {
        assert_eq!(items.len(), 8);
        assert_eq!(
            json_keys(&items[0]),
            ["agent", "label", "kind", "detected", "snippet_path", "target_hint", "action", "snippet"]
        );
    } else {
        panic!("setup items array missing");
    }

    let vbase = temp_root("schema_keys_verify");
    let vout = vbase.join("out");
    let vport = run(&[
        "port",
        "--source",
        fixture,
        "--output",
        vout.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--json",
    ]);
    assert_eq!(vport.status.code(), Some(0));
    let verify = parse_stdout_json(&run(&[
        "verify",
        "--output",
        vout.to_str().unwrap(),
        "--json",
    ]));
    assert_eq!(
        json_keys(&verify),
        [
            "schema_version", "tool", "command", "output_dir", "framework", "passed",
            "truncated", "expected_modules_count", "missing_modules_count",
            "missing_assets_count", "orphaned_modules_count", "manifest_drift_count",
            "symlink_violations_count", "placeholder_total", "hook_todo_count",
            "lowering_loss_count", "missing_modules",
            "missing_assets", "orphaned_modules", "manifest_drift", "symlink_violations",
            "placeholders",
        ]
    );
    assert_eq!(verify.get("schema_version"), Some(&rustport::json::Value::Number(1.0)));
    assert_eq!(verify.get("command"), Some(&rustport::json::Value::String("verify".into())));
    let _ = fs::remove_dir_all(&vbase);

    let setup_list = parse_stdout_json(&run(&["setup", "--list", "--json"]));
    assert_eq!(
        json_keys(&setup_list),
        ["schema_version", "tool", "command", "scope", "agents"]
    );
    if let Some(rustport::json::Value::Array(agents)) = setup_list.get("agents") {
        assert_eq!(agents.len(), 8);
        assert_eq!(
            json_keys(&agents[0]),
            [
                "agent",
                "label",
                "detected",
                "plugin_installed",
                "mcp_installed",
                "mcp_snippet",
                "skill_dir",
                "target_hint",
            ]
        );
    } else {
        panic!("setup --list --json missing agents array");
    }
}

#[test]
fn convert_html_reads_from_stdin_and_sanitizes_component() {
    let mut child = Command::new(bin())
        .args(["convert-html", "--target", "dioxus", "--component", "Evil() { panic!(); }"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"<div>{user_input}</div>")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("pub fn Evilpanic() -> Element"));
    assert!(s.contains("\"{{user_input}}\""));
}

#[cfg(unix)]
#[test]
fn rejects_symlink_source_and_symlink_output_roots() {
    let base = temp_root("symlinks");
    let real_src = base.join("real_src");
    let sym_src = base.join("sym_src");
    let real_out = base.join("real_out");
    let sym_out = base.join("sym_out");
    fs::create_dir_all(&real_src).unwrap();
    fs::create_dir_all(&real_out).unwrap();
    fs::write(real_src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
    std::os::unix::fs::symlink(&real_src, &sym_src).unwrap();
    std::os::unix::fs::symlink(&real_out, &sym_out).unwrap();

    let scan_sym = run(&["scan", "--source", sym_src.to_str().unwrap()]);
    assert_eq!(scan_sym.status.code(), Some(2));

    let port_sym = run(&[
        "port",
        "--source",
        real_src.to_str().unwrap(),
        "--output",
        sym_out.to_str().unwrap(),
        "--framework",
        "dioxus",
    ]);
    assert_eq!(port_sym.status.code(), Some(2));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn escapes_malicious_project_directory_name_in_generated_main() {
    let base = temp_root("title_inject");
    #[cfg(unix)]
    let (dir_name, expected) = ("bad\" {secret}", "bad\\\" {{secret}}");
    #[cfg(windows)]
    let (dir_name, expected) = ("bad {secret}", "bad {{secret}}");
    let src = base.join(dir_name);
    let out = base.join("out");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();

    let port = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
        "--framework",
        "dioxus",
    ]);
    assert_eq!(port.status.code(), Some(0));
    let main_rs = fs::read_to_string(out.join("src/main.rs")).unwrap();
    assert!(main_rs.contains(expected));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn frameworks_rejects_unknown_flag_and_convert_html_missing_values_exit_two() {
    for args in [
        &["frameworks", "--bogus"][..],
        &["convert-html", "--target", "dioxus", "--input"][..],
        &["convert-html", "--target"][..],
        &["convert-html", "--target", "dioxus", "--component"][..],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "expected exit 2 for {args:?}");
    }
}

#[test]
fn distinguishes_runtime_io_exit_one_from_safety_exit_two() {
    let base = temp_root("exit_codes");
    let src = base.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body><h1>Hi</h1></body></html>").unwrap();

    // Runtime/IO error: convert-html input file does not exist -> exit 1 on
    // every OS. (Port path problems are safety blocks, exit 2, on Windows.)
    let missing = base.join("missing.html");
    let io_fail = run(&[
        "convert-html",
        "--target",
        "dioxus",
        "--input",
        missing.to_str().unwrap(),
    ]);
    assert_eq!(
        io_fail.status.code(),
        Some(1),
        "expected exit 1 for IO error, stderr={}",
        String::from_utf8_lossy(&io_fail.stderr)
    );

    // Safety block: output overlaps source -> exit 2.
    let safety_fail = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        src.to_str().unwrap(),
        "--framework",
        "dioxus",
    ]);
    assert_eq!(safety_fail.status.code(), Some(2));

    let _ = fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn rejects_symlinked_parent_bypass_and_allows_real_nested_output() {
    let base = temp_root("sym_parent_cli");
    let src = base.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body><h1>Hi</h1></body></html>").unwrap();

    let link_to_src = base.join("link-to-src");
    std::os::unix::fs::symlink(&src, &link_to_src).unwrap();
    let evil_out = link_to_src.join("evil-out");
    let bypass = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        evil_out.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--json",
    ]);
    assert_eq!(bypass.status.code(), Some(2));
    assert!(!src.join("evil-out").exists(), "must not write inside source via symlink parent");

    let link_to_etc = base.join("link-to-etc");
    std::os::unix::fs::symlink("/etc", &link_to_etc).unwrap();
    let sys_bypass = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        link_to_etc.join("evil-out").to_str().unwrap(),
        "--framework",
        "dioxus",
    ]);
    assert_eq!(sys_bypass.status.code(), Some(2));

    let real_nested = base.join("real").join("nested").join("out");
    let ok = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        real_nested.to_str().unwrap(),
        "--framework",
        "dioxus",
    ]);
    assert_eq!(ok.status.code(), Some(0));
    assert!(real_nested.join("Cargo.toml").is_file());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn convert_jsx_reads_stdin_and_missing_values_exit_two() {
    let mut child = Command::new(bin())
        .args(["convert-jsx", "--target", "dioxus", "--component", "Card"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"export const Card = () => <div className=\"card\">{title}</div>;")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("class: \"card\""), "{s}");
    assert!(s.contains("\"{title}\""), "{s}");

    for args in [
        &["convert-jsx", "--target", "dioxus", "--input"][..],
        &["convert-jsx", "--target"][..],
        &["convert-jsx", "--bogus"][..],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "expected exit 2 for {args:?}");
    }
}

#[test]
fn convert_input_over_size_limit_exits_two() {
    let base = temp_root("oversize");
    let input = base.join("big.html");
    // One byte over the 8 MiB convert input cap.
    fs::write(&input, vec![b'x'; 8 * 1024 * 1024 + 1]).unwrap();
    for cmd in ["convert-html", "convert-jsx"] {
        let out = run(&[cmd, "--input", input.to_str().unwrap(), "--target", "dioxus"]);
        assert_eq!(out.status.code(), Some(2), "{cmd} oversize must exit 2");
        assert!(String::from_utf8_lossy(&out.stderr).contains("convert limit"));
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn doctor_json_and_completions_scripts() {
    let doc = run(&["doctor", "--json"]);
    assert_eq!(
        doc.status.code(),
        Some(0),
        "doctor failed: {}",
        String::from_utf8_lossy(&doc.stdout)
    );
    let doc_json = String::from_utf8_lossy(&doc.stdout);
    assert!(doc_json.contains("\"ok\": true"), "{doc_json}");
    assert!(doc_json.contains("\"frameworks\": 8"), "{doc_json}");

    for shell in ["bash", "zsh", "fish", "powershell"] {
        let out = run(&["completions", shell]);
        assert_eq!(out.status.code(), Some(0), "completions {shell}");
        let script = String::from_utf8_lossy(&out.stdout);
        assert!(script.contains("convert-jsx"), "{shell}: {script}");
        assert!(script.contains("doctor"), "{shell}: {script}");
        assert!(script.contains("files-only"), "{shell}: {script}");
    }
    for args in [
        &["completions"][..],
        &["completions", "tcsh"][..],
        &["doctor", "--bogus"][..],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "expected exit 2 for {args:?}");
    }
}

#[test]
fn mcp_stdio_initialize_tools_and_malformed_line() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/vite-react-ts");
    let mut child = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2024-11-05","capabilities":{{}},"clientInfo":{{"name":"test","version":"0"}}}}}}"#
        )
        .unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#).unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list"}}"#).unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"scan","arguments":{{"source":{}}}}}}}"#,
            rustport::json::escape(&fixture.display().to_string())
        )
        .unwrap();
        writeln!(stdin, "this is not json").unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":4,"method":"ping"}}"#).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    // initialize, tools/list, scan, parse error, ping (notification silent).
    assert_eq!(lines.len(), 5, "{stdout}");
    let init = rustport::json::parse(lines[0]).unwrap();
    assert_eq!(
        init.get("result")
            .unwrap()
            .get("serverInfo")
            .unwrap()
            .get("name")
            .unwrap()
            .as_str(),
        Some("rustport")
    );
    assert!(lines[1].contains("\"scan\"") && lines[1].contains("\"port\""), "{}", lines[1]);
    let scan = rustport::json::parse(lines[2]).unwrap();
    let structured = scan
        .get("result")
        .unwrap()
        .get("structuredContent")
        .expect("structuredContent present");
    assert!(
        structured
            .get("detected_stacks")
            .unwrap()
            .to_json()
            .contains("React"),
        "{structured:?}"
    );
    assert_eq!(
        structured.get("schema_version"),
        Some(&rustport::json::Value::Number(1.0)),
        "{structured:?}"
    );
    assert!(lines[3].contains("-32700"), "{}", lines[3]);
    assert!(lines[4].contains("\"id\":4"), "{}", lines[4]);
}

#[test]
fn config_file_precedence_warnings_and_no_config() {
    let base = temp_root("config");
    let src = base.join("app");
    let out = base.join("ported");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html><body>Hi</body></html>").unwrap();
    fs::write(src.join("style.css"), "body{}").unwrap();
    fs::write(src.join("debug.log"), "x").unwrap();
    fs::write(
        src.join("rustport.toml"),
        "framework = \"leptos\"\ncopy_assets = true\nmax_files = 50\nexclude = [\"*.log\"]\nbogus_key = 1\n",
    )
    .unwrap();

    // Config supplies framework + copy_assets + exclude; unknown key warns.
    let port = run(&[
        "port", "--source", src.to_str().unwrap(),
        "--output", out.to_str().unwrap(), "--dry-run", "--json",
    ]);
    let json = parse_stdout_json(&port);
    assert_eq!(json.get("framework").and_then(|v| v.as_str()), Some("leptos"));
    assert_eq!(json.get("copied_assets_count"), Some(&rustport::json::Value::Number(1.0)));
    let stdout = String::from_utf8_lossy(&port.stdout);
    assert!(stdout.contains("bogus_key"), "{stdout}");
    assert!(stdout.contains("debug.log"), "{stdout}");

    // CLI framework overrides config.
    let port2 = run(&[
        "port", "--source", src.to_str().unwrap(),
        "--output", out.to_str().unwrap(),
        "--framework", "dioxus", "--no-copy-assets", "--dry-run", "--json",
    ]);
    let json2 = parse_stdout_json(&port2);
    assert_eq!(json2.get("framework").and_then(|v| v.as_str()), Some("dioxus"));
    assert_eq!(json2.get("copied_assets_count"), Some(&rustport::json::Value::Number(0.0)));

    // --no-config ignores the file entirely (framework required again
    // in non-interactive mode, so this exits 2).
    let port3 = run(&[
        "port", "--source", src.to_str().unwrap(),
        "--output", out.to_str().unwrap(), "--no-config", "--dry-run", "--json",
    ]);
    assert_eq!(port3.status.code(), Some(2));

    // Scan honors exclude + warnings; --no-config does not.
    let scan = run(&["scan", "--source", src.to_str().unwrap(), "--json"]);
    let scan_json = parse_stdout_json(&scan);
    assert!(format!("{:?}", scan_json.get("excluded_files")).contains("debug.log"));
    let scan2 = run(&["scan", "--source", src.to_str().unwrap(), "--no-config", "--json"]);
    let scan2_json = parse_stdout_json(&scan2);
    assert_eq!(
        scan2_json.get("excluded_files"),
        Some(&rustport::json::Value::Array(vec![]))
    );
    // CLI --max-files overrides config max_files.
    let scan3 = run(&[
        "scan", "--source", src.to_str().unwrap(),
        "--max-files", "1", "--json",
    ]);
    let scan3_json = parse_stdout_json(&scan3);
    assert_eq!(scan3_json.get("truncated"), Some(&rustport::json::Value::Bool(true)));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn malformed_config_exits_two() {
    let base = temp_root("bad_config");
    let src = base.join("app");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("index.html"), "<html></html>").unwrap();
    for bad in [
        "framework = leptos\n",
        "exclude = [\"../outside\"]\n",
        "max_files = 0\n",
    ] {
        fs::write(src.join("rustport.toml"), bad).unwrap();
        let scan = run(&["scan", "--source", src.to_str().unwrap(), "--json"]);
        assert_eq!(scan.status.code(), Some(2), "{bad}");
        assert!(String::from_utf8_lossy(&scan.stderr).contains("config error"));
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v020_cli_and_mcp_security_and_props_end_to_end() {
    // 1. CLI convert-jsx: TS props + dynamic attrs + security guardrails
    let jsx_input = concat!(
        "interface Props { title: string; $active: boolean; url: string }\n",
        "export function Banner({ title, $active, url }: Props) {\n",
        "  return (\n",
        "    <div dangerouslySetInnerHTML={{ __html: title }}>\n",
        "      <a href={url} className={`banner ${title}`}>{title}</a>\n",
        "      <a href=\"javascript:alert(1)\">bad</a>\n",
        "      <input type=\"checkbox\" checked={$active} />\n",
        "    </div>\n",
        "  );\n",
        "}\n"
    );
    let mut child = Command::new(bin())
        .args(["convert-jsx", "--target", "yew", "--component", "Banner"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(jsx_input.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let yew = String::from_utf8_lossy(&out.stdout);
    assert!(yew.contains("pub title: String"), "{yew}");
    assert!(yew.contains("pub active: bool"), "{yew}");
    assert!(yew.contains("let active = props.active;"), "{yew}");
    assert!(yew.contains("href={url.clone()}"), "{yew}");
    assert!(yew.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{yew}");
    assert!(yew.contains("SECURITY: raw HTML sink (dangerouslySetInnerHTML)"), "{yew}");
    assert!(!yew.contains("alert(1)"), "{yew}");

    // 2. CLI convert-sfc (Svelte): {@html} sink + dangerous URL blocked
    let mut sfc_child = Command::new(bin())
        .args(["convert-sfc", "--format", "svelte", "--target", "dioxus", "--component", "SvelteBox"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    sfc_child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"<div>{@html raw}<a href=\"javascript:alert(1)\">x</a></div>")
        .unwrap();
    let sfc_out = sfc_child.wait_with_output().unwrap();
    assert_eq!(sfc_out.status.code(), Some(0));
    let sfc_str = String::from_utf8_lossy(&sfc_out.stdout);
    assert!(sfc_str.contains("SECURITY: raw HTML sink ({@html})"), "{sfc_str}");
    assert!(sfc_str.contains("SECURITY: blocked dangerous URL scheme (javascript:)"), "{sfc_str}");
    assert!(!sfc_str.contains("alert(1)"), "{sfc_str}");

    // 3. MCP convert_html: sentinel spoofing + dangerous URL neutralized over JSON-RPC
    let hostile_html = "<a href=\"\u{2}valexpr\u{2}panic!()\">spoof</a><a href=\"vbscript:msgbox(1)\">vbs</a>";
    let mut mcp = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = mcp.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"convert_html","arguments":{{"input":{},"framework":"leptos","component":"SafeLink"}}}}}}"#,
            rustport::json::escape(hostile_html)
        )
        .unwrap();
    }
    let mcp_out = mcp.wait_with_output().unwrap();
    assert_eq!(mcp_out.status.code(), Some(0));
    let mcp_stdout = String::from_utf8_lossy(&mcp_out.stdout);
    assert!(mcp_stdout.contains("SECURITY: blocked dangerous URL scheme (vbscript:)"), "{mcp_stdout}");
    assert!(!mcp_stdout.contains("panic!().clone()"), "{mcp_stdout}");
    assert!(!mcp_stdout.contains("msgbox(1)"), "{mcp_stdout}");
}


#[test]
fn v021_cli_and_mcp_sfc_tailwind_and_routing_end_to_end() {
    // 1. CLI convert-sfc (Vue <script setup> + forged data-rp-if neutralization)
    let mut vue_child = Command::new(bin())
        .args(["convert-sfc", "--format", "vue", "--target", "dioxus", "--component", "CounterCard"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    vue_child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(
            br#"<script setup lang="ts">
import { ref, computed } from 'vue';
const count = ref(0);
const doubled = computed(() => count.value * 2);
</script>
<template>
  <section data-rp-if="evil()">
    <p v-if="count > 0">{{ doubled }}</p>
    <button @click="inc">Add</button>
  </section>
</template>"#,
        )
        .unwrap();
    let vue_out = vue_child.wait_with_output().unwrap();
    assert_eq!(vue_out.status.code(), Some(0));
    let vue_str = String::from_utf8_lossy(&vue_out.stdout);
    assert!(vue_str.contains("use_signal"), "{vue_str}");
    assert!(vue_str.contains("use_memo"), "{vue_str}");
    assert!(vue_str.contains("onclick:"), "{vue_str}");
    assert!(!vue_str.contains("if evil()"), "forged data-rp-if leaked:\n{vue_str}");

    // 2. CLI port on a SvelteKit + Tailwind v4 project -> routes.rs + index.html + PORTING_PLAN.md
    let base = temp_root("v021_cli_e2e");
    let src = base.join("sk_app");
    let out = base.join("out_leptos");
    fs::create_dir_all(src.join("src/routes/blog/[slug]")).unwrap();
    fs::write(
        src.join("package.json"),
        r#"{"name":"sk-cli","dependencies":{"@sveltejs/kit":"^2.0.0","svelte":"^5.0.0","tailwindcss":"^4.0.0"}}"#,
    )
    .unwrap();
    fs::write(src.join("src/app.css"), "@import \"tailwindcss\";\n.post { color: #111; }\n").unwrap();
    fs::write(
        src.join("src/routes/+page.svelte"),
        "<script>let n = $state(1);</script><main class=\"post\"><h1>{n}</h1></main>\n",
    )
    .unwrap();
    fs::write(
        src.join("src/routes/blog/[slug]/+page.svelte"),
        "<article class=\"post\"><h2>Post</h2></article>\n",
    )
    .unwrap();

    let port_out = Command::new(bin())
        .args([
            "port",
            "--source",
            src.to_str().unwrap(),
            "--framework",
            "leptos",
            "--output",
            out.to_str().unwrap(),
            "--copy-assets",
        ])
        .output()
        .unwrap();
    assert_eq!(
        port_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&port_out.stderr)
    );
    let routes_rs = fs::read_to_string(out.join("src/routes.rs")).unwrap();
    let idx_html = fs::read_to_string(out.join("index.html")).unwrap();
    let plan_md = fs::read_to_string(out.join("PORTING_PLAN.md")).unwrap();
    assert!(routes_rs.contains("pub fn AppRouter()"), "{routes_rs}");
    assert!(routes_rs.contains("/blog/:slug"), "{routes_rs}");
    assert!(idx_html.contains("data-trunk rel=\"css\""), "{idx_html}");
    assert!(plan_md.contains("## Routes"), "{plan_md}");
    assert!(plan_md.contains("[Tailwind entry]"), "{plan_md}");

    // 3. MCP convert_sfc over JSON-RPC stdio
    let svelte_src = "<script>let items = $state(['a']);</script><ul>{#each items as item}<li>{item}</li>{/each}</ul>";
    let mut mcp = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = mcp.stdin.as_mut().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"convert_sfc","arguments":{{"input":{},"kind":"svelte","framework":"yew","component":"ItemList"}}}}}}"#,
            rustport::json::escape(svelte_src)
        )
        .unwrap();
    }
    let mcp_out = mcp.wait_with_output().unwrap();
    assert_eq!(mcp_out.status.code(), Some(0));
    let mcp_stdout = String::from_utf8_lossy(&mcp_out.stdout);
    assert!(mcp_stdout.contains("use_state"), "{mcp_stdout}");
    assert!(mcp_stdout.contains("items.iter()"), "{mcp_stdout}");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v022_status_cli_json_and_mcp_end_to_end() {
    use rustport::json::Value;

    let dir = temp_root("v022_status_e2e");
    let src = dir.join("src_app");
    let out = dir.join("out_app");
    fs::create_dir_all(src.join("src")).unwrap();
    fs::write(
        src.join("package.json"),
        r#"{"dependencies":{"svelte":"5.0.0","@sveltejs/kit":"2.0.0"}}"#,
    )
    .unwrap();
    fs::write(src.join("src/App.svelte"), "<script>let n = $state(0);</script><p>{n}</p>").unwrap();
    fs::write(src.join("src/api.ts"), "export const fetchData = () => 1;").unwrap();
    fs::write(src.join("src/store.ts"), "export const store = {};").unwrap();

    // Port first so PORTING_STATE.json exists.
    let port_out = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
        "--framework",
        "leptos",
        "--json",
    ]);
    assert_eq!(port_out.status.code(), Some(0));

    // Human `status`
    let human = run(&["status", "--output", out.to_str().unwrap(), "--limit", "1"]);
    assert_eq!(human.status.code(), Some(0));
    let htxt = String::from_utf8(human.stdout).unwrap();
    assert!(htxt.contains("target: leptos"));
    assert!(htxt.contains("next batch to port (1 shown)"));

    // JSON `status --json`
    let js = run(&[
        "status",
        "--output",
        out.to_str().unwrap(),
        "--limit",
        "1",
        "--json",
    ]);
    assert_eq!(js.status.code(), Some(0));
    let v = parse_stdout_json(&js);
    assert!(matches!(v.get("schema_version"), Some(Value::Number(n)) if *n == 1.0));
    assert_eq!(v.get("framework").and_then(|s| s.as_str()), Some("leptos"));
    assert!(matches!(
        v.get("counts").and_then(|c| c.get("converted")),
        Some(Value::Number(n)) if *n == 1.0
    ));
    assert!(matches!(
        v.get("counts").and_then(|c| c.get("pending")),
        Some(Value::Number(n)) if *n == 3.0
    ));
    assert!(matches!(v.get("next_batch"), Some(Value::Array(a)) if a.len() == 1));

    // Usage / safety errors exit 2
    let no_out = run(&["status"]);
    assert_eq!(no_out.status.code(), Some(2));
    let bad_lim = run(&["status", "--output", out.to_str().unwrap(), "--limit", "0"]);
    assert_eq!(bad_lim.status.code(), Some(2));
    let missing_state_dir = dir.join("no_state");
    fs::create_dir_all(&missing_state_dir).unwrap();
    let missing_state = run(&["status", "--output", missing_state_dir.to_str().unwrap()]);
    assert_eq!(missing_state.status.code(), Some(2));

    // MCP stdio `status` tool call
    let out_slash = out.to_string_lossy().replace('\\', "/");
    let mcp_input = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"status\",\"arguments\":{{\"output\":\"{out_slash}\",\"limit\":2}}}}}}\n"
    );
    let mut child = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(mcp_input.as_bytes())
        .unwrap();
    let mcp_out = child.wait_with_output().unwrap();
    assert_eq!(mcp_out.status.code(), Some(0));
    let mcp_stdout = String::from_utf8(mcp_out.stdout).unwrap();
    let mv = rustport::json::parse(mcp_stdout.trim()).expect("valid MCP JSON-RPC");
    let sc = mv
        .get("result")
        .and_then(|r| r.get("structuredContent"))
        .expect("status structuredContent");
    assert!(matches!(sc.get("schema_version"), Some(Value::Number(n)) if *n == 1.0));
    assert!(matches!(sc.get("next_batch"), Some(Value::Array(a)) if a.len() == 2));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v022_update_cli_json_and_mcp_end_to_end() {
    use rustport::json::Value;

    // Offline metadata mode
    let offline = run(&["update", "--json"]);
    assert_eq!(offline.status.code(), Some(0));
    let ov = parse_stdout_json(&offline);
    assert!(matches!(ov.get("schema_version"), Some(Value::Number(n)) if *n == 1.0));
    assert_eq!(ov.get("status").and_then(|s| s.as_str()), Some("check_required"));

    // Slash alias `/update` + `--latest` comparison
    let newer = run(&["/update", "--latest", "v9.9.9", "--json"]);
    assert_eq!(newer.status.code(), Some(0));
    let nv = parse_stdout_json(&newer);
    assert_eq!(nv.get("status").and_then(|s| s.as_str()), Some("update_available"));
    assert_eq!(nv.get("update_available").and_then(|b| b.as_bool()), Some(true));

    // Piped GitHub release JSON via `--release-json -`
    let mut child = Command::new(bin())
        .args(["update", "--release-json", "-", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(br#"{"tag_name":"v9.9.9"}"#)
        .unwrap();
    let piped = child.wait_with_output().unwrap();
    assert_eq!(piped.status.code(), Some(0));
    let pv = parse_stdout_json(&piped);
    assert_eq!(pv.get("latest_version").and_then(|s| s.as_str()), Some("9.9.9"));
    assert_eq!(pv.get("status").and_then(|s| s.as_str()), Some("update_available"));

    // Conflicting flags exit 2
    let conflict = run(&["update", "--latest", "1.0.0", "--release-json", "-"]);
    assert_eq!(conflict.status.code(), Some(2));

    // Invalid SemVer exits 2
    let bad = run(&["update", "--latest", "not-a-version"]);
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn v022_selective_port_only_file_and_update_hardening_e2e() {
    use rustport::json::Value;

    // Duplicate --latest flag on `update` exits 2
    let dup = run(&["update", "--latest", "0.2.2", "--latest", "0.2.3"]);
    assert_eq!(dup.status.code(), Some(2));

    let dir = temp_root("v022_only_e2e");
    let src = dir.join("src_app");
    let out = dir.join("out_app");
    fs::create_dir_all(src.join("src/pages")).unwrap();
    fs::create_dir_all(src.join("src/components")).unwrap();
    fs::write(
        src.join("package.json"),
        r#"{"dependencies":{"react":"18.0.0"}}"#,
    )
    .unwrap();
    fs::write(src.join("src/pages/Home.tsx"), "export default function Home() { return <p>Home</p>; }").unwrap();
    fs::write(src.join("src/components/Nav.tsx"), "export default function Nav() { return <nav>Nav</nav>; }").unwrap();

    // CLI --only converts only matching page
    let p1 = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--only",
        "src/pages/*.tsx",
        "--json",
    ]);
    assert_eq!(p1.status.code(), Some(0));
    let v1 = parse_stdout_json(&p1);
    assert!(matches!(v1.get("converted_jsx_count"), Some(Value::Number(n)) if *n == 1.0));

    // Hostile --only traversal exits 2
    let bad = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--only",
        "../secret.tsx",
        "--dry-run",
    ]);
    assert_eq!(bad.status.code(), Some(2));

    // MCP `port` with `file` and `resume: true`, dry-run preview
    let src_s = src.to_string_lossy().replace('\\', "/");
    let out_s = out.to_string_lossy().replace('\\', "/");
    let mcp_input = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"port\",\"arguments\":{{\"source\":\"{src_s}\",\"output\":\"{out_s}\",\"framework\":\"dioxus\",\"resume\":true,\"file\":\"src/components/Nav.tsx\",\"dry_run\":true}}}}}}\n"
    );
    let mut child = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(mcp_input.as_bytes())
        .unwrap();
    let mcp_out = child.wait_with_output().unwrap();
    assert_eq!(mcp_out.status.code(), Some(0));
    let mv = rustport::json::parse(String::from_utf8(mcp_out.stdout).unwrap().trim()).unwrap();
    let sc = mv.get("result").and_then(|r| r.get("structuredContent")).unwrap();
    assert!(matches!(sc.get("already_done"), Some(Value::Number(n)) if *n == 1.0));
    assert!(matches!(sc.get("newly_converted"), Some(Value::Number(n)) if *n == 1.0));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v022_mcp_prompts_list_and_get_end_to_end() {
    let input = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"prompts/list\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"prompts/get\",\"params\":{\"name\":\"port-project\",\"arguments\":{\"source\":\"./src\",\"output\":\"./out\",\"framework\":\"dioxus\"}}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"prompts/get\",\"params\":{\"name\":\"continue-port\",\"arguments\":{\"source\":\"./src\",\"output\":\"./out\",\"limit\":\"3\"}}}\n"
    );
    let mut child = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let lines: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(lines.len(), 3);
    assert!(lines[0].contains("\"port-project\"") && lines[0].contains("\"continue-port\""));
    assert!(lines[1].contains("dry_run: true") && lines[1].contains("dioxus"));
    assert!(lines[2].contains("resume: true") && lines[2].contains("limit") && lines[2].contains("3"));
}

#[test]
fn v022_adaptive_ui_tree_hints_and_no_color_e2e() {
    let dir = temp_root("adaptive_ui");
    let src_dir = dir.join("src_app");
    let out_dir = dir.join("out_app");
    fs::create_dir_all(src_dir.join("pages")).unwrap();
    fs::write(src_dir.join("index.html"), "<html><body><h1>Home</h1></body></html>").unwrap();
    fs::write(src_dir.join("pages").join("about.html"), "<main><p>About</p></main>").unwrap();

    // 1. `scan` renders grouped ASCII tree and emits zero ANSI escapes when piped / NO_COLOR=1
    let scan_out = Command::new(bin())
        .env("NO_COLOR", "1")
        .args(["scan", "--source"])
        .arg(&src_dir)
        .output()
        .unwrap();
    assert_eq!(scan_out.status.code(), Some(0));
    let scan_stdout = String::from_utf8(scan_out.stdout).unwrap();
    let scan_stderr = String::from_utf8(scan_out.stderr).unwrap();
    assert!(scan_stdout.contains("Tree preview:"));
    assert!(scan_stdout.contains("|-- ") || scan_stdout.contains("`-- "));
    assert!(!scan_stdout.contains("\x1b["), "piped/NO_COLOR stdout must not contain ANSI escapes");
    assert!(!scan_stderr.contains("\x1b["), "piped stderr must not emit TTY progress escapes");

    // 2. `port --dry-run` renders grouped Dry-run tree and zero ANSI escapes when piped
    let dry_out = Command::new(bin())
        .env("NO_COLOR", "1")
        .args(["port", "--source"])
        .arg(&src_dir)
        .arg("--output")
        .arg(&out_dir)
        .args(["--framework", "dioxus", "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(dry_out.status.code(), Some(0));
    let dry_stdout = String::from_utf8(dry_out.stdout).unwrap();
    assert!(dry_stdout.contains("Dry-run tree:"));
    assert!(dry_stdout.contains("src/"));
    assert!(dry_stdout.contains("[+]"));
    assert!(!dry_stdout.contains("\x1b["));

    // 3. `--json` outputs stay pure JSON with zero ANSI escapes and silent stderr
    let json_out = Command::new(bin())
        .args(["port", "--source"])
        .arg(&src_dir)
        .arg("--output")
        .arg(&out_dir)
        .args(["--framework", "dioxus", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(json_out.status.code(), Some(0));
    let json_stdout = String::from_utf8(json_out.stdout).unwrap();
    assert!(!json_stdout.contains("\x1b["));
    assert!(rustport::json::parse(json_stdout.trim()).is_ok());

    // 4. Exit-code-2 errors emit actionable `hint:` lines on stderr
    let overlap_out = Command::new(bin())
        .args(["port", "--source"])
        .arg(&src_dir)
        .arg("--output")
        .arg(src_dir.join("nested_out"))
        .args(["--framework", "dioxus", "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(overlap_out.status.code(), Some(2));
    let overlap_err = String::from_utf8(overlap_out.stderr).unwrap();
    assert!(overlap_err.contains("safety/error:"));
    assert!(overlap_err.contains("hint:"));
    assert!(overlap_err.contains("--output"));

    let unknown_flag = Command::new(bin())
        .args(["scan", "--bogus-flag"])
        .output()
        .unwrap();
    assert_eq!(unknown_flag.status.code(), Some(2));
    let unknown_err = String::from_utf8(unknown_flag.stderr).unwrap();
    assert!(unknown_err.contains("hint:"));
    assert!(unknown_err.contains("--help"));

    fs::create_dir_all(&out_dir).unwrap();
    let missing_state = Command::new(bin())
        .args(["status", "--output"])
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(missing_state.status.code(), Some(2));
    let missing_err = String::from_utf8(missing_state.stderr).unwrap();
    assert!(missing_err.contains("hint:"));
    assert!(missing_err.contains("rustport port"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v023_beta01_axum_tauri_wizard_and_router_deps_e2e() {
    let dir = temp_root("v023_beta01_e2e");

    // 1. Non-TTY & --json without --framework must fail fast with exit 2 (never hang)
    let src_min = dir.join("min_src");
    let out_min = dir.join("min_out");
    fs::create_dir_all(&src_min).unwrap();
    fs::write(src_min.join("index.html"), "<h1>Hi</h1>").unwrap();

    let json_no_fw = Command::new(bin())
        .args(["port", "--source"])
        .arg(&src_min)
        .arg("--output")
        .arg(&out_min)
        .args(["--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(json_no_fw.status.code(), Some(2));
    let err_json = String::from_utf8(json_no_fw.stderr).unwrap();
    assert!(err_json.contains("--framework"), "{err_json}");

    let nontty_no_fw = Command::new(bin())
        .args(["port", "--source"])
        .arg(&src_min)
        .arg("--output")
        .arg(&out_min)
        .args(["--dry-run"])
        .output()
        .unwrap();
    assert_eq!(nontty_no_fw.status.code(), Some(2));

    // 2. Axum 0.8 backend route extraction E2E via CLI
    let axum_src = dir.join("axum_src");
    let axum_out = dir.join("axum_out");
    fs::create_dir_all(axum_src.join("src")).unwrap();
    fs::write(
        axum_src.join("package.json"),
        r#"{"name":"api","dependencies":{"express":"^4.21.0"}}"#,
    )
    .unwrap();
    fs::write(
        axum_src.join("src/server.js"),
        "app.get('/items/:id', h1);
app.post('/items/:id', h2);
app.all('/legacy/*', h3);
",
    )
    .unwrap();
    let axum_run = Command::new(bin())
        .args(["port", "--source"])
        .arg(&axum_src)
        .arg("--output")
        .arg(&axum_out)
        .args(["--framework", "axum", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(axum_run.status.code(), Some(0));
    let axum_routes = fs::read_to_string(axum_out.join("src/routes.rs")).unwrap();
    assert!(axum_routes.contains("/items/{id}"), "{axum_routes}");
    assert!(axum_routes.contains("/legacy/{*path}"), "{axum_routes}");
    // `post` is chained on `get(...).post(...)`, so it must not be imported as a free fn.
    assert!(!axum_routes.contains("routing::{any, get, post}"), "{axum_routes}");
    assert!(axum_routes.contains("routing::{any, get}"), "{axum_routes}");
    assert!(axum_routes.contains(".post(post_items_id)"), "{axum_routes}");
    assert!(axum_out.join("PORTING_MANIFEST.json").is_file());
    assert!(axum_out.join("PORTING_STATE.json").is_file());
    let axum_plan = fs::read_to_string(axum_out.join("PORTING_PLAN.md")).unwrap();
    assert!(axum_plan.contains("## Backend Routes"), "{axum_plan}");

    // Axum --only scoping: keep only routes from matched source file
    fs::write(axum_src.join("src/admin.js"), "app.delete('/admin/reset', h4);\n").unwrap();
    let axum_scoped_out = dir.join("axum_scoped_out");
    let axum_scoped_run = Command::new(bin())
        .args(["port", "--source"])
        .arg(&axum_src)
        .arg("--output")
        .arg(&axum_scoped_out)
        .args(["--framework", "axum", "--only", "src/server.js", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(axum_scoped_run.status.code(), Some(0));
    let axum_scoped_routes = fs::read_to_string(axum_scoped_out.join("src/routes.rs")).unwrap();
    assert!(axum_scoped_routes.contains("/items/{id}"), "{axum_scoped_routes}");
    assert!(!axum_scoped_routes.contains("/admin/reset"), "{axum_scoped_routes}");

    // 3. Electron -> Tauri v2 IPC extraction E2E via CLI
    let tauri_src = dir.join("tauri_src");
    let tauri_out = dir.join("tauri_out");
    fs::create_dir_all(tauri_src.join("src")).unwrap();
    fs::write(
        tauri_src.join("package.json"),
        r#"{"name":"desk","dependencies":{"electron":"33.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        tauri_src.join("src/main.ts"),
        "ipcMain.handle<() => void>('notes:read', () => {});
ipcMain.handle('__cmd__notes_read', () => {});
",
    )
    .unwrap();
    let tauri_run = Command::new(bin())
        .args(["port", "--source"])
        .arg(&tauri_src)
        .arg("--output")
        .arg(&tauri_out)
        .args(["--framework", "tauri", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(tauri_run.status.code(), Some(0));
    let tauri_cmds = fs::read_to_string(tauri_out.join("src/commands.rs")).unwrap();
    assert!(tauri_cmds.contains("pub async fn notes_read("), "{tauri_cmds}");
    assert!(!tauri_cmds.contains("pub async fn __cmd__notes_read("), "{tauri_cmds}");
    let handler_idx = tauri_cmds
        .find("generate_handler![")
        .expect("generate_handler! macro");
    let handler_slice = &tauri_cmds[handler_idx..];
    assert!(handler_slice.contains("notes_read"), "{handler_slice}");
    assert!(!handler_slice.contains("__cmd__notes_read"), "{handler_slice}");
    assert!(tauri_out.join("PORTING_MANIFEST.json").is_file());
    assert!(tauri_out.join("PORTING_STATE.json").is_file());
    let tauri_plan = fs::read_to_string(tauri_out.join("PORTING_PLAN.md")).unwrap();
    assert!(tauri_plan.contains("## Tauri IPC Commands"), "{tauri_plan}");

    // Tauri --only scoping: keep only channels from matched file
    fs::write(
        tauri_src.join("src/extra.ts"),
        "ipcMain.handle('secret:wipe', () => {});\n",
    )
    .unwrap();
    let tauri_scoped_out = dir.join("tauri_scoped_out");
    let tauri_scoped_run = Command::new(bin())
        .args(["port", "--source"])
        .arg(&tauri_src)
        .arg("--output")
        .arg(&tauri_scoped_out)
        .args(["--framework", "tauri", "--only", "src/main.ts", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(tauri_scoped_run.status.code(), Some(0));
    let tauri_scoped_cmds = fs::read_to_string(tauri_scoped_out.join("src/commands.rs")).unwrap();
    assert!(tauri_scoped_cmds.contains("pub async fn notes_read("), "{tauri_scoped_cmds}");
    assert!(!tauri_scoped_cmds.contains("secret_wipe"), "{tauri_scoped_cmds}");

    // 4. Leptos file-based routing syncs leptos_router into Cargo.toml + clean backticks in plan
    let svelte_src = dir.join("svelte_src");
    let svelte_out = dir.join("svelte_out");
    fs::create_dir_all(svelte_src.join("src/routes/about")).unwrap();
    fs::write(
        svelte_src.join("package.json"),
        r#"{"name":"web","dependencies":{"@sveltejs/kit":"^2.0.0","svelte":"^5.0.0"}}"#,
    )
    .unwrap();
    fs::write(svelte_src.join("src/routes/+page.svelte"), "<h1>Home</h1>").unwrap();
    fs::write(svelte_src.join("src/routes/about/+page.svelte"), "<h1>About</h1>").unwrap();
    let leptos_run = Command::new(bin())
        .args(["port", "--source"])
        .arg(&svelte_src)
        .arg("--output")
        .arg(&svelte_out)
        .args(["--framework", "leptos", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(leptos_run.status.code(), Some(0));
    let leptos_cargo = fs::read_to_string(svelte_out.join("Cargo.toml")).unwrap();
    assert!(leptos_cargo.contains(r#"leptos_router = "0.7""#), "{leptos_cargo}");
    let leptos_plan = fs::read_to_string(svelte_out.join("PORTING_PLAN.md")).unwrap();
    assert!(leptos_plan.contains("`src/converted/page.rs`"), "{leptos_plan}");
    assert!(!leptos_plan.contains("'src/converted/page.rs'"), "{leptos_plan}");

    // 5. Dioxus and Yew file-based routing also sync router dependencies into Cargo.toml
    let dioxus_out = dir.join("dioxus_route_out");
    let dioxus_run = Command::new(bin())
        .args(["port", "--source"])
        .arg(&svelte_src)
        .arg("--output")
        .arg(&dioxus_out)
        .args(["--framework", "dioxus", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(dioxus_run.status.code(), Some(0));
    let dioxus_cargo = fs::read_to_string(dioxus_out.join("Cargo.toml")).unwrap();
    assert!(
        dioxus_cargo.contains(r#"features = ["web", "router"]"#),
        "{dioxus_cargo}"
    );

    let yew_out = dir.join("yew_route_out");
    let yew_run = Command::new(bin())
        .args(["port", "--source"])
        .arg(&svelte_src)
        .arg("--output")
        .arg(&yew_out)
        .args(["--framework", "yew", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(yew_run.status.code(), Some(0));
    let yew_cargo = fs::read_to_string(yew_out.join("Cargo.toml")).unwrap();
    assert!(
        yew_cargo.contains(r#"yew-router = "0.18""#),
        "{yew_cargo}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v024_alpha01_update_confirm_and_no_prompt_e2e() {
    // Non-TTY `rustport update --latest 9.9.9` never hangs and exits 0 with upgrade info.
    let out = run(&["update", "--latest", "9.9.9"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("update available"), "{stdout}");
    assert!(stdout.contains("v9.9.9"), "{stdout}");

    // Explicit `--no-prompt` in human mode (without `--json`) exits 0 cleanly.
    let out_np_human = run(&["update", "--latest", "9.9.9", "--no-prompt"]);
    assert_eq!(out_np_human.status.code(), Some(0));
    let np_human_stdout = String::from_utf8_lossy(&out_np_human.stdout);
    assert!(np_human_stdout.contains("update available"), "{np_human_stdout}");

    // Explicit `--no-prompt` flag works cleanly and preserves JSON schema_version: 1.
    let out_np = run(&["update", "--latest", "9.9.9", "--no-prompt", "--json"]);
    assert_eq!(out_np.status.code(), Some(0));
    let np_stdout = String::from_utf8_lossy(&out_np.stdout);
    assert!(np_stdout.contains("\"schema_version\": 1"), "{np_stdout}");
    assert!(np_stdout.contains("\"update_available\": true"), "{np_stdout}");
}

#[test]
fn v025_alpha01_setup_dry_run_json_and_non_tty_no_hang() {
    let dir = temp_root("v025_alpha01_setup");
    let out = Command::new(bin())
        .env("XDG_CONFIG_HOME", &dir)
        .env("RUSTPORT_NO_ONBOARD", "1")
        .args(["setup", "--agent", "all", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("\"schema_version\": 1"), "{stdout}");
    assert!(stdout.contains("\"command\": \"setup\""), "{stdout}");
    assert!(stdout.contains("\"dry_run\": true"), "{stdout}");
    assert!(stdout.contains("would_write"), "{stdout}");
    assert!(!dir.join("rustport").exists(), "dry-run must not create config dir");

    // Non-TTY onboarding must never hang even when RUSTPORT_NO_ONBOARD is unset.
    let fw = Command::new(bin())
        .env("XDG_CONFIG_HOME", &dir)
        .env_remove("RUSTPORT_NO_ONBOARD")
        .args(["frameworks"])
        .output()
        .unwrap();
    assert_eq!(fw.status.code(), Some(0));
    assert!(!dir.join("rustport/onboarding_seen").exists());

    // --symlink dry-run emits install_mode=symlink and would_symlink.
    let sym_dry = Command::new(bin())
        .args(["setup", "-a", "claude", "--plugin", "--symlink", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(sym_dry.status.code(), Some(0));
    let sym_out = String::from_utf8(sym_dry.stdout).unwrap();
    assert!(sym_out.contains("\"install_mode\": \"symlink\""), "{sym_out}");
    assert!(sym_out.contains("would_symlink"), "{sym_out}");

    // Conflicting --copy and --symlink exits 2.
    let conflict = Command::new(bin())
        .args(["setup", "--copy", "--symlink"])
        .output()
        .unwrap();
    assert_eq!(conflict.status.code(), Some(2));

    // Contradictory --skip-plugin --symlink and --mcp --symlink (without --plugin) exit 2.
    let skip_conflict = Command::new(bin())
        .args(["setup", "--skip-plugin", "--symlink"])
        .output()
        .unwrap();
    assert_eq!(skip_conflict.status.code(), Some(2));
    let mcp_conflict = Command::new(bin())
        .args(["setup", "--mcp", "--symlink"])
        .output()
        .unwrap();
    assert_eq!(mcp_conflict.status.code(), Some(2));

    // Invalid --agent exits 2.
    let bad = Command::new(bin())
        .args(["setup", "--agent", "nope"])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v030_rc01_setup_refresh_and_update_non_tty_e2e() {
    let dir = temp_root("v030_rc01_refresh");
    let fake_home = dir.join("home");
    let project_dir = dir.join("proj");
    let claude_skill = project_dir.join(".claude").join("skills").join("rustport");
    let proj_cfg = project_dir.join(".rustport");
    fs::create_dir_all(&fake_home).unwrap();
    fs::create_dir_all(&claude_skill).unwrap();
    fs::create_dir_all(&proj_cfg).unwrap();

    fs::write(claude_skill.join("SKILL.md"), "# outdated skill\n").unwrap();
    fs::write(proj_cfg.join("mcp.claude.json"), "{\"outdated\":true}\n").unwrap();

    // 1. Incompatible flag combination exits 2
    let bad = Command::new(bin())
        .current_dir(&project_dir)
        .env("HOME", &fake_home)
        .env("USERPROFILE", &fake_home)
        .env("XDG_CONFIG_HOME", fake_home.join(".config"))
        .env("APPDATA", fake_home.join("AppData"))
        .env("RUSTPORT_NO_ONBOARD", "1")
        .args(["setup", "--refresh", "--list"])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));

    // 2. Dry-run reports 2 outdated items without touching disk
    let dry = Command::new(bin())
        .current_dir(&project_dir)
        .env("HOME", &fake_home)
        .env("USERPROFILE", &fake_home)
        .env("XDG_CONFIG_HOME", fake_home.join(".config"))
        .env("APPDATA", fake_home.join("AppData"))
        .env("RUSTPORT_NO_ONBOARD", "1")
        .args(["setup", "--refresh", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(dry.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&dry.stderr));
    let dry_json = String::from_utf8(dry.stdout).unwrap();
    let dv = rustport::json::parse(dry_json.trim()).unwrap();
    assert!(matches!(dv.get("updated_count"), Some(rustport::json::Value::Number(n)) if *n == 2.0));
    assert_eq!(fs::read_to_string(claude_skill.join("SKILL.md")).unwrap(), "# outdated skill\n");

    // 3. Real refresh updates both installed plugin & MCP snippet and does not create unused harnesses
    let applied = Command::new(bin())
        .current_dir(&project_dir)
        .env("HOME", &fake_home)
        .env("USERPROFILE", &fake_home)
        .env("XDG_CONFIG_HOME", fake_home.join(".config"))
        .env("APPDATA", fake_home.join("AppData"))
        .env("RUSTPORT_NO_ONBOARD", "1")
        .args(["setup", "--refresh", "--json"])
        .output()
        .unwrap();
    assert_eq!(applied.status.code(), Some(0));
    let av = rustport::json::parse(String::from_utf8(applied.stdout).unwrap().trim()).unwrap();
    assert!(matches!(av.get("updated_count"), Some(rustport::json::Value::Number(n)) if *n == 2.0));
    assert_ne!(fs::read_to_string(claude_skill.join("SKILL.md")).unwrap(), "# outdated skill\n");
    assert!(fs::read_to_string(proj_cfg.join("mcp.claude.json")).unwrap().contains("\"rustport\""));
    assert!(!project_dir.join(".cursor").exists());

    // 4. Non-TTY `rustport update --json` stays strictly offline and fast
    let upd = Command::new(bin())
        .env("RUSTPORT_NO_ONBOARD", "1")
        .args(["update", "--json"])
        .output()
        .unwrap();
    assert_eq!(upd.status.code(), Some(0));
    let uv = rustport::json::parse(String::from_utf8(upd.stdout).unwrap().trim()).unwrap();
    assert_eq!(uv.get("status").and_then(|v| v.as_str()), Some("check_required"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v030_alpha02_verify_cli_strict_and_mcp_e2e() {
    let dir = temp_root("v030_alpha02_verify");
    let src = dir.join("src_app");
    let out = dir.join("out_app");
    fs::create_dir_all(src.join("src")).unwrap();
    fs::write(
        src.join("package.json"),
        r#"{"name":"demo","dependencies":{"react":"18.2.0"}}"#,
    )
    .unwrap();
    fs::write(
        src.join("src/Home.jsx"),
        "export default function Home() { return <main><h1>Hello</h1></main>; }\n",
    )
    .unwrap();

    // 1. Port project cleanly
    let port_run = Command::new(bin())
        .args(["port", "--source"])
        .arg(&src)
        .arg("--output")
        .arg(&out)
        .args(["--framework", "dioxus", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(
        port_run.status.code(),
        Some(0),
        "port failed: {}",
        String::from_utf8_lossy(&port_run.stderr)
    );

    // 2. Clean output passes `rustport verify --strict --json` with exit 0
    let clean = Command::new(bin())
        .args(["verify", "--output"])
        .arg(&out)
        .args(["--strict", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        clean.status.code(),
        Some(0),
        "clean verify stderr: {}",
        String::from_utf8_lossy(&clean.stderr)
    );
    let clean_out = String::from_utf8(clean.stdout).unwrap();
    assert!(clean_out.contains("\"schema_version\": 1"), "{clean_out}");
    assert!(clean_out.contains("\"command\": \"verify\""), "{clean_out}");
    assert!(clean_out.contains("\"passed\": true"), "{clean_out}");

    // 3. Inject drift: orphaned file + placeholder
    fs::write(
        out.join("src/converted/orphan_extra.rs"),
        "// {{rustport: unresolved expr}}\npub fn orphan() {}\n",
    )
    .unwrap();

    // Non-strict verify exits 0 with passed: false
    let drifted = Command::new(bin())
        .args(["verify", "--output"])
        .arg(&out)
        .args(["--json"])
        .output()
        .unwrap();
    assert_eq!(drifted.status.code(), Some(0));
    let drifted_out = String::from_utf8(drifted.stdout).unwrap();
    assert!(drifted_out.contains("\"passed\": false"), "{drifted_out}");
    assert!(drifted_out.contains("src/converted/orphan_extra.rs"), "{drifted_out}");
    assert!(drifted_out.contains("\"placeholder_total\": 1"), "{drifted_out}");

    // Strict verify exits 1 on drift
    let strict_fail = Command::new(bin())
        .args(["verify", "--output"])
        .arg(&out)
        .args(["--strict"])
        .output()
        .unwrap();
    assert_eq!(strict_fail.status.code(), Some(1));
    let strict_human = String::from_utf8(strict_fail.stdout).unwrap();
    assert!(strict_human.contains("DRIFT DETECTED"), "{strict_human}");

    // Invalid --limit and duplicate --output / --limit exit 2
    let bad_limit = Command::new(bin())
        .args(["verify", "--output"])
        .arg(&out)
        .args(["--limit", "0"])
        .output()
        .unwrap();
    assert_eq!(bad_limit.status.code(), Some(2));

    let dup_out = Command::new(bin())
        .args(["verify", "--output"])
        .arg(&out)
        .arg("--output")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(dup_out.status.code(), Some(2));

    let dup_limit = Command::new(bin())
        .args(["verify", "--output"])
        .arg(&out)
        .args(["--limit", "10", "--limit", "20"])
        .output()
        .unwrap();
    assert_eq!(dup_limit.status.code(), Some(2));

    // 4. MCP `verify` tool returns structured verify JSON
    let out_escaped = out.to_string_lossy().replace('\\', "\\\\");
    let mcp_req = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"verify\",\"arguments\":{{\"output\":\"{out_escaped}\",\"limit\":20}}}}}}\n"
    );
    let mut child = Command::new(bin())
        .args(["mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        child.stdin.as_mut().unwrap().write_all(mcp_req.as_bytes()).unwrap();
    }
    let mcp_out = child.wait_with_output().unwrap();
    assert_eq!(mcp_out.status.code(), Some(0));
    let mcp_stdout = String::from_utf8(mcp_out.stdout).unwrap();
    assert!(mcp_stdout.contains("\\\"command\\\": \\\"verify\\\""), "{mcp_stdout}");
    assert!(mcp_stdout.contains("\\\"passed\\\": false"), "{mcp_stdout}");
    assert!(mcp_stdout.contains("orphan_extra.rs"), "{mcp_stdout}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v030_alpha03_native_gui_hints_egui_iced_slint_e2e() {
    let dir = temp_root("v030_alpha03_gui_hints");
    let src = dir.join("gui_src");
    fs::create_dir_all(src.join("src")).unwrap();
    fs::write(
        src.join("src/main.py"),
        "from PyQt6.QtWidgets import QVBoxLayout, QPushButton, QLineEdit\nlayout = QVBoxLayout()\nbtn = QPushButton('OK')\nedit = QLineEdit()\n",
    )
    .unwrap();
    fs::write(
        src.join("src/panel.jsx"),
        "export const Panel = () => <form><input type=\"range\" /><button>Apply</button></form>;\n",
    )
    .unwrap();

    for (fw, expected_api) in [
        ("egui", "ui.vertical"),
        ("iced", "column!"),
        ("slint", "VerticalBox"),
    ] {
        let out = dir.join(format!("out_{fw}"));
        let run_port = Command::new(bin())
            .args(["port", "--source"])
            .arg(&src)
            .arg("--output")
            .arg(&out)
            .args(["--framework", fw, "--no-config"])
            .output()
            .unwrap();
        assert_eq!(
            run_port.status.code(),
            Some(0),
            "port {fw} failed: {}",
            String::from_utf8_lossy(&run_port.stderr)
        );
        let ui_hints = fs::read_to_string(out.join("src/ui_hints.rs")).unwrap();
        assert!(ui_hints.contains("pub const GUI_HINTS"), "{fw}: {ui_hints}");
        assert!(ui_hints.contains("pub notes: &'static str,"), "{fw}: {ui_hints}");
        assert!(ui_hints.contains(expected_api), "{fw}: {ui_hints}");
        let main_rs = fs::read_to_string(out.join("src/main.rs")).unwrap();
        assert!(main_rs.contains("pub mod ui_hints;"), "{fw}: {main_rs}");
        let plan = fs::read_to_string(out.join("PORTING_PLAN.md")).unwrap();
        assert!(plan.contains("## Native GUI Layout & Widget Mapping Hints"), "{fw}: {plan}");
        assert!(plan.contains("| Notes |"), "{fw}: {plan}");
        assert!(plan.contains("QVBoxLayout"), "{fw}: {plan}");
        assert!(plan.contains("Top-to-bottom container layout"), "{fw}: {plan}");

        // `rustport verify --strict` must pass cleanly on the scaffolded GUI output
        let verify = Command::new(bin())
            .args(["verify", "--output"])
            .arg(&out)
            .args(["--strict", "--json"])
            .output()
            .unwrap();
        assert_eq!(
            verify.status.code(),
            Some(0),
            "verify {fw} failed: {}",
            String::from_utf8_lossy(&verify.stdout)
        );
    }

    // --dry-run plans src/ui_hints.rs without writing to disk
    let out_dry = dir.join("out_egui_dry");
    let dry_run = Command::new(bin())
        .args(["port", "--source"])
        .arg(&src)
        .arg("--output")
        .arg(&out_dry)
        .args(["--framework", "egui", "--dry-run", "--json", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(dry_run.status.code(), Some(0));
    let dry_stdout = String::from_utf8(dry_run.stdout).unwrap();
    assert!(dry_stdout.contains("src/ui_hints.rs"), "{dry_stdout}");
    assert!(!out_dry.join("src/ui_hints.rs").exists());

    // --resume emits warning when src/ui_hints.rs is newly generated while src/main.rs is preserved
    let out_resume = dir.join("out_egui_resume");
    let first_port = Command::new(bin())
        .args(["port", "--source"])
        .arg(&src)
        .arg("--output")
        .arg(&out_resume)
        .args(["--framework", "egui", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(first_port.status.code(), Some(0));
    fs::remove_file(out_resume.join("src/ui_hints.rs")).unwrap();
    let resume_port = Command::new(bin())
        .args(["port", "--source"])
        .arg(&src)
        .arg("--output")
        .arg(&out_resume)
        .args(["--framework", "egui", "--resume", "--json", "--no-config"])
        .output()
        .unwrap();
    assert_eq!(resume_port.status.code(), Some(0));
    let resume_stdout = String::from_utf8(resume_port.stdout).unwrap();
    assert!(
        resume_stdout.contains("src/ui_hints.rs was generated during --resume while existing src/main.rs was preserved"),
        "{resume_stdout}"
    );

    let _ = fs::remove_dir_all(&dir);
}


#[test]
fn v031_hook_todo_count_status_verify_and_mcp_e2e() {
    use rustport::json::Value;

    let dir = temp_root("v031_hook_todo_e2e");
    let src = dir.join("src_app");
    let out = dir.join("out_dioxus");
    fs::create_dir_all(src.join("src")).unwrap();
    fs::write(
        src.join("src/HooksDemo.tsx"),
        r#"export function HooksDemo() {
  const theme = useContext(ThemeContext);
  const doubled = useMemo(() => count * 2, [count]);
  const save = useCallback(() => submit(), [submit]);
  useEffect(() => {
    const id = setInterval(tick, 1000);
    return () => clearInterval(id);
  }, []);
  useEffect(() => {
    sync();
  });
  useEffect(() => {
    compute();
  }, [a + b]);
  return <div>{theme}{doubled}</div>;
}
"#,
    )
    .unwrap();

    let port_out = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--no-config",
    ]);
    assert_eq!(port_out.status.code(), Some(0));

    // 1. Human `status` includes `hook_todos: <N>` (> 0)
    let st_human = run(&["status", "--output", out.to_str().unwrap()]);
    assert_eq!(st_human.status.code(), Some(0));
    let st_human_str = String::from_utf8(st_human.stdout).unwrap();
    assert!(st_human_str.contains("hook_todos: 6"), "{st_human_str}");

    // 2. JSON `status --json` includes `"hook_todo_count": 6`
    let st_json = run(&["status", "--output", out.to_str().unwrap(), "--json"]);
    assert_eq!(st_json.status.code(), Some(0));
    let st_val = rustport::json::parse(String::from_utf8(st_json.stdout).unwrap().trim()).unwrap();
    assert_eq!(st_val.get("hook_todo_count"), Some(&Value::Number(6.0)));

    // 3. JSON `verify --json` reports matching `"hook_todo_count": 6`
    let ver_json = run(&["verify", "--output", out.to_str().unwrap(), "--json"]);
    assert_eq!(ver_json.status.code(), Some(0));
    let ver_val = rustport::json::parse(String::from_utf8(ver_json.stdout).unwrap().trim()).unwrap();
    assert_eq!(ver_val.get("hook_todo_count"), Some(&Value::Number(6.0)));

    // 4. MCP `status` and `verify` expose `hook_todo_count: 6` in `structuredContent`
    let out_s = out.to_string_lossy().replace('\\', "/");
    let mcp_input = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"status\",\"arguments\":{{\"output\":\"{out_s}\"}}}}}}\n\
         {{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"verify\",\"arguments\":{{\"output\":\"{out_s}\"}}}}}}\n"
    );
    let mut mcp = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    mcp.stdin
        .as_mut()
        .unwrap()
        .write_all(mcp_input.as_bytes())
        .unwrap();
    let mcp_out = mcp.wait_with_output().unwrap();
    assert_eq!(mcp_out.status.code(), Some(0));
    let mcp_stdout = String::from_utf8(mcp_out.stdout).unwrap();
    let lines: Vec<&str> = mcp_stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{mcp_stdout}");
    for line in lines {
        let v = rustport::json::parse(line).unwrap();
        let sc = v.get("result").and_then(|r| r.get("structuredContent")).unwrap();
        assert_eq!(sc.get("hook_todo_count"), Some(&Value::Number(6.0)));
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v033_alpha01_hybrid_external_plugin_refresh_e2e() {
    use rustport::json::Value;
    let dir = temp_root("v033_hybrid_plugin_refresh");
    let home = dir.join("home");
    let proj = dir.join("proj");
    let bundle = home.join(".gemini").join("config").join("plugins").join("rustport");
    fs::create_dir_all(&bundle).unwrap();
    fs::create_dir_all(&proj).unwrap();

    let old_manifest = r#"{"name": "rustport", "version": "0.3.1"}"#;
    let orig_mcp = r#"{"mcpServers": {"rustport": {"command": "rustport", "args": ["mcp"]}}}"#;
    fs::write(bundle.join("plugin.json"), old_manifest).unwrap();
    fs::write(bundle.join("mcp_config.json"), orig_mcp).unwrap();

    // 1. `--update-local-plugins` without `--refresh` exits with code 2.
    let bad = Command::new(bin())
        .current_dir(&proj)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("APPDATA", home.join("AppData"))
        .env("RUSTPORT_NO_ONBOARD", "1")
        .args(["setup", "--update-local-plugins"])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));

    // 2. `setup --refresh --dry-run --json` detects `external_outdated` (excluded from up_to_date_count).
    let dry = Command::new(bin())
        .current_dir(&proj)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("APPDATA", home.join("AppData"))
        .env("RUSTPORT_NO_ONBOARD", "1")
        .args(["setup", "--refresh", "--global", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(dry.status.code(), Some(0));
    let dv = parse_stdout_json(&dry);
    assert!(matches!(dv.get("outdated_external_count"), Some(Value::Number(n)) if *n == 1.0));
    assert!(matches!(dv.get("up_to_date_count"), Some(Value::Number(n)) if *n == 1.0)); // native_mcp_ok only
    let dry_str = String::from_utf8(dry.stdout).unwrap();
    assert!(dry_str.contains(r#""action": "external_outdated""#));

    // 3. `setup --refresh --global --update-local-plugins --json` atomically refreshes the bundle
    //    and leaves `mcp_config.json` strictly untouched.
    let applied = Command::new(bin())
        .current_dir(&proj)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("APPDATA", home.join("AppData"))
        .env("RUSTPORT_NO_ONBOARD", "1")
        .args(["setup", "--refresh", "--global", "--update-local-plugins", "--json"])
        .output()
        .unwrap();
    assert_eq!(applied.status.code(), Some(0));
    let av = parse_stdout_json(&applied);
    assert!(matches!(av.get("updated_count"), Some(Value::Number(n)) if *n == 1.0));
    assert!(matches!(av.get("outdated_external_count"), Some(Value::Number(n)) if *n == 0.0));
    assert!(fs::read_to_string(bundle.join("plugin.json"))
        .unwrap()
        .contains(env!("CARGO_PKG_VERSION")));
    assert_eq!(fs::read_to_string(bundle.join("mcp_config.json")).unwrap(), orig_mcp);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v033_alpha03_workspace_cli_flags_stderr_hint_and_mcp_e2e() {
    let base = temp_root("v033_ws_cli");
    let src = base.join("mono");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        src.join("pnpm-workspace.yaml"),
        "packages:\n  - 'apps/*'\n  - 'packages/*'\n",
    )
    .unwrap();
    fs::write(src.join("turbo.json"), r#"{"pipeline":{}}"#).unwrap();
    fs::create_dir_all(src.join("apps/web")).unwrap();
    fs::write(
        src.join("apps/web/package.json"),
        r#"{"name":"@mono/web","dependencies":{"react":"19.0.0","@mono/shared":"workspace:*"}}"#,
    )
    .unwrap();
    fs::create_dir_all(src.join("apps/api")).unwrap();
    fs::write(
        src.join("apps/api/package.json"),
        r#"{"name":"@mono/api","dependencies":{"express":"4.19.0","@mono/shared":"workspace:*"}}"#,
    )
    .unwrap();
    fs::create_dir_all(src.join("packages/shared")).unwrap();
    fs::write(
        src.join("packages/shared/package.json"),
        r#"{"name":"@mono/shared"}"#,
    )
    .unwrap();

    // 1. scan --json exposes additive workspace metadata under schema_version 1
    let scan_out = run(&["scan", "--source", src.to_str().unwrap(), "--json"]);
    assert_eq!(scan_out.status.code(), Some(0));
    let scan_json = parse_stdout_json(&scan_out);
    assert_eq!(scan_json.get("schema_version"), Some(&rustport::json::Value::Number(1.0)));
    assert!(scan_json.get("workspace").is_some(), "{scan_json:?}");

    // 2. Default port stays single-crate and prints stderr hint
    let out_single = base.join("out_single");
    let single = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out_single.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(single.status.code(), Some(0));
    let single_stderr = String::from_utf8_lossy(&single.stderr);
    assert!(
        single_stderr.contains("--workspace"),
        "expected stderr workspace hint in default single-crate mode, got: {single_stderr}"
    );
    let single_json = parse_stdout_json(&single);
    assert!(single_json.get("workspace_crates").is_none());

    // 3. --no-workspace suppresses the stderr hint
    let no_ws = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out_single.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--no-workspace",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(no_ws.status.code(), Some(0));
    let no_ws_stderr = String::from_utf8_lossy(&no_ws.stderr);
    assert!(
        !no_ws_stderr.contains("--workspace"),
        "--no-workspace should suppress hint: {no_ws_stderr}"
    );

    // 4. --workspace + --no-workspace mutually exclusive -> exit 2
    let conflict = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        out_single.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--workspace",
        "--no-workspace",
    ]);
    assert_eq!(conflict.status.code(), Some(2));

    // 5. Traversal key in rustport.toml v2 rejected with exit 2
    let bad_src = base.join("bad_cfg");
    fs::create_dir_all(&bad_src).unwrap();
    fs::write(
        bad_src.join("rustport.toml"),
        "config_version = 2\n[workspace.members.\"../escape\"]\nframework = \"axum\"\n",
    )
    .unwrap();
    let bad_res = run(&[
        "port",
        "--source",
        bad_src.to_str().unwrap(),
        "--output",
        out_single.to_str().unwrap(),
        "--framework",
        "dioxus",
        "--dry-run",
    ]);
    assert_eq!(bad_res.status.code(), Some(2));

    // 6. MCP port tool supports workspace: true
    let out_mcp = base.join("out_mcp");
    let req = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"port\",\"arguments\":{{\"source\":{},\"output\":{},\"framework\":\"dioxus\",\"dry_run\":true,\"workspace\":true}}}}}}\n",
        rustport::json::escape(src.to_str().unwrap()),
        rustport::json::escape(out_mcp.to_str().unwrap()),
    );
    let mut child = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(req.as_bytes()).unwrap();
    let mcp_out = child.wait_with_output().unwrap();
    assert_eq!(mcp_out.status.code(), Some(0));
    let mcp_stdout = String::from_utf8_lossy(&mcp_out.stdout);
    assert!(mcp_stdout.contains("workspace_crates"), "{mcp_stdout}");
    assert!(mcp_stdout.contains("crates/web"), "{mcp_stdout}");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn v034_convert_html_desktop_snippet_interactive_and_mcp_envelope_e2e() {
    use rustport::json::Value;
    let sidebar_html = r#"<aside class="sidebar mystery-class">
  <button class="nav-btn active">Home</button>
  <button class="icon-btn"><svg></svg></button>
</aside>"#;

    // 1. CLI convert-html --target leptos --mode snippet --interactive outputs raw Rust (not JSON)
    let mut child = Command::new(bin())
        .args([
            "convert-html",
            "--target",
            "leptos",
            "--mode",
            "snippet",
            "--interactive",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(sidebar_html.as_bytes())
        .unwrap();
    let out_leptos = child.wait_with_output().unwrap();
    assert_eq!(
        out_leptos.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out_leptos.stderr)
    );
    let leptos_stdout = String::from_utf8(out_leptos.stdout).unwrap();
    assert!(
        !leptos_stdout.trim_start().starts_with('{'),
        "CLI convert-html must keep raw stdout, not JSON envelope:\n{leptos_stdout}"
    );
    assert!(!leptos_stdout.contains("#[component]"), "{leptos_stdout}");
    assert!(leptos_stdout.contains("on:click="), "{leptos_stdout}");

    // 2. CLI convert-html supports desktop GUI targets (egui, slint)
    for (target, expected) in [("egui", "egui::Button::new"), ("slint", "export component")] {
        let mut c = Command::new(bin())
            .args(["convert-html", "--target", target])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin
            .as_mut()
            .unwrap()
            .write_all(sidebar_html.as_bytes())
            .unwrap();
        let o = c.wait_with_output().unwrap();
        assert_eq!(
            o.status.code(),
            Some(0),
            "target {target} stderr: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        let s = String::from_utf8(o.stdout).unwrap();
        assert!(s.contains(expected), "target {target} stdout:\n{s}");
    }

    // 2b. Desktop GUI targets warn on stderr when --mode snippet or --interactive is passed
    let mut gui_warn = Command::new(bin())
        .args(["convert-html", "--target", "slint", "--mode", "snippet", "--interactive"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    gui_warn
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"<button>Save</button>")
        .unwrap();
    let gw_out = gui_warn.wait_with_output().unwrap();
    assert_eq!(gw_out.status.code(), Some(0));
    let gw_err = String::from_utf8_lossy(&gw_out.stderr);
    assert!(gw_err.contains("--mode snippet"), "stderr: {gw_err}");
    assert!(gw_err.contains("--interactive"), "stderr: {gw_err}");

    // 3. Invalid --mode exits 2
    let mut bad = Command::new(bin())
        .args(["convert-html", "--target", "leptos", "--mode", "bogus"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Err(err) = bad.stdin.take().unwrap().write_all(b"<p>hi</p>") {
        assert_eq!(err.kind(), std::io::ErrorKind::BrokenPipe);
    }
    let bad_out = bad.wait_with_output().unwrap();
    assert_eq!(bad_out.status.code(), Some(2));

    // 4. MCP convert_html returns JSON envelope with schema_version, framework, mode, code, warnings
    let req1 = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"convert_html\",\"arguments\":{{\"input\":{},\"framework\":\"leptos\",\"mode\":\"snippet\",\"interactive\":true,\"known_classes\":[\"sidebar\",\"nav-btn\",\"icon-btn\",\"active\"]}}}}}}\n",
        rustport::json::escape(sidebar_html),
    );
    let req2 = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{{\"name\":\"convert_html\",\"arguments\":{{\"input\":{},\"framework\":\"slint\",\"mode\":\"snippet\",\"interactive\":true}}}}}}\n",
        rustport::json::escape(sidebar_html),
    );
    let mut mcp = Command::new(bin())
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    mcp.stdin
        .as_mut()
        .unwrap()
        .write_all(format!("{req1}{req2}").as_bytes())
        .unwrap();
    let mcp_out = mcp.wait_with_output().unwrap();
    assert_eq!(mcp_out.status.code(), Some(0));
    let lines: Vec<String> = String::from_utf8(mcp_out.stdout)
        .unwrap()
        .lines()
        .map(|l| l.to_string())
        .collect();
    assert_eq!(lines.len(), 2, "lines: {lines:?}");

    let v1 = rustport::json::parse(&lines[0]).unwrap();
    let sc1 = v1.get("result").and_then(|r| r.get("structuredContent")).unwrap();
    assert_eq!(sc1.get("schema_version"), Some(&Value::Number(1.0)));
    assert_eq!(sc1.get("framework"), Some(&Value::String("leptos".into())));
    assert_eq!(sc1.get("mode"), Some(&Value::String("snippet".into())));
    let code1 = match sc1.get("code") {
        Some(Value::String(s)) => s.as_str(),
        other => panic!("expected code string, got {other:?}"),
    };
    assert!(code1.contains("on:click="), "{code1}");
    assert!(
        lines[0].contains("mystery-class"),
        "expected undefined CSS class warning for mystery-class: {}",
        lines[0]
    );
    assert!(
        lines[0].contains("aria-label"),
        "expected icon-only button aria-label warning: {}",
        lines[0]
    );

    let v2 = rustport::json::parse(&lines[1]).unwrap();
    let sc2 = v2.get("result").and_then(|r| r.get("structuredContent")).unwrap();
    assert_eq!(sc2.get("framework"), Some(&Value::String("slint".into())));
    assert!(
        lines[1].contains("no-op") || lines[1].contains("ignored"),
        "expected desktop no-op warning in slint response: {}",
        lines[1]
    );
}
