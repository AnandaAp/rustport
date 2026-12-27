//! rustport -> Agent-safe 100% Rust CLI + MCP server for scanning and porting web/desktop/backend apps to Rust.
//!
//! Exit codes:
//!   0 = success
//!   1 = runtime error
//!   2 = usage or agent-safety violation

use std::env;
use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use rustport::completions;
use rustport::config;
use rustport::doctor;
use rustport::frameworks::{self, HtmlTarget};
use rustport::html_convert;
use rustport::jsx_convert;
use rustport::mcp;
use rustport::porter::{self, PortOptions};
use rustport::safety::{ErrorKind, SafetyError, SafetyLimits};
use rustport::scanner;
use rustport::setup;
use rustport::sfc_convert::{self, SfcFormat};
use rustport::ui;
use rustport::update;
use rustport::verify;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Hard cap for `convert-html` / `convert-jsx` / `convert-sfc` input (file or stdin).
/// Exceeding it is a safety limit, so it exits 2 like other guardrails;
/// plain read failures remain runtime errors (exit 1).
const MAX_CONVERT_INPUT_BYTES: u64 = 8 * 1024 * 1024;

fn print_help() -> ExitCode {
    write_stdout(&format!(
        r#"rustport v{VERSION} -> Agent-safe 100% Rust web/desktop/backend -> Rust porting CLI + MCP server

USAGE:
  rustport frameworks [--json]
  rustport scan --source <DIR> [--max-files N] [--max-bytes N] [--no-config] [--json]
  rustport convert-html [--input <FILE>] --target <dioxus|leptos|yew|egui|iced|slint> [--component <NAME>] [--mode <component|snippet>] [--interactive]
  rustport convert-jsx [--input <FILE>] --target <dioxus|leptos|yew> [--component <NAME>]
  rustport convert-sfc [--input <FILE>] --target <dioxus|leptos|yew> [--format <vue|svelte|astro>] [--component <NAME>]
  rustport port --source <DIR> --output <DIR> [--framework <ID>]
                [--workspace | --no-workspace]
                [--only <GLOB>] [--file <PATH>] [--files-only] [--copy-assets] [--no-copy-assets] [--resume]
                [--dry-run] [--force] [--max-files N] [--max-bytes N]
                [--no-config] [--json]
  rustport status --output <DIR> [--limit N] [--json]
  rustport verify --output <DIR> [--limit N] [--strict] [--json]
  rustport update [--latest <VERSION>] [--release-json <FILE|->] [--no-prompt] [--json]
  rustport setup [-a|--agent <ID|all>]... [-g|--global] [--mcp] [--plugin] [--skip-mcp] [--skip-plugin] [--copy|--symlink] [--refresh [--update-local-plugins]] [--all] [-l|--list] [-y|--yes] [--dry-run] [--force] [--no-prompt] [--json]
  rustport completions <bash|zsh|fish|powershell>
  rustport doctor [--json]
  rustport mcp   (MCP server over stdio for coding agents)

AGENT-SAFETY GUARANTEES:
  * Source directory is strictly read-only.
  * Output must be explicit, non-system, non-overlapping, and contain no '..'.
  * Symlinks are skipped during scanning and asset copying.
  * Existing output files are never overwritten unless --force is passed.
  * --dry-run previews every action without touching disk.
  * Non-interactive stdin never blocks; pass --framework <ID> for agents.
  * Exit codes: 0 = ok, 1 = error, 2 = usage/safety block.
  * Optional rustport.toml in the source root or cwd sets framework,
    copy_assets, max_files, and exclude patterns; CLI flags override
    it and --no-config disables it. Unknown keys warn in the output.
"#
    ))
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        if let Some(code) = maybe_run_bare_first_run_setup() {
            return code;
        }
        return print_help();
    }
    if matches!(args[0].as_str(), "-h" | "--help" | "help") {
        return print_help();
    }
    if matches!(args[0].as_str(), "-V" | "--version" | "version") {
        return write_stdout(&format!("rustport v{VERSION}\n"));
    }

    let cmd = args[0].as_str();
    let rest = &args[1..];

    maybe_run_first_run_onboarding(cmd, rest);

    match cmd {
        "frameworks" => cmd_frameworks(rest),
        "scan" => cmd_scan(rest),
        "convert-html" => cmd_convert(rest, ConvertCmd::Html),
        "convert-jsx" => cmd_convert(rest, ConvertCmd::Jsx),
        "convert-sfc" => cmd_convert(rest, ConvertCmd::Sfc),
        "port" => cmd_port(rest),
        "status" => cmd_status(rest),
        "verify" => cmd_verify(rest),
        "update" | "/update" => cmd_update(rest),
        "setup" => cmd_setup(rest),
        "completions" => cmd_completions(rest),
        "doctor" => cmd_doctor(rest),
        "mcp" => cmd_mcp(rest),
        other => usage_err(&format!(
            "unknown command '{other}' (try `rustport --help`)"
        )),
    }
}

fn write_stdout(s: &str) -> ExitCode {
    let mut out = io::stdout().lock();
    match out.write_all(s.as_bytes()).and_then(|_| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: failed to write stdout: {e}");
            ExitCode::from(1)
        }
    }
}

fn cmd_frameworks(args: &[String]) -> ExitCode {
    let mut as_json = false;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return print_help(),
            "--json" => as_json = true,
            flag => return usage_err(&format!("unknown flag '{flag}' for frameworks")),
        }
    }
    if as_json {
        write_stdout(&format!("{}\n", frameworks::render_json()))
    } else {
        write_stdout(&frameworks::format_table_human())
    }
}

fn next_val<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, ExitCode> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| usage_err(&format!("missing value for {flag}")))
}

