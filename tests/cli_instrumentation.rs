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
        &["port", "--help"][..],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(0), "help failed for {args:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("USAGE:"));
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
