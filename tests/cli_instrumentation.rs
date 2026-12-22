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

    // Runtime/IO error: parent of output is a regular file, not a directory -> exit 1.
    let blocker = base.join("blocker");
    fs::write(&blocker, "not a dir").unwrap();
    let io_fail = run(&[
        "port",
        "--source",
        src.to_str().unwrap(),
        "--output",
        blocker.join("out").to_str().unwrap(),
        "--framework",
        "dioxus",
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
    assert!(lines[3].contains("-32700"), "{}", lines[3]);
    assert!(lines[4].contains("\"id\":4"), "{}", lines[4]);
}