fn parse_limit_usize(args: &[String], i: &mut usize) -> Result<usize, ExitCode> {
    let raw = next_val(args, i, "--max-files")?;
    raw.parse::<usize>()
        .map_err(|_| usage_err("invalid --max-files value"))
}

fn parse_limit_u64(args: &[String], i: &mut usize) -> Result<u64, ExitCode> {
    let raw = next_val(args, i, "--max-bytes")?;
    raw.parse::<u64>()
        .map_err(|_| usage_err("invalid --max-bytes value"))
}

fn cmd_scan(args: &[String]) -> ExitCode {
    let mut source: Option<PathBuf> = None;
    let mut limits = SafetyLimits::default();
    let mut max_files_cli: Option<usize> = None;
    let mut no_config = false;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                return print_help();
            }
            "--source" | "-s" => match next_val(args, &mut i, "--source") {
                Ok(v) => source = Some(PathBuf::from(v)),
                Err(code) => return code,
            },
            "--max-files" => match parse_limit_usize(args, &mut i) {
                Ok(n) => max_files_cli = Some(n),
                Err(code) => return code,
            },
            "--max-bytes" => match parse_limit_u64(args, &mut i) {
                Ok(n) => limits.max_bytes = n,
                Err(code) => return code,
            },
            "--no-config" => no_config = true,
            "--json" => as_json = true,
            flag => return usage_err(&format!("unknown flag '{flag}' for scan")),
        }
        i += 1;
    }

    let source = match source {
        Some(s) => s,
        None => return usage_err("scan requires --source <DIR>"),
    };

    let source_canon = match rustport::safety::validate_source_dir(&source) {
        Ok(c) => c,
        Err(e) => return handle_err(&e),
    };
    let cfg = match config::load_config(&source_canon, no_config) {
        Ok(c) => c,
        Err(e) => return handle_err(&e),
    };
    // CLI flags override config; config overrides defaults.
    limits.max_files = max_files_cli.or(cfg.max_files).unwrap_or(limits.max_files);
    if let Err(e) = limits.validate() {
        return handle_err(&e);
    }
    let progress = ui::ProgressCounter::new("scanning", as_json);
    progress.start(&source.display().to_string());
    let res = scanner::scan_project_with_config(&source, &limits, &cfg.exclude, &cfg.warnings);
    progress.finish();
    match res {
        Ok(scan) => {
            if as_json {
                write_stdout(&format!("{}\n", scan.to_json()))
            } else {
                write_stdout(&ui::highlight_human_output(
                    &scan.format_human(),
                    ui::Style::stdout(),
                ))
            }
        }
        Err(e) => handle_err(&e),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConvertCmd {
    Html,
    Jsx,
    Sfc,
}

fn cmd_convert(args: &[String], kind: ConvertCmd) -> ExitCode {
    let cmd_name = match kind {
        ConvertCmd::Html => "convert-html",
        ConvertCmd::Jsx => "convert-jsx",
        ConvertCmd::Sfc => "convert-sfc",
    };
    let mut input: Option<PathBuf> = None;
    let mut target: Option<String> = None;
    let mut format: Option<String> = None;
    let mut component = "ConvertedPage".to_string();
    let mut mode = html_convert::ConvertHtmlMode::Component;
    let mut interactive = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                return print_help();
            }
            "--input" | "-i" => match next_val(args, &mut i, "--input") {
                Ok(v) => input = Some(PathBuf::from(v)),
                Err(code) => return code,
            },
            "--target" | "-t" => match next_val(args, &mut i, "--target") {
                Ok(v) => target = Some(v.to_string()),
                Err(code) => return code,
            },
            "--component" | "-c" => match next_val(args, &mut i, "--component") {
                Ok(v) => component = v.to_string(),
                Err(code) => return code,
            },
            "--mode" if kind == ConvertCmd::Html => match next_val(args, &mut i, "--mode") {
                Ok(v) => match html_convert::ConvertHtmlMode::parse(v) {
                    Some(parsed) => mode = parsed,
                    None => return usage_err("convert-html --mode must be <component|snippet>"),
                },
                Err(code) => return code,
            },
            "--interactive" if kind == ConvertCmd::Html => {
                interactive = true;
            }
            "--format" if kind == ConvertCmd::Sfc => match next_val(args, &mut i, "--format") {
                Ok(v) => format = Some(v.to_string()),
                Err(code) => return code,
            },
            flag => return usage_err(&format!("unknown flag '{flag}' for {cmd_name}")),
        }
        i += 1;
    }

    if let Err(e) = rustport::safety::validate_component_name(&component) {
        return handle_err(&e);
    }

    let target_lower = target.as_deref().map(|s| s.to_ascii_lowercase());
    let native_gui_target = if kind == ConvertCmd::Html {
        target_lower
            .as_deref()
            .and_then(rustport::gui_emit::NativeGuiTarget::from_framework_id)
    } else {
        None
    };
    let html_target = match target_lower.as_deref() {
        Some("dioxus") => Some(HtmlTarget::DioxusRsx),
        Some("leptos") => Some(HtmlTarget::LeptosView),
        Some("yew") => Some(HtmlTarget::YewHtml),
        _ if native_gui_target.is_some() => None,
        _ => {
            let expected = if kind == ConvertCmd::Html {
                "<dioxus|leptos|yew|egui|iced|slint>"
            } else {
                "<dioxus|leptos|yew>"
            };
            return usage_err(&format!("{cmd_name} requires --target {expected}"));
        }
    };

    // SFC format: --format wins, then the --input extension; stdin without
    // --format is ambiguous and rejected as a usage error.
    let sfc_format = if kind == ConvertCmd::Sfc {
        let detected = format
            .as_deref()
            .and_then(SfcFormat::parse)
            .or_else(|| {
                input
                    .as_deref()
                    .and_then(|p| p.extension())
                    .and_then(|e| SfcFormat::from_extension(&e.to_string_lossy()))
            });
        match detected {
            Some(f) => Some(f),
            None if format.is_some() => {
                return usage_err("convert-sfc --format must be <vue|svelte|astro>");
            }
            None => {
                return usage_err(
                    "convert-sfc needs --format <vue|svelte|astro> when the format cannot be detected from --input",
                );
            }
        }
    } else {
        None
    };

    let html_src = match read_convert_input(input.as_deref()) {
        Ok(s) => s,
        Err(code) => return code,
    };

    match kind {
        ConvertCmd::Html => {
            if let Some(gui_target) = native_gui_target {
                if mode == html_convert::ConvertHtmlMode::Snippet {
                    eprintln!(
                        "warning: --mode snippet is only supported for web targets; emitting full {} module",
                        target_lower.as_deref().unwrap_or("native")
                    );
                }
                if interactive {
                    eprintln!(
                        "warning: --interactive is only supported for web targets; native {} emitter handles callbacks natively",
                        target_lower.as_deref().unwrap_or("native")
                    );
                }
                let doc = rustport::gui_ir::lower_html(
                    &html_src,
                    "input.html",
                    &component,
                    &rustport::tailwind::CustomTokenMap::default(),
                );
                write_stdout(&rustport::gui_emit::emit_gui_module(&doc, gui_target))
            } else {
                let opts = html_convert::ConvertHtmlOptions { mode, interactive };
                write_stdout(&html_convert::convert_html_with_options(
                    &html_src,
                    html_target.expect("web target resolved above"),
                    &component,
                    opts,
                ))
            }
        }
        ConvertCmd::Jsx => write_stdout(&jsx_convert::convert_jsx(
            &html_src,
            html_target.expect("web target resolved above"),
            &component,
        )),
        ConvertCmd::Sfc => write_stdout(&sfc_convert::convert_sfc(
            &html_src,
            sfc_format.expect("sfc format resolved above"),
            html_target.expect("web target resolved above"),
            &component,
        )),
    }
}

