//! rustport — Agent-safe 100% Rust CLI tool for scanning and porting Web/Desktop apps to Rust.
//!
//! Exit codes:
//!   0 = success
//!   1 = runtime error
//!   2 = usage or agent-safety violation

mod frameworks;
mod html_convert;
mod json;
mod porter;
mod safety;
mod scanner;

use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::ExitCode;

use crate::frameworks::HtmlTarget;
use crate::porter::PortOptions;
use crate::safety::SafetyLimits;

fn print_help() {
    println!(
        r#"rustport v0.1.0 — Agent-safe 100% Rust Web/Desktop -> Rust porting CLI

USAGE:
  rustport frameworks [--json]
  rustport scan --source <DIR> [--max-files N] [--max-bytes N] [--json]
  rustport convert-html [--input <FILE>] --target <dioxus|leptos|yew> [--component <NAME>]
  rustport port --source <DIR> --output <DIR> [--framework <ID>]
                [--copy-assets] [--dry-run] [--force]
                [--max-files N] [--max-bytes N] [--json]

AGENT-SAFETY GUARANTEES:
  * Source directory is strictly read-only.
  * Output must be explicit, non-system, non-overlapping, and contain no '..'.
  * Symlinks are skipped during scanning and asset copying.
  * Existing output files are never overwritten unless --force is passed.
  * --dry-run previews every action without touching disk.
  * Non-interactive stdin never blocks; pass --framework <ID> for agents.
  * Exit codes: 0 = ok, 1 = error, 2 = usage/safety block.
"#
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_help();
        return ExitCode::SUCCESS;
    }

    let cmd = args[0].as_str();
    let rest = &args[1..];

    match cmd {
        "frameworks" => cmd_frameworks(rest),
        "scan" => cmd_scan(rest),
        "convert-html" => cmd_convert_html(rest),
        "port" => cmd_port(rest),
        other => {
            eprintln!("error: unknown command '{other}' (try `rustport --help`)");
            ExitCode::from(2)
        }
    }
}

fn cmd_frameworks(args: &[String]) -> ExitCode {
    let as_json = args.iter().any(|a| a == "--json");
    if as_json {
        println!("{}", frameworks::render_json());
    } else {
        frameworks::render_table_human();
    }
    ExitCode::SUCCESS
}

fn cmd_scan(args: &[String]) -> ExitCode {
    let mut source: Option<PathBuf> = None;
    let mut limits = SafetyLimits::default();
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--source" | "-s" => {
                i += 1;
                source = args.get(i).map(PathBuf::from);
            }
            "--max-files" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) => limits.max_files = n,
                    None => return usage_err("invalid --max-files value"),
                }
            }
            "--max-bytes" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<u64>().ok()) {
                    Some(n) => limits.max_bytes = n,
                    None => return usage_err("invalid --max-bytes value"),
                }
            }
            "--json" => as_json = true,
            flag => return usage_err(&format!("unknown flag '{flag}' for scan")),
        }
        i += 1;
    }

    let source = match source {
        Some(s) => s,
        None => return usage_err("scan requires --source <DIR>"),
    };

    match scanner::scan_project(&source, &limits) {
        Ok(scan) => {
            if as_json {
                println!("{}", scan.to_json());
            } else {
                scan.render_human();
            }
            ExitCode::SUCCESS
        }
        Err(e) => safety_err(&e.message),
    }
}

fn cmd_convert_html(args: &[String]) -> ExitCode {
    let mut input: Option<PathBuf> = None;
    let mut target: Option<String> = None;
    let mut component = "ConvertedPage".to_string();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "-i" => {
                i += 1;
                input = args.get(i).map(PathBuf::from);
            }
            "--target" | "-t" => {
                i += 1;
                target = args.get(i).cloned();
            }
            "--component" | "-c" => {
                i += 1;
                match args.get(i) {
                    Some(c) => component = c.clone(),
                    None => return usage_err("missing value for --component"),
                }
            }
            flag => return usage_err(&format!("unknown flag '{flag}' for convert-html")),
        }
        i += 1;
    }

    let html_target = match target.as_deref().map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("dioxus") => HtmlTarget::DioxusRsx,
        Some("leptos") => HtmlTarget::LeptosView,
        Some("yew") => HtmlTarget::YewHtml,
        _ => return usage_err("convert-html requires --target <dioxus|leptos|yew>"),
    };

    let html_src = match input {
        Some(path) => match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: failed to read '{}': {e}", path.display());
                return ExitCode::from(1);
            }
        },
        None => {
            let mut buf = String::new();
            if let Err(e) = io::stdin().read_to_string(&mut buf) {
                eprintln!("error: failed to read stdin: {e}");
                return ExitCode::from(1);
            }
            buf
        }
    };

    print!("{}", html_convert::convert_html(&html_src, html_target, &component));
    ExitCode::SUCCESS
}

fn cmd_port(args: &[String]) -> ExitCode {
    let mut source: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut fw_id: Option<String> = None;
    let mut copy_assets = false;
    let mut as_json = false;
    let mut limits = SafetyLimits::default();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--source" | "-s" => {
                i += 1;
                source = args.get(i).map(PathBuf::from);
            }
            "--output" | "-o" => {
                i += 1;
                output = args.get(i).map(PathBuf::from);
            }
            "--framework" | "-f" => {
                i += 1;
                fw_id = args.get(i).cloned();
            }
            "--copy-assets" => copy_assets = true,
            "--dry-run" => limits.dry_run = true,
            "--force" => limits.allow_overwrite = true,
            "--json" => as_json = true,
            "--max-files" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<usize>().ok()) {
                    Some(n) => limits.max_files = n,
                    None => return usage_err("invalid --max-files value"),
                }
            }
            "--max-bytes" => {
                i += 1;
                match args.get(i).and_then(|v| v.parse::<u64>().ok()) {
                    Some(n) => limits.max_bytes = n,
                    None => return usage_err("invalid --max-bytes value"),
                }
            }
            flag => return usage_err(&format!("unknown flag '{flag}' for port")),
        }
        i += 1;
    }

    let source = match source {
        Some(s) => s,
        None => return usage_err("port requires --source <DIR>"),
    };
    let output = match output {
        Some(o) => o,
        None => return usage_err("port requires --output <DIR>"),
    };

    let fw = match fw_id {
        Some(id) => match frameworks::find(&id) {
            Some(info) => info,
            None => return usage_err(&format!("unknown framework '{id}' (run `rustport frameworks`)")),
        },
        None => match frameworks::prompt_interactive() {
            Ok(info) => info,
            Err(msg) => return usage_err(&msg),
        },
    };

    let opts = PortOptions {
        source,
        output,
        copy_assets,
        limits,
    };

    match porter::run_port(&opts, fw) {
        Ok(report) => {
            if as_json {
                println!("{}", report.to_json());
            } else {
                report.render_human();
            }
            ExitCode::SUCCESS
        }
        Err(e) => safety_err(&e.message),
    }
}

fn usage_err(msg: &str) -> ExitCode {
    eprintln!("error: {msg}");
    ExitCode::from(2)
}

fn safety_err(msg: &str) -> ExitCode {
    eprintln!("safety/error: {msg}");
    ExitCode::from(2)
}