/// Bounded read for convert commands: at most MAX_CONVERT_INPUT_BYTES.
/// Oversize input is a safety block (exit 2); I/O failure is runtime (exit 1).
fn read_convert_input(path: Option<&std::path::Path>) -> Result<String, ExitCode> {
    let mut reader: Box<dyn Read> = match path {
        // Regular files only, no symlink following: a FIFO/device input
        // must not hang the converter, and a symlinked input is refused
        // like every other rustport read.
        Some(p) => match rustport::safety::open_file_nofollow(p) {
            Ok(f) => Box::new(f),
            Err(e) => {
                eprintln!("error: failed to read '{}': {}", p.display(), e.message);
                return Err(ExitCode::from(match e.kind {
                    ErrorKind::Safety => 2,
                    ErrorKind::Runtime => 1,
                }));
            }
        },
        None => Box::new(io::stdin()),
    };
    let mut bytes = Vec::new();
    match reader
        .by_ref()
        .take(MAX_CONVERT_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
    {
        Ok(_) => {}
        Err(e) => {
            eprintln!("error: failed to read input: {e}");
            return Err(ExitCode::from(1));
        }
    }
    if bytes.len() as u64 > MAX_CONVERT_INPUT_BYTES {
        eprintln!(
            "safety/error: input exceeds {MAX_CONVERT_INPUT_BYTES} byte convert limit"
        );
        return Err(ExitCode::from(2));
    }
    String::from_utf8(bytes).map_err(|e| {
        eprintln!("error: input is not valid UTF-8: {e}");
        ExitCode::from(1)
    })
}

fn cmd_port(args: &[String]) -> ExitCode {
    let mut source: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut fw_id: Option<String> = None;
    let mut copy_assets_cli: Option<bool> = None;
    let mut workspace_cli: Option<bool> = None;
    let mut saw_workspace = false;
    let mut saw_no_workspace = false;
    let mut max_files_cli: Option<usize> = None;
    let mut no_config = false;
    let mut files_only = false;
    let mut resume = false;
    let mut as_json = false;
    let mut only: Vec<String> = Vec::new();
    let mut limits = SafetyLimits::default();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                return print_help();
            }
            "--source" | "-s" => match next_val(args, &mut i, "--source") {
                Ok(v) => source = Some(PathBuf::from(v)),
                Err(code) => return code,
            },
            "--output" | "-o" => match next_val(args, &mut i, "--output") {
                Ok(v) => output = Some(PathBuf::from(v)),
                Err(code) => return code,
            },
            "--framework" | "-f" => match next_val(args, &mut i, "--framework") {
                Ok(v) => fw_id = Some(v.to_string()),
                Err(code) => return code,
            },
            "--only" => match next_val(args, &mut i, "--only") {
                Ok(v) => only.push(v.to_string()),
                Err(code) => return code,
            },
            "--file" => match next_val(args, &mut i, "--file") {
                Ok(v) => only.push(v.to_string()),
                Err(code) => return code,
            },
            "--copy-assets" => copy_assets_cli = Some(true),
            "--no-copy-assets" => copy_assets_cli = Some(false),
            "--workspace" => {
                saw_workspace = true;
                workspace_cli = Some(true);
            }
            "--no-workspace" => {
                saw_no_workspace = true;
                workspace_cli = Some(false);
            }
            "--files-only" => files_only = true,
            "--resume" => resume = true,
            "--dry-run" => limits.dry_run = true,
            "--force" => limits.allow_overwrite = true,
            "--no-config" => no_config = true,
            "--json" => as_json = true,
            "--max-files" => match parse_limit_usize(args, &mut i) {
                Ok(n) => max_files_cli = Some(n),
                Err(code) => return code,
            },
            "--max-bytes" => match parse_limit_u64(args, &mut i) {
                Ok(n) => limits.max_bytes = n,
                Err(code) => return code,
            },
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

    let source_canon = match rustport::safety::validate_source_dir(&source) {
        Ok(c) => c,
        Err(e) => return handle_err(&e),
    };
    let cfg = match config::load_config(&source_canon, no_config) {
        Ok(c) => c,
        Err(e) => return handle_err(&e),
    };
    // CLI flags override config; config overrides defaults.
    let mut copy_assets = copy_assets_cli.or(cfg.copy_assets).unwrap_or(false);
    limits.max_files = max_files_cli.or(cfg.max_files).unwrap_or(limits.max_files);
    if let Err(e) = limits.validate() {
        return handle_err(&e);
    }
    let cli_framework_explicit = fw_id.is_some();
    let fw_id = fw_id.or_else(|| cfg.framework.clone());
    let mut wizard_preview_only = false;
    let fw = match fw_id {
        Some(id) => match frameworks::find(&id) {
            Some(info) => info,
            None => return usage_err(&format!("unknown framework '{id}' (run `rustport frameworks`)")),
        },
        None => {
            if as_json {
                return usage_err(
                    "non-interactive --json mode requires --framework <id> (run `rustport frameworks`)",
                );
            }
            let offer_assets = copy_assets_cli.is_none() && !files_only;
            let offer_preview = !limits.dry_run;
            let default_preview = true;
            match frameworks::prompt_interactive_wizard(
                copy_assets,
                default_preview,
                offer_assets,
                offer_preview,
            ) {
                Ok(choice) => {
                    copy_assets = choice.copy_assets;
                    if offer_preview && choice.dry_run_preview {
                        limits.dry_run = true;
                        wizard_preview_only = true;
                    }
                    choice.framework
                }
                Err(msg) => return usage_err(&msg),
            }
        }
    };

    if files_only && copy_assets {
        return usage_err("--files-only cannot be combined with --copy-assets");
    }
    if files_only && resume {
        return usage_err("--files-only cannot be combined with --resume");
    }
    if saw_workspace && saw_no_workspace {
        return usage_err("--workspace cannot be combined with --no-workspace");
    }
    if files_only && cfg.effective_workspace_mode(workspace_cli) == config::WorkspaceMode::Multi {
        return usage_err("--workspace cannot be combined with --files-only");
    }

    let opts = PortOptions {
        source,
        output,
        copy_assets,
        files_only,
        resume,
        exclude: cfg.exclude.clone(),
        warnings: cfg.warnings.clone(),
        limits,
    };

    let progress = ui::ProgressCounter::new(
        if opts.limits.dry_run { "planning" } else { "porting" },
        as_json,
    );
    progress.start(&opts.source.display().to_string());
    let res = porter::run_port_with_config(&opts, fw, &only, &cfg, workspace_cli, cli_framework_explicit);
    progress.finish();
    match res {
        Ok(report) => {
            if cfg.effective_workspace_mode(workspace_cli) == config::WorkspaceMode::Single
                && !saw_no_workspace
                && !files_only
            {
                if let Some(ws) = &report.scan.workspace {
                    if ws.members.len() >= 2 {
                        eprintln!(
                            "note: detected {} monorepo workspace members ({}); pass --workspace or set [workspace] mode = \"multi\" in rustport.toml to scaffold a multi-crate Cargo workspace.",
                            ws.members.len(),
                            ws.kind.as_str()
                        );
                    }
                }
            }
            if as_json {
                return write_stdout(&format!("{}\n", report.to_json()));
            }
            let code = write_stdout(&ui::highlight_human_output(
                &report.format_human(),
                ui::Style::stdout(),
            ));
            if code != ExitCode::SUCCESS || !wizard_preview_only {
                return code;
            }
            match frameworks::prompt_confirm_write() {
                Ok(true) => {
                    let mut write_opts = opts;
                    write_opts.limits.dry_run = false;
                    let write_progress = ui::ProgressCounter::new("porting", false);
                    write_progress.start(&write_opts.source.display().to_string());
                    let write_res = porter::run_port_with_config(&write_opts, fw, &only, &cfg, workspace_cli, cli_framework_explicit);
                    write_progress.finish();
                    match write_res {
                        Ok(final_report) => write_stdout(&ui::highlight_human_output(
                            &final_report.format_human(),
                            ui::Style::stdout(),
                        )),
                        Err(e) => handle_err(&e),
                    }
                }
                Ok(false) => ExitCode::SUCCESS,
                Err(msg) => usage_err(&msg),
            }
        }
        Err(e) => handle_err(&e),
    }
}

fn cmd_status(args: &[String]) -> ExitCode {
    let mut output: Option<PathBuf> = None;
    let mut limit: usize = porter::DEFAULT_STATUS_BATCH_LIMIT;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return print_help(),
            "-o" | "--output" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("--output requires a directory path");
                };
                output = Some(PathBuf::from(val));
            }
            "--limit" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("--limit requires a positive integer");
                };
                match val.parse::<usize>() {
                    Ok(n) if (1..=porter::MAX_STATUS_BATCH_LIMIT).contains(&n) => limit = n,
                    _ => {
                        return usage_err(&format!(
                            "--limit must be an integer between 1 and {} (got '{val}')",
                            porter::MAX_STATUS_BATCH_LIMIT
                        ));
                    }
                }
            }
            "--json" => as_json = true,
            flag => return usage_err(&format!("unknown flag '{flag}' for status")),
        }
        i += 1;
    }

    let Some(output_dir) = output else {
        return usage_err("status requires --output <DIR>");
    };

    match porter::read_port_status(&output_dir, limit) {
        Ok(status) => {
            if as_json {
                write_stdout(&status.to_json())
            } else {
                write_stdout(&ui::highlight_human_output(
                    &status.to_human(),
                    ui::Style::stdout(),
                ))
            }
        }
        Err(e) => handle_err(&e),
    }
}

fn cmd_verify(args: &[String]) -> ExitCode {
    let mut output: Option<PathBuf> = None;
    let mut limit: Option<usize> = None;
    let mut strict = false;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return print_help(),
            "-o" | "--output" => {
                if output.is_some() {
                    return usage_err("--output may only be specified once");
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("--output requires a directory path");
                };
                output = Some(PathBuf::from(val));
            }
            "--limit" => {
                if limit.is_some() {
                    return usage_err("--limit may only be specified once");
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("--limit requires a positive integer");
                };
                match val.parse::<usize>() {
                    Ok(n) if (1..=verify::MAX_VERIFY_LIMIT).contains(&n) => limit = Some(n),
                    _ => {
                        return usage_err(&format!(
                            "--limit must be an integer between 1 and {} (got '{}')",
                            verify::MAX_VERIFY_LIMIT,
                            update::sanitize_terminal_echo(val)
                        ));
                    }
                }
            }
            "--strict" => strict = true,
            "--json" => as_json = true,
            flag => {
                return usage_err(&format!(
                    "unknown flag '{}' for verify",
                    update::sanitize_terminal_echo(flag)
                ));
            }
        }
        i += 1;
    }

    let Some(output_dir) = output else {
        return usage_err("verify requires --output <DIR>");
    };

    match verify::verify_port_output(&output_dir, limit.unwrap_or(verify::DEFAULT_VERIFY_LIMIT)) {
        Ok(report) => {
            let write_code = if as_json {
                write_stdout(&report.to_json())
            } else {
                write_stdout(&ui::highlight_human_output(
                    &report.to_human(),
                    ui::Style::stdout(),
                ))
            };
            if write_code != ExitCode::SUCCESS {
                return write_code;
            }
            if strict && !report.passed {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => handle_err(&e),
    }
}

fn cmd_update(args: &[String]) -> ExitCode {
    let mut latest: Option<String> = None;
    let mut release_json: Option<String> = None;
    let mut no_prompt = false;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return print_help(),
            "--latest" => {
                if latest.is_some() {
                    return usage_err("--latest may only be specified once");
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("--latest requires a SemVer string (e.g. 0.2.2)");
                };
                latest = Some(val.clone());
            }
            "--release-json" => {
                if release_json.is_some() {
                    return usage_err("--release-json may only be specified once");
                }
                i += 1;
                let Some(val) = args.get(i) else {
                    return usage_err("--release-json requires a file path or '-' for stdin");
                };
                release_json = Some(val.clone());
            }
            "--no-prompt" => no_prompt = true,
            "--json" => as_json = true,
            flag => return usage_err(&format!("unknown flag '{flag}' for update")),
        }
        i += 1;
    }

    if latest.is_some() && release_json.is_some() {
        return usage_err("cannot combine --latest and --release-json");
    }

    let mut live_checked = false;
    let report_res = if let Some(ref src) = release_json {
        let raw_json = if src == "-" {
            if io::stdin().is_terminal() {
                return usage_err(
                    "--release-json - requires piped stdin (refusing to block on interactive TTY)",
                );
            }
            let mut bytes = Vec::new();
            let mut limited = io::stdin().take(update::MAX_RELEASE_JSON_BYTES + 1);
            if let Err(e) = limited.read_to_end(&mut bytes) {
                return handle_err(&SafetyError::runtime(format!(
                    "cannot read release JSON from stdin: {e}"
                )));
            }
            if bytes.len() as u64 > update::MAX_RELEASE_JSON_BYTES {
                return handle_err(&SafetyError::new(
                    "safety block: stdin release JSON exceeds 1 MiB limit",
                ));
            }
            match String::from_utf8(bytes) {
                Ok(s) => s,
                Err(_) => {
                    return handle_err(&SafetyError::new(
                        "safety block: stdin release JSON must be valid UTF-8",
                    ));
                }
            }
        } else {
            match update::read_release_json_file(std::path::Path::new(src)) {
                Ok(s) => s,
                Err(e) => return handle_err(&e),
            }
        };
        match update::extract_latest_from_release_json(&raw_json) {
            Ok((ver, url)) => update::build_update_report(Some(&ver), url),
            Err(e) => Err(e),
        }
    } else if latest.is_none()
        && !as_json
        && !no_prompt
        && io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && io::stderr().is_terminal()
    {
        update::cleanup_stale_backup_exe();
        eprintln!("Checking latest rustport release from GitHub...");
        match update::fetch_latest_release_live() {
            Ok((ver, url)) => {
                live_checked = true;
                update::build_update_report(Some(&ver), url)
            }
            Err(e) => {
                eprintln!(
                    "note: live release check unavailable ({}); showing offline update info.",
                    e.message
                );
                update::build_update_report(None, None)
            }
        }
    } else {
        update::build_update_report(latest.as_deref(), None)
    };

    match report_res {
        Ok(report) => {
            if as_json {
                return write_stdout(&report.to_json());
            }
            if should_prompt_update(
                report.update_available,
                no_prompt,
                release_json.as_deref(),
                || {
                    (
                        io::stdin().is_terminal(),
                        io::stdout().is_terminal(),
                        io::stderr().is_terminal(),
                    )
                },
            ) {
                let code = write_stdout(&ui::highlight_human_output(
                    &report.to_human_header(),
                    ui::Style::stdout(),
                ));
                if code != ExitCode::SUCCESS {
                    return code;
                }
                let latest_ver = report.latest_version.as_deref().unwrap_or("latest");
                return match update::prompt_confirm_update(&report.current_version, latest_ver) {
                    Ok(true) => {
                        if !live_checked {
                            return write_stdout(&ui::highlight_human_output(
                                &report.format_upgrade_instructions(),
                                ui::Style::stdout(),
                            ));
                        }
                        eprintln!(
                            "Upgrading rustport to v{latest_ver} via `cargo install --locked --force`..."
                        );
                        match update::execute_safe_auto_upgrade(latest_ver) {
                            Ok(outcome) => {
                                let mut out = format!("rustport upgraded to v{}.\n", outcome.upgraded_to);
                                if let Some(note) = outcome.backup_note {
                                    out.push_str(&format!("  note: {note}\n"));
                                }
                                if outcome.refresh_succeeded {
                                    out.push_str("\nAutomatic post-upgrade refresh (`rustport setup --refresh`):\n");
                                    out.push_str(&outcome.refresh_output);
                                    if !no_prompt
                                        && !as_json
                                        && io::stdin().is_terminal()
                                        && io::stderr().is_terminal()
                                        && update::has_actionable_external_outdated(
                                            &outcome.installed_exe,
                                        )
                                    {
                                        // Flush refresh summary BEFORE prompting on stderr so the user
                                        // sees which bundles are external_outdated before confirming.
                                        let _ = write_stdout(&ui::highlight_human_output(&out, ui::Style::stdout()));
                                        out.clear();
                                        match update::prompt_confirm_local_plugin_refresh() {
                                            Ok(true) => {
                                                let (_, ok, local_out) =
                                                    update::run_post_upgrade_local_plugin_refresh(
                                                        &outcome.installed_exe,
                                                    );
                                                if ok {
                                                    out.push_str("\nLocal plugin bundle refresh (`rustport setup --refresh --update-local-plugins`):\n");
                                                    out.push_str(&local_out);
                                                } else {
                                                    let detail = if local_out.trim().is_empty() {
                                                        "exited with an error"
                                                    } else {
                                                        local_out.trim()
                                                    };
                                                    out.push_str(&format!(
                                                        "\nwarning: local plugin refresh did not complete: {detail}\n"
                                                    ));
                                                }
                                            }
                                            Ok(false) => {}
                                            Err(e) => {
                                                eprintln!("warning: local plugin refresh skipped: {e}");
                                            }
                                        }
                                    }
                                } else {
                                    let reason = if outcome.refresh_ran {
                                        "exited with an error"
                                    } else {
                                        "could not be invoked"
                                    };
                                    out.push_str(&format!(
                                        "\nwarning: binary upgraded, but automatic `rustport setup --refresh` {reason}.\n"
                                    ));
                                    if !outcome.refresh_output.trim().is_empty() {
                                        out.push_str(&format!(
                                            "  details: {}\n",
                                            outcome.refresh_output.trim()
                                        ));
                                    }
                                    out.push_str("  Run `rustport setup --refresh` manually to sync installed agent plugins and MCP snippets.\n");
                                }
                                if out.is_empty() {
                                    ExitCode::SUCCESS
                                } else {
                                    write_stdout(&ui::highlight_human_output(&out, ui::Style::stdout()))
                                }
                            }
                            Err(e) => handle_err(&e),
                        }
                    }
                    Ok(false) => write_stdout(&format!(
                        "Update skipped (staying on v{}).\n",
                        report.current_version
                    )),
                    Err(e) => handle_err(&e),
                };
            }
            write_stdout(&ui::highlight_human_output(
                &report.to_human(),
                ui::Style::stdout(),
            ))
        }
        Err(e) => handle_err(&e),
    }
}

fn cmd_completions(args: &[String]) -> ExitCode {
    match args {
        [flag] if matches!(flag.as_str(), "-h" | "--help") => print_help(),
        [shell] => match completions::completion_script(shell) {
            Some(script) => write_stdout(&script),
            None => usage_err(&format!(
                "unknown shell '{shell}' (expected bash|zsh|fish|powershell)"
            )),
        },
        [] => usage_err("completions requires a shell <bash|zsh|fish|powershell>"),
        _ => usage_err("completions takes exactly one shell argument"),
    }
}

fn cmd_doctor(args: &[String]) -> ExitCode {
    let mut as_json = false;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return print_help(),
            "--json" => as_json = true,
            flag => return usage_err(&format!("unknown flag '{flag}' for doctor")),
        }
    }
    let report = doctor::run_doctor();
    let code = if as_json {
        write_stdout(&format!("{}\n", report.to_json()))
    } else {
        write_stdout(&report.format_human())
    };
    if report.all_passed() {
        code
    } else {
        ExitCode::from(1)
    }
}

fn run_interactive_setup_flow(
    scope: setup::SetupScope,
    dry_run: bool,
    force: bool,
    marker_config_dir: Option<&std::path::Path>,
) -> ExitCode {
    let scope_root = setup::resolve_scope_root(scope);
    let detected = scope_root
        .as_deref()
        .map(|p| setup::detect_installed_agents(scope, p))
        .unwrap_or_default();
    let choice = match setup::prompt_setup_wizard(scope, &detected) {
        Ok(v) => v,
        Err(e) => return handle_err(&e),
    };
    if !dry_run {
        if let Some(dir) = marker_config_dir {
            if let Err(e) = setup::mark_onboarding_seen(dir) {
                eprintln!("warning: could not save onboarding marker: {}", e.message);
            }
        }
    }
    let Some((targets, components, install_mode)) = choice else {
        let mut err = io::stderr().lock();
        let _ = err
            .write_all(b"Setup skipped. Run `rustport setup` anytime.\n")
            .and_then(|_| err.flush());
        return ExitCode::SUCCESS;
    };
    match setup::run_setup_with_mode(
        &targets,
        scope,
        components,
        install_mode,
        dry_run,
        force,
        None,
        scope_root.as_deref(),
    ) {
        Ok(report) => {
            let mut err = io::stderr().lock();
            let _ = err
                .write_all(report.to_human().as_bytes())
                .and_then(|_| err.flush());
            ExitCode::SUCCESS
        }
        Err(e) => handle_err(&e),
    }
}

fn maybe_run_bare_first_run_setup() -> Option<ExitCode> {
    let config_dir = setup::resolve_config_dir()?;
    let marker_exists = setup::has_onboarding_seen(&config_dir);
    let disabled = setup::onboarding_disabled_by_env();
    let should = setup::should_auto_setup_bare_command(marker_exists, disabled, || {
        io::stdin().is_terminal() && io::stderr().is_terminal()
    });
    if !should {
        return None;
    }
    let code = run_interactive_setup_flow(
        setup::SetupScope::Project,
        false,
        false,
        Some(&config_dir),
    );
    if code == ExitCode::SUCCESS {
        let mut err = io::stderr().lock();
        let _ = err
            .write_all(b"Run `rustport --help` to see available commands.\n")
            .and_then(|_| err.flush());
    }
    Some(code)
}

fn maybe_run_first_run_onboarding(cmd: &str, args: &[String]) {
    let Some(config_dir) = setup::resolve_config_dir() else {
        return;
    };
    let marker_exists = setup::has_onboarding_seen(&config_dir);
    let disabled = setup::onboarding_disabled_by_env();
    let should = setup::should_prompt_onboarding(cmd, args, marker_exists, disabled, || {
        io::stdin().is_terminal() && io::stderr().is_terminal()
    });
    if !should {
        return;
    }
    let accepted = match setup::prompt_onboarding() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("warning: onboarding prompt skipped: {}", e.message);
            return;
        }
    };
    if let Err(e) = setup::mark_onboarding_seen(&config_dir) {
        eprintln!("warning: could not save onboarding marker: {}", e.message);
    }
    if accepted {
        let _ = run_interactive_setup_flow(setup::SetupScope::Project, false, false, None);
    }
}

fn cmd_setup(args: &[String]) -> ExitCode {
    let mut agent_specs: Vec<String> = Vec::new();
    let mut all_agents = false;
    let mut scope = setup::SetupScope::Project;
    let mut opt_mcp: Option<bool> = None;
    let mut opt_plugin: Option<bool> = None;
    let mut skip_mcp = false;
    let mut skip_plugin = false;
    let mut opt_copy = false;
    let mut opt_symlink = false;
    let mut refresh = false;
    let mut update_local_plugins = false;
    let mut explicit_global = false;
    let mut list_only = false;
    let mut assume_yes = false;
    let mut no_prompt = false;
    let mut dry_run = false;
    let mut force = false;
    let mut as_json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return print_help(),
            "-a" | "--agent" => match next_val(args, &mut i, "--agent") {
                Ok(v) => agent_specs.push(v.to_string()),
                Err(code) => return code,
            },
            "--all" => all_agents = true,
            "-g" | "--global" => {
                scope = setup::SetupScope::Global;
                explicit_global = true;
            }
            "--mcp" => opt_mcp = Some(true),
            "--skip-mcp" => skip_mcp = true,
            "--plugin" => opt_plugin = Some(true),
            "--skip-plugin" => skip_plugin = true,
            "--copy" => opt_copy = true,
            "--symlink" => opt_symlink = true,
            "--refresh" => refresh = true,
            "--update-local-plugins" => update_local_plugins = true,
            "-l" | "--list" => list_only = true,
            "-y" | "--yes" => assume_yes = true,
            "--no-prompt" => no_prompt = true,
            "--dry-run" => dry_run = true,
            "--force" => force = true,
            "--json" => as_json = true,
            flag => return usage_err(&format!("unknown flag '{flag}' for setup")),
        }
        i += 1;
    }

    if opt_mcp == Some(true) && skip_mcp {
        return usage_err("cannot combine --mcp and --skip-mcp");
    }
    if opt_plugin == Some(true) && skip_plugin {
        return usage_err("cannot combine --plugin and --skip-plugin");
    }
    if opt_copy && opt_symlink {
        return usage_err("cannot combine --copy and --symlink");
    }
    if skip_plugin && (opt_copy || opt_symlink) {
        return usage_err("cannot combine --skip-plugin with --copy or --symlink");
    }
    let install_mode = if opt_symlink {
        setup::SkillInstallMode::Symlink
    } else {
        setup::SkillInstallMode::Copy
    };

    if update_local_plugins && !refresh {
        return usage_err("--update-local-plugins requires --refresh");
    }
    if refresh && list_only {
        return usage_err(
            "--refresh scans already-installed plugins/MCP snippets and cannot be combined with --list, --copy, --symlink, --all, or --agent",
        );
    }

    let scope_root = setup::resolve_scope_root(scope);
    if list_only {
        let Some(root) = scope_root.as_deref() else {
            return handle_err(&SafetyError::runtime(
                "could not resolve a safe directory for --list",
            ));
        };
        return write_stdout(&setup::format_agent_list(scope, root, as_json));
    }

    let components = if opt_mcp.is_some() || opt_plugin.is_some() {
        setup::SetupComponents {
            mcp: opt_mcp.unwrap_or(false) && !skip_mcp,
            plugin: opt_plugin.unwrap_or(false) && !skip_plugin,
        }
    } else {
        setup::SetupComponents {
            mcp: !skip_mcp,
            plugin: !skip_plugin,
        }
    };
    if !components.plugin && (opt_copy || opt_symlink) {
        return usage_err(
            "--copy and --symlink require plugin installation (add --plugin or omit --mcp)",
        );
    }

    if refresh {
        if opt_copy || opt_symlink || all_agents || !agent_specs.is_empty() || force {
            return usage_err(
                "--refresh scans already-installed plugins/MCP snippets and cannot be combined with --list, --copy, --symlink, --all, --agent, or --force",
            );
        }
        if components.is_empty() {
            return usage_err("both MCP and plugin refresh were skipped; nothing to refresh");
        }
        let scopes: &[setup::SetupScope] = if explicit_global {
            &[setup::SetupScope::Global]
        } else {
            &[setup::SetupScope::Project, setup::SetupScope::Global]
        };
        return match setup::run_setup_refresh_with_options(
            scopes,
            components,
            dry_run,
            update_local_plugins,
        ) {
            Ok(report) => {
                if as_json {
                    write_stdout(&report.to_json())
                } else {
                    write_stdout(&report.to_human())
                }
            }
            Err(e) => handle_err(&e),
        };
    }

    let interactive_allowed = !assume_yes
        && !no_prompt
        && !dry_run
        && !as_json
        && !all_agents
        && agent_specs.is_empty()
        && opt_mcp.is_none()
        && opt_plugin.is_none()
        && !skip_mcp
        && !skip_plugin
        && !opt_copy
        && !opt_symlink
        && io::stdin().is_terminal()
        && io::stderr().is_terminal();

    if interactive_allowed {
        let marker_dir = setup::resolve_config_dir();
        return run_interactive_setup_flow(scope, dry_run, force, marker_dir.as_deref());
    }

    if components.is_empty() {
        return usage_err("both MCP and plugin setup were skipped; nothing to install");
    }

    let targets = if all_agents || agent_specs.is_empty() {
        match setup::AgentTarget::parse("all") {
            Ok(t) => t,
            Err(e) => return handle_err(&e),
        }
    } else {
        let joined = agent_specs.join(",");
        match setup::AgentTarget::parse(&joined) {
            Ok(t) => t,
            Err(e) => return handle_err(&e),
        }
    };

    match setup::run_setup_with_mode(
        &targets,
        scope,
        components,
        install_mode,
        dry_run,
        force,
        None,
        scope_root.as_deref(),
    ) {
        Ok(report) => {
            if !dry_run {
                if let Some(marker_dir) = setup::resolve_config_dir() {
                    if let Err(e) = setup::mark_onboarding_seen(&marker_dir) {
                        eprintln!("warning: could not save onboarding marker: {}", e.message);
                    }
                }
            }
            if as_json {
                write_stdout(&report.to_json())
            } else {
                write_stdout(&report.to_human())
            }
        }
        Err(e) => handle_err(&e),
    }
}

fn cmd_mcp(args: &[String]) -> ExitCode {
    match args {
        [] => ExitCode::from(mcp::run_mcp_stdio() as u8),
        [flag] if matches!(flag.as_str(), "-h" | "--help") => print_help(),
        _ => usage_err("mcp takes no arguments (stdio JSON-RPC server)"),
    }
}

fn usage_err(msg: &str) -> ExitCode {
    let st = ui::Style::stderr();
    eprintln!("{} {msg}", st.err("error:"));
    if let Some(hint) = ui::actionable_hint(msg) {
        eprintln!("{} {hint}", st.info("hint:"));
    }
    ExitCode::from(2)
}

fn should_prompt_update<F: FnOnce() -> (bool, bool, bool)>(
    update_available: bool,
    no_prompt: bool,
    release_json: Option<&str>,
    probe_tty: F,
) -> bool {
    if !update_available || no_prompt || release_json == Some("-") {
        return false;
    }
    let (stdin_tty, stdout_tty, stderr_tty) = probe_tty();
    stdin_tty && stdout_tty && stderr_tty
}

fn handle_err(err: &SafetyError) -> ExitCode {
    let st = ui::Style::stderr();
    match err.kind {
        ErrorKind::Safety => {
            eprintln!("{} {}", st.err("safety/error:"), err.message);
            if let Some(hint) = ui::actionable_hint(&err.message) {
                eprintln!("{} {hint}", st.info("hint:"));
            }
            ExitCode::from(2)
        }
        ErrorKind::Runtime => {
            eprintln!("{} {}", st.err("error:"), err.message);
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::should_prompt_update;

    #[test]
    fn should_prompt_update_matrix() {
        let panic_probe = || -> (bool, bool, bool) { panic!("is_terminal should short-circuit") };
        assert!(should_prompt_update(true, false, None, || (true, true, true)));
        assert!(should_prompt_update(true, false, Some("release.json"), || (true, true, true)));
        assert!(!should_prompt_update(false, false, None, panic_probe));
        assert!(!should_prompt_update(true, true, None, panic_probe));
        assert!(!should_prompt_update(true, false, Some("-"), panic_probe));
        assert!(!should_prompt_update(true, false, None, || (false, true, true)));
        assert!(!should_prompt_update(true, false, None, || (true, false, true)));
        assert!(!should_prompt_update(true, false, None, || (true, true, false)));
    }
}
