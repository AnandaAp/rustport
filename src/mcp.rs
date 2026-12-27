//! MCP (Model Context Protocol) server mode: `rustport mcp`.
//!
//! Stdio JSON-RPC 2.0, hand-rolled on the crate's own JSON parser, zero
//! dependencies. Exposes scan/frameworks/doctor/convert/port as MCP tools
//! so coding agents can call rustport natively instead of shelling out.
//!
//! Safety: `port` defaults to dry-run; a real write requires both
//! `dry_run: false` and `confirm: true`. All other guardrails (source
//! read-only, output validation, symlink skips) are the same as the CLI.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use crate::config;
use crate::doctor;
use crate::frameworks::{self, HtmlTarget};
use crate::html_convert;
use crate::json::{self, Value};
use crate::jsx_convert;
use crate::porter::{self, PortOptions};
use crate::safety::SafetyLimits;
use crate::scanner;
use crate::sfc_convert::{self, SfcFormat};
use crate::update;
use crate::verify;

/// Bounded request line length (convert inputs are capped at 8 MiB, plus
/// JSON escaping overhead).
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
const MAX_CONVERT_INPUT_BYTES: usize = 8 * 1024 * 1024;
/// Hard cumulative byte cap on MCP tool output payloads (32 KiB).
pub const MAX_MCP_TOOL_OUTPUT_BYTES: usize = 32 * 1024;
/// Cap on JSON-RPC batch size so one line cannot amplify into
/// unbounded tool executions.
const MAX_BATCH_ITEMS: usize = 64;
const MAX_PATH_CHARS: usize = 4096;
const MAX_ID_CHARS: usize = 256;
const MAX_ERROR_ECHO_CHARS: usize = 128;
const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &[
    "2024-11-05",
    "2025-03-26",
    "2025-06-18",
    "2025-11-25",
];

/// Run the MCP server on stdin/stdout until EOF. Returns the exit code.
pub fn run_mcp_stdio() -> i32 {
    let stdin = std::io::stdin();
    let mut reader = stdin.lock();
    let stdout = std::io::stdout();
    let mut writer = stdout.lock();
    loop {
        let mut line = Vec::new();
        match read_bounded_line(&mut reader, &mut line) {
            Ok(0) => return 0, // EOF
            Ok(_) => {}
            Err(_) => return 1,
        }
        let text = String::from_utf8_lossy(&line).into_owned();
        if text.trim().is_empty() {
            continue;
        }
        if let Some(response) = handle_message(&text) {
            if writer.write_all(response.as_bytes()).is_err()
                || writer.write_all(b"\n").is_err()
                || writer.flush().is_err()
            {
                return 1;
            }
        }
    }
}

/// Read one line, consuming (and flagging) input past the cap so a hostile
/// or broken client cannot exhaust memory. Overlong lines yield a marker
/// that `handle_message` turns into a parse error.
fn read_bounded_line(reader: &mut impl BufRead, out: &mut Vec<u8>) -> std::io::Result<usize> {
    let mut total = 0usize;
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            return Ok(total);
        }
        let (chunk, consumed, done) = match buf.iter().position(|&b| b == b'\n') {
            Some(idx) => (&buf[..idx], idx + 1, true),
            None => (buf, buf.len(), false),
        };
        total += consumed;
        if out.len() <= MAX_LINE_BYTES {
            let room = MAX_LINE_BYTES + 1 - out.len().min(MAX_LINE_BYTES + 1);
            out.extend_from_slice(&chunk[..chunk.len().min(room)]);
        }
        reader.consume(consumed);
        if done {
            return Ok(total);
        }
    }
}

/// Handle one JSON-RPC message; None means no reply (notification).
pub fn handle_message(text: &str) -> Option<String> {
    if text.len() > MAX_LINE_BYTES {
        return Some(error_response(
            Value::Null,
            -32700,
            "parse error: request line exceeds size limit",
        ));
    }
    let parsed = match json::parse(text) {
        Ok(v) => v,
        Err(e) => {
            return Some(error_response(
                Value::Null,
                -32700,
                &format!("parse error: {e}"),
            ));
        }
    };
    match parsed {
        Value::Array(items) => {
            if items.is_empty() {
                return Some(error_response(
                    Value::Null,
                    -32600,
                    "invalid request: empty batch",
                ));
            }
            if items.len() > MAX_BATCH_ITEMS {
                return Some(error_response(
                    Value::Null,
                    -32600,
                    "invalid request: batch too large",
                ));
            }
            let responses: Vec<String> = items.iter().filter_map(handle_request).collect();
            if responses.is_empty() {
                None
            } else {
                Some(format!("[{}]", responses.join(",")))
            }
        }
        other => handle_request(&other),
    }
}

fn is_valid_rpc_id(id: &Value) -> bool {
    match id {
        Value::Null => true,
        Value::Number(n) => n.is_finite(),
        Value::String(s) => s.len() <= MAX_ID_CHARS && !s.chars().any(|c| c.is_control()),
        _ => false,
    }
}

fn truncate_for_error(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_control() {
            continue;
        }
        if out.chars().count() >= MAX_ERROR_ECHO_CHARS {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

fn handle_request(request: &Value) -> Option<String> {
    if !matches!(request, Value::Object(_)) {
        return Some(error_response(
            Value::Null,
            -32600,
            "invalid request: expected JSON object",
        ));
    }
    let raw_id = request.get("id").cloned();
    if let Some(ref id_val) = raw_id {
        if !is_valid_rpc_id(id_val) {
            return Some(error_response(
                Value::Null,
                -32600,
                "invalid request: id must be string (<=256 chars), number, or null",
            ));
        }
    }
    if request.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") {
        return Some(error_response(
            raw_id.unwrap_or(Value::Null),
            -32600,
            "invalid request: jsonrpc must be \"2.0\"",
        ));
    }
    let method = request.get("method").and_then(|m| m.as_str());
    let (id, method) = match (raw_id, method) {
        (Some(id), Some(method)) => (id, method.to_string()),
        (None, Some(_)) => return None, // notification: never reply
        (Some(id), None) => {
            return Some(error_response(id, -32600, "invalid request: missing method"));
        }
        (None, None) => {
            return Some(error_response(
                Value::Null,
                -32600,
                "invalid request: missing method",
            ));
        }
    };
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    match method.as_str() {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or(DEFAULT_PROTOCOL_VERSION);
            let protocol = if SUPPORTED_PROTOCOL_VERSIONS.contains(&requested) {
                requested
            } else {
                DEFAULT_PROTOCOL_VERSION
            };
            Some(result_response(
                id,
                Value::Object(vec![
                    (
                        "protocolVersion".into(),
                        Value::String(protocol.to_string()),
                    ),
                    (
                        "capabilities".into(),
                        Value::Object(vec![
                            (
                                "tools".into(),
                                Value::Object(vec![("listChanged".into(), Value::Bool(false))]),
                            ),
                            (
                                "prompts".into(),
                                Value::Object(vec![("listChanged".into(), Value::Bool(false))]),
                            ),
                        ]),
                    ),
                    (
                        "serverInfo".into(),
                        Value::Object(vec![
                            ("name".into(), Value::String("rustport".into())),
                            (
                                "version".into(),
                                Value::String(env!("CARGO_PKG_VERSION").into()),
                            ),
                        ]),
                    ),
                ]),
            ))
        }
        "ping" => Some(result_response(id, Value::Object(vec![]))),
        "tools/list" => Some(result_response(
            id,
            Value::Object(vec![("tools".into(), tools_list())]),
        )),
        "tools/call" => Some(result_response(id, call_tool(&params))),
        "prompts/list" => Some(result_response(
            id,
            Value::Object(vec![("prompts".into(), prompts_list())]),
        )),
        "prompts/get" => match get_prompt(&params) {
            Ok(result) => Some(result_response(id, result)),
            Err(msg) => Some(error_response(id, -32602, &msg)),
        },
        other => Some(error_response(
            id,
            -32601,
            &format!("method not found: {}", truncate_for_error(other)),
        )),
    }
}

fn result_response(id: Value, result: Value) -> String {
    Value::Object(vec![
        ("jsonrpc".into(), Value::String("2.0".into())),
        ("id".into(), id),
        ("result".into(), result),
    ])
    .to_json()
}

fn error_response(id: Value, code: i64, message: &str) -> String {
    Value::Object(vec![
        ("jsonrpc".into(), Value::String("2.0".into())),
        ("id".into(), id),
        (
            "error".into(),
            Value::Object(vec![
                ("code".into(), Value::Number(code as f64)),
                ("message".into(), Value::String(message.to_string())),
            ]),
        ),
    ])
    .to_json()
}

fn set_or_insert_field(fields: &mut Vec<(String, Value)>, key: &str, val: Value) {
    if let Some((_, existing)) = fields.iter_mut().find(|(k, _)| k == key) {
        *existing = val;
    } else {
        fields.push((key.to_string(), val));
    }
}

fn serialize_object_fields(fields: &mut Vec<(String, Value)>) -> String {
    let taken = std::mem::take(fields);
    let obj = Value::Object(taken);
    let out = obj.to_json();
    if let Value::Object(orig) = obj {
        *fields = orig;
    }
    out
}

/// Deterministically cap MCP tool outputs to [`MAX_MCP_TOOL_OUTPUT_BYTES`] (32 KiB).
/// For JSON payloads, compacts or truncates array fields from the tail and
/// records `output_truncated: true` and `truncated_files_count` in both text
/// and `structuredContent`.
fn enforce_mcp_output_cap(text: String) -> (String, Option<Value>) {
    if let Ok(parsed) = json::parse(&text) {
        let mut structured = match parsed {
            Value::Object(mut fields)
                if !fields.iter().any(|(k, _)| k == "schema_version") =>
            {
                fields.insert(0, ("schema_version".into(), Value::Number(1.0)));
                Value::Object(fields)
            }
            other => other,
        };
        if text.len() <= MAX_MCP_TOOL_OUTPUT_BYTES {
            return (text, Some(structured));
        }
        // Normalize oversized non-object JSON (e.g. arrays/strings) into a bounded JSON object.
        if !matches!(structured, Value::Object(_)) {
            let mut fields = match structured {
                Value::Array(items) => vec![
                    ("schema_version".into(), Value::Number(1.0)),
                    ("items".into(), Value::Array(items)),
                ],
                other => vec![
                    ("schema_version".into(), Value::Number(1.0)),
                    ("value".into(), other),
                ],
            };
            structured = Value::Object(std::mem::take(&mut fields));
        }
        if let Value::Object(ref mut fields) = structured {
            let mut truncated_count: usize = 0;
            // Deterministic per-file and diagnostic array truncation priority order.
            let priority_arrays = [
                "other_files",
                "code_files",
                "asset_files",
                "css_files",
                "html_files",
                "jsx_files",
                "sfc_files",
                "written_files",
                "skipped_files",
                "skipped_with_reason",
                "pending",
                "unclassified",
                "converted_modules",
                "preexisting_modules",
                "lowering_losses",
                "unmapped_components",
                "placeholders",
                "next_batch",
                "warnings",
                "items",
            ];
            let mut serialized = serialize_object_fields(fields);
            if serialized.len() <= MAX_MCP_TOOL_OUTPUT_BYTES {
                return (serialized, Some(structured));
            }
            set_or_insert_field(fields, "output_truncated", Value::Bool(true));
            set_or_insert_field(fields, "truncated_files_count", Value::Number(0.0));
            serialized = serialize_object_fields(fields);
            for key in priority_arrays {
                if serialized.len() <= MAX_MCP_TOOL_OUTPUT_BYTES {
                    break;
                }
                if let Some(pos) = fields.iter().position(|(k, _)| k == key) {
                    loop {
                        let dropped = match &mut fields[pos].1 {
                            Value::Array(items) if !items.is_empty() => {
                                let drop_n = if items.len() > 32 { items.len() / 2 } else { 1 };
                                let new_len = items.len().saturating_sub(drop_n);
                                let d = items.len() - new_len;
                                items.truncate(new_len);
                                d
                            }
                            _ => 0,
                        };
                        if dropped == 0 {
                            break;
                        }
                        truncated_count = truncated_count.saturating_add(dropped);
                        set_or_insert_field(
                            fields,
                            "truncated_files_count",
                            Value::Number(truncated_count as f64),
                        );
                        serialized = serialize_object_fields(fields);
                        if serialized.len() <= MAX_MCP_TOOL_OUTPUT_BYTES {
                            break;
                        }
                    }
                }
            }
            // Fallback: trim any remaining arrays in key order if still above 32 KiB.
            if serialized.len() > MAX_MCP_TOOL_OUTPUT_BYTES {
                let array_keys: Vec<String> = fields
                    .iter()
                    .filter_map(|(k, v)| match v {
                        Value::Array(a) if !a.is_empty() => Some(k.clone()),
                        _ => None,
                    })
                    .collect();
                for key in array_keys {
                    if serialized.len() <= MAX_MCP_TOOL_OUTPUT_BYTES {
                        break;
                    }
                    if let Some((_, Value::Array(items))) =
                        fields.iter_mut().find(|(k, _)| k == &key)
                    {
                        truncated_count = truncated_count.saturating_add(items.len());
                        items.clear();
                    }
                    set_or_insert_field(
                        fields,
                        "truncated_files_count",
                        Value::Number(truncated_count as f64),
                    );
                    serialized = serialize_object_fields(fields);
                }
            }
            if serialized.len() > MAX_MCP_TOOL_OUTPUT_BYTES {
                if let Some((_, Value::String(code_val))) =
                    fields.iter_mut().find(|(k, _)| k == "code")
                {
                    const CODE_TRAILER: &str =
                        "\n// ... truncated by rustport MCP 32 KiB output cap";
                    let original = std::mem::take(code_val);
                    set_or_insert_field(fields, "output_truncated", Value::Bool(true));
                    let mut hi = original.len();
                    let mut lo = 0usize;
                    let mut best_end = 0usize;
                    while lo <= hi {
                        let mid_raw = lo + (hi - lo) / 2;
                        let mut mid = mid_raw;
                        while mid > 0 && !original.is_char_boundary(mid) {
                            mid -= 1;
                        }
                        let mut candidate = String::with_capacity(mid + CODE_TRAILER.len());
                        candidate.push_str(&original[..mid]);
                        candidate.push_str(CODE_TRAILER);
                        if let Some((_, Value::String(slot))) =
                            fields.iter_mut().find(|(k, _)| k == "code")
                        {
                            *slot = candidate;
                        }
                        let cand_len = serialize_object_fields(fields).len();
                        if cand_len <= MAX_MCP_TOOL_OUTPUT_BYTES {
                            best_end = mid;
                            lo = mid_raw.saturating_add(1);
                        } else if mid_raw == 0 {
                            break;
                        } else {
                            hi = mid_raw - 1;
                        }
                    }
                    let mut final_code = String::with_capacity(best_end + CODE_TRAILER.len());
                    final_code.push_str(&original[..best_end]);
                    final_code.push_str(CODE_TRAILER);
                    if let Some((_, Value::String(slot))) =
                        fields.iter_mut().find(|(k, _)| k == "code")
                    {
                        *slot = final_code;
                    }
                    serialized = serialize_object_fields(fields);
                }
            }
            if serialized.len() > MAX_MCP_TOOL_OUTPUT_BYTES {
                let summary = Value::Object(vec![
                    ("schema_version".into(), Value::Number(1.0)),
                    ("output_truncated".into(), Value::Bool(true)),
                    (
                        "truncated_files_count".into(),
                        Value::Number(truncated_count as f64),
                    ),
                    (
                        "note".into(),
                        Value::String(
                            "MCP tool output exceeded 32 KiB cap and was summarized".into(),
                        ),
                    ),
                ]);
                let s = summary.to_json();
                return (s, Some(summary));
            }
            return (serialized, Some(structured));
        }
    }
    if text.len() <= MAX_MCP_TOOL_OUTPUT_BYTES {
        return (text, None);
    }
    const TRAILER: &str = "\n// ... truncated by rustport MCP 32 KiB output cap\n";
    let budget = MAX_MCP_TOOL_OUTPUT_BYTES.saturating_sub(TRAILER.len());
    let mut end = budget.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end + TRAILER.len());
    out.push_str(&text[..end]);
    out.push_str(TRAILER);
    (out, None)
}

fn tool_result(text: String, is_error: bool) -> Value {
    let (capped_text, structured_opt) = enforce_mcp_output_cap(text);
    let mut pairs = vec![(
        "content".into(),
        Value::Array(vec![Value::Object(vec![
            ("type".into(), Value::String("text".into())),
            ("text".into(), Value::String(capped_text)),
        ])]),
    )];
    if let Some(structured) = structured_opt {
        pairs.push(("structuredContent".into(), structured));
    }
    pairs.push(("isError".into(), Value::Bool(is_error)));
    Value::Object(pairs)
}

fn tool_error(message: String) -> Value {
    tool_result(message, true)
}

fn prompts_list() -> Value {
    let arg = |name: &str, desc: &str, required: bool| {
        Value::Object(vec![
            ("name".into(), Value::String(name.into())),
            ("description".into(), Value::String(desc.into())),
            ("required".into(), Value::Bool(required)),
        ])
    };
    let prompt = |name: &str, desc: &str, args: Vec<Value>| {
        Value::Object(vec![
            ("name".into(), Value::String(name.into())),
            ("description".into(), Value::String(desc.into())),
            ("arguments".into(), Value::Array(args)),
        ])
    };
    Value::Array(vec![
        prompt(
            "port-project",
            "Dry-run-first workflow to scan a source project, choose a Rust framework, preview the scaffold, and port safely.",
            vec![
                arg("source", "Path to the source project directory (strictly read-only)", true),
                arg("output", "Path to the target Rust output directory (must not overlap source)", true),
                arg("framework", "Optional target Rust framework id (e.g. dioxus, leptos, yew, tauri, axum)", false),
                arg("only", "Optional glob pattern to scope UI conversion (e.g. src/pages/**/*.tsx)", false),
            ],
        ),
        prompt(
            "continue-port",
            "Inspect PORTING_STATE.json via status, select the next batch of pending/skipped files, and resume porting safely.",
            vec![
                arg("source", "Path to the original source project directory (read-only)", true),
                arg("output", "Path to the existing ported output directory containing PORTING_STATE.json", true),
                arg("framework", "Optional Rust framework id (verified against PORTING_STATE.json)", false),
                arg("limit", "Optional max files to inspect in next_batch (1..=100, default 10)", false),
            ],
        ),
    ])
}

fn prompt_arg_str<'a>(args: &'a Value, name: &str) -> Result<Option<&'a str>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("invalid params: prompt argument '{name}' must be a string")),
    }
}

fn get_prompt(params: &Value) -> Result<Value, String> {
    if !matches!(params, Value::Object(_)) {
        return Err("invalid params: prompts/get requires a params object".into());
    }
    let name = match params.get("name").and_then(|v| v.as_str()) {
        Some(n) => n,
        None => return Err("invalid params: prompts/get requires a prompt 'name'".into()),
    };
    let args = match params.get("arguments") {
        None | Some(Value::Null) => Value::Object(vec![]),
        Some(v @ Value::Object(_)) => v.clone(),
        Some(_) => return Err("invalid params: prompt 'arguments' must be an object".into()),
    };
    let allowed: &[&str] = match name {
        "port-project" => &["source", "output", "framework", "only"],
        "continue-port" => &["source", "output", "framework", "limit"],
        other => {
            return Err(format!(
                "invalid params: unknown prompt '{}'",
                truncate_for_error(other)
            ));
        }
    };
    if let Value::Object(pairs) = &args {
        for (k, _) in pairs {
            if !allowed.contains(&k.as_str()) {
                return Err(format!(
                    "invalid params: unknown argument '{}' for prompt '{name}'",
                    truncate_for_error(k)
                ));
            }
        }
    }

    let source = prompt_arg_str(&args, "source")?
        .ok_or_else(|| format!("invalid params: prompt '{name}' requires 'source'"))?;
    let output = prompt_arg_str(&args, "output")?
        .ok_or_else(|| format!("invalid params: prompt '{name}' requires 'output'"))?;
    check_path_arg(source).map_err(|e| format!("invalid params: {e}"))?;
    check_path_arg(output).map_err(|e| format!("invalid params: {e}"))?;
    let reject_prompt_breakout = |label: &str, val: &str| -> Result<(), String> {
        if val.chars().any(|c| matches!(c, '`' | '"' | '\'') || c.is_control()) {
            return Err(format!(
                "invalid params: prompt argument '{label}' must not contain quotes, backticks, or control characters"
            ));
        }
        Ok(())
    };
    reject_prompt_breakout("source", source)?;
    reject_prompt_breakout("output", output)?;

    let framework = match prompt_arg_str(&args, "framework")? {
        Some(fw) if !fw.trim().is_empty() => {
            let info = frameworks::find(fw).ok_or_else(|| {
                format!(
                    "invalid params: unknown framework '{}'",
                    truncate_for_error(fw)
                )
            })?;
            Some(info.id)
        }
        _ => None,
    };

    let (description, text) = match name {
        "port-project" => {
            let only = match prompt_arg_str(&args, "only")? {
                Some(pat) if !pat.trim().is_empty() => {
                    reject_prompt_breakout("only", pat)?;
                    config::validate_exclude_pattern(pat)
                        .map_err(|e| format!("invalid params: invalid 'only' pattern ({e})"))?;
                    Some(pat)
                }
                _ => None,
            };
            let fw_step = match framework {
                Some(id) => format!("Use target framework `{id}`."),
                None => "Call the `frameworks` tool and pick the best-fit Rust framework for the scanned stack, then confirm with the user.".to_string(),
            };
            let only_note = match only {
                Some(pat) => format!(" Scope UI conversion with `only: [{}]`.", json::escape(pat)),
                None => String::new(),
            };
            let src_json = json::escape(source);
            let body = format!(
                "Port the project at `{source}` into `{output}` using `rustport` MCP tools with a strict dry-run-first workflow:\n\
                 1. Call `scan` with `{{\"source\": {src_json}}}` (strictly read-only).\n\
                 2. {fw_step}\n\
                 3. Preview the port first by calling `port` with `dry_run: true` (source: `{source}`, output: `{output}`).{only_note}\n\
                 4. Summarize the dry-run plan (converted modules, routes, styles, skipped files) and ask the user for explicit confirmation before calling `port` with `dry_run: false` and `confirm: true`.\n\
                 5. After writing, call `status` on `{output}` to verify progress and inspect `next_batch`."
            );
            (
                "Dry-run-first workflow to scan and port a project safely with rustport.",
                body,
            )
        }
        "continue-port" => {
            let limit = match prompt_arg_str(&args, "limit")? {
                Some(raw) if !raw.trim().is_empty() => {
                    let n = raw.trim().parse::<usize>().map_err(|_| {
                        format!(
                            "invalid params: 'limit' must be an integer between 1 and {}",
                            porter::MAX_STATUS_BATCH_LIMIT
                        )
                    })?;
                    if !(1..=porter::MAX_STATUS_BATCH_LIMIT).contains(&n) {
                        return Err(format!(
                            "invalid params: 'limit' must be between 1 and {}",
                            porter::MAX_STATUS_BATCH_LIMIT
                        ));
                    }
                    n
                }
                _ => porter::DEFAULT_STATUS_BATCH_LIMIT,
            };
            let fw_note = match framework {
                Some(id) => format!(" Expected framework: `{id}` (verify it matches `PORTING_STATE.json`)."),
                None => " Read the target framework from the `status` result.".to_string(),
            };
            let out_json = json::escape(output);
            let body = format!(
                "Continue the in-progress `rustport` migration from `{source}` into `{output}`:\n\
                 1. Call `status` with `{{\"output\": {out_json}, \"limit\": {limit}}}` to inspect `counts`, `skipped_with_reason`, and `next_batch`.{fw_note}\n\
                 2. Preview the next incremental batch by calling `port` with `resume: true`, `dry_run: true`, and `only` / `file` scoped to items from `next_batch`.\n\
                 3. Show the dry-run diff/plan (`already_done`, `retried`, `newly_converted`) and ask for explicit confirmation before calling `port` with `resume: true`, `dry_run: false`, and `confirm: true`.\n\
                 4. Re-run `status` on `{output}` to confirm updated progress."
            );
            (
                "Incremental resume workflow using status and dry-run-first selective porting.",
                body,
            )
        }
        _ => unreachable!(),
    };

    Ok(Value::Object(vec![
        ("description".into(), Value::String(description.into())),
        (
            "messages".into(),
            Value::Array(vec![Value::Object(vec![
                ("role".into(), Value::String("user".into())),
                (
                    "content".into(),
                    Value::Object(vec![
                        ("type".into(), Value::String("text".into())),
                        ("text".into(), Value::String(text)),
                    ]),
                ),
            ])]),
        ),
    ]))
}

fn tools_list() -> Value {
    let schema = |props: Vec<(&str, &str, &str)>, required: &[&str]| {
        let properties: Vec<(String, Value)> = props
            .into_iter()
            .map(|(name, ty, desc)| {
                (
                    name.to_string(),
                    Value::Object(vec![
                        ("type".into(), Value::String(ty.into())),
                        ("description".into(), Value::String(desc.into())),
                    ]),
                )
            })
            .collect();
        Value::Object(vec![
            ("type".into(), Value::String("object".into())),
            ("properties".into(), Value::Object(properties)),
            (
                "required".into(),
                Value::Array(
                    required
                        .iter()
                        .map(|r| Value::String(r.to_string()))
                        .collect(),
                ),
            ),
            ("additionalProperties".into(), Value::Bool(false)),
        ])
    };
    let tool = |name: &str, desc: &str, input_schema: Value| {
        Value::Object(vec![
            ("name".into(), Value::String(name.into())),
            ("description".into(), Value::String(desc.into())),
            ("inputSchema".into(), input_schema),
        ])
    };
    Value::Array(vec![
        tool(
            "scan",
            "Scan a project directory read-only: detected stacks, file classification, accounting. Returns JSON.",
            schema(
                vec![
                    ("source", "string", "Path to the source project directory"),
                    ("no_config", "boolean", "Ignore rustport.toml config (default false)"),
                ],
                &["source"],
            ),
        ),
        tool(
            "frameworks",
            "List target Rust frameworks with descriptions, pros, and cons. Returns JSON.",
            schema(vec![], &[]),
        ),
        tool(
            "doctor",
            "Run rustport self-checks (catalog, safety guardrails). Returns JSON.",
            schema(vec![], &[]),
        ),
        tool(
            "convert_html",
            "Convert HTML source text to Rust UI code (dioxus/leptos/yew/egui/iced/slint). Returns JSON {schema_version, framework, mode, code, warnings}.",
            schema(
                vec![
                    ("input", "string", "HTML source text"),
                    ("framework", "string", "dioxus (default), leptos, yew, egui, iced, or slint"),
                    ("component", "string", "Component name (default ConvertedPage)"),
                    ("mode", "string", "component (default) or snippet (inner macro block for web targets; no-op with warning on desktop GUI targets)"),
                    ("interactive", "boolean", "Inject compiling click-handler stubs on unwired web <button> elements (default false; no-op with warning on desktop GUI targets)"),
                    ("known_classes", "array", "Optional list of known CSS class names (max 1024 entries, <=128 chars each) to flag undefined classes in warnings"),
                ],
                &["input"],
            ),
        ),
        tool(
            "convert_jsx",
            "Convert JSX/TSX source text to a Rust UI component (dioxus/leptos/yew), mapping useState, handlers, lists, and conditionals.",
            schema(
                vec![
                    ("input", "string", "JSX/TSX source text"),
                    ("framework", "string", "dioxus (default), leptos, or yew"),
                    ("component", "string", "Component name (default ConvertedPage)"),
                ],
                &["input"],
            ),
        ),
        tool(
            "convert_sfc",
            "Convert a Vue/Svelte/Astro single-file component to a Rust UI component (dioxus/leptos/yew).",
            schema(
                vec![
                    ("input", "string", "SFC source text"),
                    ("framework", "string", "dioxus (default), leptos, or yew"),
                    ("kind", "string", "vue (default), svelte, or astro"),
                    ("component", "string", "Component name (default ConvertedPage)"),
                ],
                &["input"],
            ),
        ),
        tool(
            "port",
            "Port a project to a Rust framework scaffold. Dry-run by default; a real write requires dry_run=false AND confirm=true. Returns JSON report.",
            schema(
                vec![
                    ("source", "string", "Path to the source project directory (read-only)"),
                    ("output", "string", "Path to the output directory"),
                    ("framework", "string", "Target framework id (see frameworks tool); may come from rustport.toml"),
                    ("dry_run", "boolean", "Preview only, no writes (default true)"),
                    ("confirm", "boolean", "Must be true together with dry_run=false to write files"),
                    ("copy_assets", "boolean", "Copy CSS and static assets (default false)"),
                    ("workspace", "boolean", "Scaffold a multi-crate Cargo workspace when monorepo members are detected (default false)"),
                    ("resume", "boolean", "Resume from existing PORTING_STATE.json (default false)"),
                    ("no_config", "boolean", "Ignore rustport.toml config (default false)"),
                    ("only", "array", "Optional list of glob patterns to restrict UI conversion (e.g. ['src/pages/**/*.tsx'])"),
                    ("file", "string", "Optional single relative file path to convert selectively"),
                ],
                &["source", "output"],
            ),
        ),
        tool(
            "status",
            "Inspect PORTING_STATE.json in a ported output directory (read-only, symlink-safe) and return progress counts plus the next batch of files to port.",
            schema(
                vec![
                    ("output", "string", "Path to the ported output directory containing PORTING_STATE.json"),
                    ("limit", "integer", "Maximum files to include in next_batch (1..=100, default 10)"),
                ],
                &["output"],
            ),
        ),
        tool(
            "verify",
            "Audit a ported output directory against PORTING_STATE.json and PORTING_MANIFEST.json (read-only, symlink-safe), detecting missing modules/assets, orphaned files in src/converted/, manifest drift, and remaining {{rustport: ...}} placeholders. Returns JSON (schema_version: 1); audit drift is reported via passed=false with isError=false so agents can inspect structured findings.",
            schema(
                vec![
                    ("output", "string", "Path to the ported output directory containing PORTING_STATE.json"),
                    ("limit", "integer", "Maximum findings per category (1..=500, default 50)"),
                ],
                &["output"],
            ),
        ),
        tool(
            "update",
            "Check rustport version status (std-only, offline-safe). Pass latest_version or release_json (from GitHub Releases or crates.io API) to compare against the installed version, or call with {} for release API URLs and upgrade commands. When update_available is true, ask the user to confirm (Yes / No) before running `cargo install rustport --locked --force` (or prebuilt download + SHA256SUMS.txt verification), refreshing local plugin files if installed, and verifying `rustport --version`.",
            schema(
                vec![
                    ("latest_version", "string", "Optional latest SemVer string to compare against the installed version (e.g. '0.2.2' or 'v0.2.2')"),
                    ("release_json", "string", "Optional raw JSON response from GitHub Releases API or crates.io API (max 1 MiB)"),
                ],
                &[],
            ),
        ),
    ])
}

fn req_str<'a>(args: &'a Value, name: &str) -> Result<&'a str, String> {
    match args.get(name) {
        Some(Value::String(s)) => Ok(s),
        Some(_) => Err(format!("argument '{name}' must be a string")),
        None => Err(format!("missing required argument '{name}'")),
    }
}

fn opt_str<'a>(args: &'a Value, name: &str) -> Result<Option<&'a str>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("argument '{name}' must be a string")),
    }
}

fn opt_bool(args: &Value, name: &str, default: bool) -> Result<bool, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("argument '{name}' must be a boolean")),
    }
}

fn opt_usize_range(
    args: &Value,
    name: &str,
    default: usize,
    min: usize,
    max: usize,
) -> Result<usize, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Number(n)) if n.is_finite() && *n >= (min as f64) && *n <= (max as f64) && n.fract() == 0.0 => {
            Ok(*n as usize)
        }
        Some(_) => Err(format!(
            "argument '{name}' must be an integer between {min} and {max}"
        )),
    }
}

fn html_target(args: &Value) -> Result<HtmlTarget, String> {
    match opt_str(args, "framework")?.unwrap_or("dioxus") {
        "dioxus" => Ok(HtmlTarget::DioxusRsx),
        "leptos" => Ok(HtmlTarget::LeptosView),
        "yew" => Ok(HtmlTarget::YewHtml),
        other => Err(format!(
            "framework must be dioxus, leptos, or yew (got '{other}')"
        )),
    }
}

fn check_path_arg(path: &str) -> Result<(), String> {
    if path.trim().is_empty()
        || path.len() > MAX_PATH_CHARS
        || path.chars().any(|c| c.is_control())
    {
        return Err("path argument must be non-empty, <=4096 chars, and free of control characters".into());
    }
    Ok(())
}

fn allowed_args_for_tool(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "scan" => Some(&["source", "no_config"]),
        "frameworks" | "doctor" => Some(&[]),
        "convert_html" => Some(&["input", "framework", "component", "mode", "interactive", "known_classes"]),
        "convert_jsx" => Some(&["input", "framework", "component"]),
        "convert_sfc" => Some(&["input", "framework", "component", "kind"]),
        "port" => Some(&[
            "source",
            "output",
            "framework",
            "dry_run",
            "confirm",
            "copy_assets",
            "workspace",
            "resume",
            "no_config",
            "only",
            "file",
        ]),
        "status" => Some(&["output", "limit"]),
        "verify" => Some(&["output", "limit"]),
        "update" => Some(&["latest_version", "release_json"]),
        _ => None,
    }
}

fn call_tool(params: &Value) -> Value {
    let name = match params.get("name").and_then(|n| n.as_str()) {
        Some(n) => n.to_string(),
        None => return tool_error("tools/call requires a tool 'name'".into()),
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or(Value::Object(vec![]));
    // Reject unknown arguments: a misspelled or injected flag-like
    // argument (force, dryrun, ...) must never be silently ignored.
    let Some(allowed) = allowed_args_for_tool(name.as_str()) else {
        return tool_error(format!("unknown tool '{}'", truncate_for_error(&name)));
    };
    if let Value::Object(pairs) = &args {
        for (key, _) in pairs {
            if !allowed.contains(&key.as_str()) {
                return tool_error(format!(
                    "unknown argument '{}' for tool '{name}'",
                    truncate_for_error(key)
                ));
            }
        }
    } else {
        return tool_error("tool arguments must be an object".into());
    }
    let outcome: Result<(String, bool), String> = (|| {
        match name.as_str() {
            "scan" => {
                let source = req_str(&args, "source")?;
                check_path_arg(source)?;
                let source_path = PathBuf::from(source);
                let canon = crate::safety::validate_source_dir(&source_path)
                    .map_err(|e| e.message)?;
                let cfg = config::load_config(&canon, opt_bool(&args, "no_config", false)?)
                    .map_err(|e| e.message)?;
                let limits = SafetyLimits {
                    max_files: cfg.max_files.unwrap_or(SafetyLimits::default().max_files),
                    ..SafetyLimits::default()
                };
                limits.validate().map_err(|e| e.message)?;
                let scan = scanner::scan_project_with_config(
                    &source_path,
                    &limits,
                    &cfg.exclude,
                    &cfg.warnings,
                )
                .map_err(|e| e.message)?;
                Ok((scan.to_json(), false))
            }
            "frameworks" => Ok((frameworks::render_json(), false)),
            "doctor" => {
                let report = doctor::run_doctor();
                let is_error = !report.all_passed();
                Ok((report.to_json(), is_error))
            }
            "convert_html" => {
                let input = req_str(&args, "input")?;
                if input.len() > MAX_CONVERT_INPUT_BYTES {
                    return Err("input exceeds 8 MiB convert limit".into());
                }
                let fw_raw = opt_str(&args, "framework")?.unwrap_or("dioxus");
                let fw_lower = fw_raw.to_ascii_lowercase();
                let native_gui = crate::gui_emit::NativeGuiTarget::from_framework_id(&fw_lower);
                let web_target = match fw_lower.as_str() {
                    "dioxus" => Some(HtmlTarget::DioxusRsx),
                    "leptos" => Some(HtmlTarget::LeptosView),
                    "yew" => Some(HtmlTarget::YewHtml),
                    _ if native_gui.is_some() => None,
                    _ => {
                        return Err(format!(
                            "framework must be dioxus, leptos, yew, egui, iced, or slint (got '{}')",
                            truncate_for_error(fw_raw)
                        ));
                    }
                };
                let component = opt_str(&args, "component")?.unwrap_or("ConvertedPage");
                crate::safety::validate_component_name(component).map_err(|e| e.message)?;
                let mode_raw = opt_str(&args, "mode")?.unwrap_or("component");
                let mode = html_convert::ConvertHtmlMode::parse(mode_raw).ok_or_else(|| {
                    format!(
                        "mode must be 'component' or 'snippet' (got '{}')",
                        truncate_for_error(mode_raw)
                    )
                })?;
                let interactive = opt_bool(&args, "interactive", false)?;
                let known_classes = match args.get("known_classes") {
                    None | Some(Value::Null) => None,
                    Some(Value::Array(items)) => {
                        if items.len() > html_convert::MAX_KNOWN_CLASSES {
                            return Err(format!(
                                "known_classes exceeds maximum of {} entries (got {})",
                                html_convert::MAX_KNOWN_CLASSES,
                                items.len()
                            ));
                        }
                        let mut list = Vec::with_capacity(items.len());
                        for item in items {
                            let Some(s) = item.as_str() else {
                                return Err("known_classes must contain only strings".into());
                            };
                            let trimmed = s.trim();
                            if trimmed.is_empty()
                                || trimmed.chars().count() > html_convert::MAX_KNOWN_CLASS_CHARS
                                || trimmed
                                    .chars()
                                    .any(|c| crate::safety::is_control_or_bidi(c) || c == '\u{2060}')
                            {
                                return Err(format!(
                                    "known_classes entries must be non-empty, <={} chars, and free of control or BiDi characters",
                                    html_convert::MAX_KNOWN_CLASS_CHARS
                                ));
                            }
                            list.push(trimmed.to_string());
                        }
                        Some(list)
                    }
                    Some(_) => return Err("argument 'known_classes' must be an array of strings".into()),
                };

                let mut warnings: Vec<String> = Vec::new();
                let code = if let Some(gui_target) = native_gui {
                    if mode == html_convert::ConvertHtmlMode::Snippet {
                        warnings.push(format!(
                            "mode 'snippet' is a no-op for desktop GUI target '{fw_lower}'; emitted full module"
                        ));
                    }
                    if interactive {
                        warnings.push(format!(
                            "interactive=true is a no-op for desktop GUI target '{fw_lower}'; native GUI emitter lowers interactions automatically"
                        ));
                    }
                    let doc = crate::gui_ir::lower_html(
                        input,
                        "input.html",
                        component,
                        &crate::tailwind::CustomTokenMap::default(),
                    );
                    for comment in doc.losses.format_file_comments() {
                        if warnings.len() >= html_convert::MAX_HTML_WARNINGS {
                            break;
                        }
                        let cleaned = comment
                            .trim_start_matches("// ")
                            .trim_start_matches("TODO(rustport): ")
                            .trim()
                            .to_string();
                        if !cleaned.is_empty() {
                            warnings.push(format!("lowering_loss: {cleaned}"));
                        }
                    }
                    for w in html_convert::analyze_html_warnings(input, known_classes.as_deref()) {
                        if warnings.len() >= html_convert::MAX_HTML_WARNINGS {
                            break;
                        }
                        warnings.push(w);
                    }
                    crate::gui_emit::emit_gui_module(&doc, gui_target)
                } else {
                    warnings = html_convert::analyze_html_warnings(input, known_classes.as_deref());
                    html_convert::convert_html_with_options(
                        input,
                        web_target.expect("web target resolved above"),
                        component,
                        html_convert::ConvertHtmlOptions { mode, interactive },
                    )
                };
                warnings.truncate(html_convert::MAX_HTML_WARNINGS);
                let envelope = format!(
                    "{{\n  \"schema_version\": 1,\n  \"framework\": {},\n  \"mode\": {},\n  \"code\": {},\n  \"warnings\": {}\n}}\n",
                    json::escape(&fw_lower),
                    json::escape(mode.as_str()),
                    json::escape(&code),
                    json::string_array(&warnings),
                );
                Ok((envelope, false))
            }
            "convert_jsx" | "convert_sfc" => {
                let input = req_str(&args, "input")?;
                if input.len() > MAX_CONVERT_INPUT_BYTES {
                    return Err("input exceeds 8 MiB convert limit".into());
                }
                let target = html_target(&args)?;
                let component = opt_str(&args, "component")?.unwrap_or("ConvertedPage");
                crate::safety::validate_component_name(component).map_err(|e| e.message)?;
                let code = match name.as_str() {
                    "convert_jsx" => jsx_convert::convert_jsx(input, target, component),
                    _ => {
                        let kind = opt_str(&args, "kind")?.unwrap_or("vue");
                        let format = SfcFormat::parse(kind).ok_or_else(|| {
                            format!("kind must be vue, svelte, or astro (got '{kind}')")
                        })?;
                        sfc_convert::convert_sfc(input, format, target, component)
                    }
                };
                Ok((code, false))
            }
            "update" => {
                let latest_ver = opt_str(&args, "latest_version")?;
                let release_json = opt_str(&args, "release_json")?;
                if latest_ver.is_some() && release_json.is_some() {
                    return Err("cannot pass both 'latest_version' and 'release_json'".into());
                }
                let report = if let Some(raw) = release_json {
                    let (ver, url) = update::extract_latest_from_release_json(raw)
                        .map_err(|e| e.message)?;
                    update::build_update_report(Some(&ver), url).map_err(|e| e.message)?
                } else {
                    update::build_update_report(latest_ver, None).map_err(|e| e.message)?
                };
                Ok((report.to_json(), false))
            }
            "status" => {
                let output = req_str(&args, "output")?;
                check_path_arg(output)?;
                let limit = opt_usize_range(
                    &args,
                    "limit",
                    porter::DEFAULT_STATUS_BATCH_LIMIT,
                    1,
                    porter::MAX_STATUS_BATCH_LIMIT,
                )?;
                let status = porter::read_port_status(&PathBuf::from(output), limit)
                    .map_err(|e| e.message)?;
                Ok((status.to_json(), false))
            }
            "verify" => {
                let output = req_str(&args, "output")?;
                check_path_arg(output)?;
                let limit = opt_usize_range(
                    &args,
                    "limit",
                    verify::DEFAULT_VERIFY_LIMIT,
                    1,
                    verify::MAX_VERIFY_LIMIT,
                )?;
                let report = verify::verify_port_output(&PathBuf::from(output), limit)
                    .map_err(|e| e.message)?;
                Ok((report.to_json(), false))
            }
            "port" => {
                let source = req_str(&args, "source")?.to_string();
                let output = req_str(&args, "output")?.to_string();
                check_path_arg(&source)?;
                check_path_arg(&output)?;
                let canon = crate::safety::validate_source_dir(&PathBuf::from(&source))
                    .map_err(|e| e.message)?;
                let cfg = config::load_config(&canon, opt_bool(&args, "no_config", false)?)
                    .map_err(|e| e.message)?;
                let cli_framework_explicit = opt_str(&args, "framework")?.is_some();
                let framework_id = match opt_str(&args, "framework")? {
                    Some(id) => id.to_string(),
                    None => cfg.framework.clone().ok_or(
                        "missing required argument 'framework' (and no framework in rustport.toml)",
                    )?,
                };
                let dry_run = opt_bool(&args, "dry_run", true)?;
                let confirm = opt_bool(&args, "confirm", false)?;
                if !dry_run && !confirm {
                    return Err(
                        "refusing to write: port requires dry_run=false AND confirm=true for a real write; run with dry_run=true (default) to preview first"
                            .into(),
                    );
                }
                let fw = frameworks::find(&framework_id).ok_or_else(|| {
                    format!("unknown framework '{framework_id}' (see frameworks tool)")
                })?;
                let limits = SafetyLimits {
                    dry_run,
                    max_files: cfg.max_files.unwrap_or(SafetyLimits::default().max_files),
                    ..SafetyLimits::default()
                };
                limits.validate().map_err(|e| e.message)?;
                let copy_assets = match args.get("copy_assets") {
                    None | Some(Value::Null) => cfg.copy_assets.unwrap_or(false),
                    _ => opt_bool(&args, "copy_assets", false)?,
                };
                let opts = PortOptions {
                    source: PathBuf::from(source),
                    output: PathBuf::from(output),
                    copy_assets,
                    files_only: false,
                    resume: opt_bool(&args, "resume", false)?,
                    exclude: cfg.exclude.clone(),
                    warnings: cfg.warnings.clone(),
                    limits,
                };
                let mut only: Vec<String> = Vec::new();
                if let Some(val) = args.get("only") {
                    match val {
                        Value::Null => {}
                        Value::Array(items) => {
                            if items.len() > porter::MAX_ONLY_PATTERNS {
                                return Err(format!(
                                    "argument 'only' exceeds maximum of {} patterns",
                                    porter::MAX_ONLY_PATTERNS
                                ));
                            }
                            for item in items {
                                match item {
                                    Value::String(s) => only.push(s.clone()),
                                    _ => return Err("argument 'only' must contain only strings".into()),
                                }
                            }
                        }
                        _ => return Err("argument 'only' must be an array of strings".into()),
                    }
                }
                if let Some(f) = opt_str(&args, "file")? {
                    only.push(f.to_string());
                }
                let workspace_arg = match args.get("workspace") {
                    None | Some(Value::Null) => None,
                    _ => Some(opt_bool(&args, "workspace", false)?),
                };
                let report = porter::run_port_with_config(&opts, fw, &only, &cfg, workspace_arg, cli_framework_explicit)
                    .map_err(|e| e.message)?;
                Ok((report.to_json(), false))
            }
            other => Err(format!("unknown tool '{other}'")),
        }
    })();
    match outcome {
        Ok((text, is_error)) => tool_result(text, is_error),
        Err(message) => tool_error(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(text: &str) -> Value {
        let response = handle_message(text).expect("response expected");
        json::parse(&response).expect("valid JSON response")
    }

    #[test]
    fn initialize_ping_and_unknown_method() {
        let init = call(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        );
        let result = init.get("result").unwrap();
        assert_eq!(result.get("protocolVersion").unwrap().as_str(), Some("2025-03-26"));
        assert_eq!(
            result.get("serverInfo").unwrap().get("name").unwrap().as_str(),
            Some("rustport")
        );
        assert!(result.get("capabilities").unwrap().get("tools").is_some());

        let ping = call(r#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#);
        assert!(ping.get("result").is_some());

        let unknown = call(r#"{"jsonrpc":"2.0","id":2,"method":"nope/nope"}"#);
        assert_eq!(
            unknown.get("error").unwrap().get("code"),
            Some(&Value::Number(-32601.0))
        );

        // Notifications never get a reply.
        assert!(handle_message(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
    }

    #[test]
    fn malformed_input_is_parse_error_not_panic() {
        for bad in ["not json", "{", "", "[1,2", "{\"id\":1}"] {
            if bad.is_empty() {
                continue;
            }
            let resp = call(bad);
            assert!(resp.get("error").is_some(), "{bad}: {resp:?}");
        }
        let parse_err = call("not json");
        assert_eq!(
            parse_err.get("error").unwrap().get("code"),
            Some(&Value::Number(-32700.0))
        );
    }

    #[test]
    fn tools_list_and_convert_call() {
        let list = call(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
        let tools = match list.get("result").unwrap().get("tools").unwrap() {
            Value::Array(t) => t.clone(),
            _ => panic!("tools array"),
        };
        assert_eq!(tools.len(), 10);
        assert!(tools.iter().any(|t| t.get("name").unwrap().as_str() == Some("port")));
        assert!(tools.iter().any(|t| t.get("name").unwrap().as_str() == Some("verify")));

        let conv = call(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"convert_jsx","arguments":{"input":"const A = () => <p>hi</p>;","framework":"leptos"}}}"#,
        );
        let result = conv.get("result").unwrap();
        assert_eq!(result.get("isError"), Some(&Value::Bool(false)));
        let text = match result.get("content").unwrap() {
            Value::Array(items) => items[0].get("text").unwrap().as_str().unwrap().to_string(),
            _ => panic!("content array"),
        };
        assert!(text.contains("view!"), "{text}");

        let bad = call(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"convert_jsx","arguments":{"framework":"leptos"}}}"#,
        );
        assert_eq!(
            bad.get("result").unwrap().get("isError"),
            Some(&Value::Bool(true))
        );
    }

    #[test]
    fn structured_content_carries_schema_version() {
        let resp = call(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"frameworks","arguments":{}}}"#,
        );
        let structured = resp
            .get("result")
            .unwrap()
            .get("structuredContent")
            .expect("structuredContent present");
        assert_eq!(
            structured.get("schema_version"),
            Some(&Value::Number(1.0)),
            "{structured:?}"
        );
        assert!(structured.get("frameworks").is_some());
    }

    #[test]
    fn port_write_requires_confirm() {
        let tmp = std::env::temp_dir();
        let src = tmp.to_string_lossy().replace('\\', "\\\\");
        let out = tmp.join("rustport-mcp-out").to_string_lossy().replace('\\', "\\\\");
        let req = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"port","arguments":{{"source":"{src}","output":"{out}","framework":"dioxus","dry_run":false}}}}}}"#
        );
        let resp = call(&req);
        let result = resp.get("result").unwrap();
        assert_eq!(result.get("isError"), Some(&Value::Bool(true)));
        let text = match result.get("content").unwrap() {
            Value::Array(items) => items[0].get("text").unwrap().as_str().unwrap().to_string(),
            _ => panic!("content array"),
        };
        assert!(text.contains("confirm=true"), "{text}");
    }

    #[test]
    fn batch_cap_and_unknown_arguments_rejected() {
        let batch = format!("[{}]", vec![r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#; 65].join(","));
        let resp = call(&batch);
        assert!(resp.get("error").is_some(), "{resp:?}");
        // Injected/unknown port argument must not be silently ignored.
        let tmp = std::env::temp_dir();
        let src = tmp.to_string_lossy().replace('\\', "\\\\");
        let out = tmp.join("rustport-mcp-out").to_string_lossy().replace('\\', "\\\\");
        let req = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"port","arguments":{{"source":"{src}","output":"{out}","framework":"dioxus","force":true}}}}}}"#
        );
        let resp = call(&req);
        let result = resp.get("result").unwrap();
        assert_eq!(result.get("isError"), Some(&Value::Bool(true)));
        // Duplicate keys are a parse error, not first-wins ambiguity.
        let resp = call(r#"{"jsonrpc":"2.0","id":1,"id":2,"method":"ping"}"#);
        assert_eq!(
            resp.get("error").unwrap().get("code"),
            Some(&Value::Number(-32700.0))
        );
    }

    #[test]
    fn hardens_rpc_envelope_protocol_negotiation_and_error_reflection() {
        // Empty batch must return -32600 per JSON-RPC 2.0.
        let empty_batch = call("[]");
        assert_eq!(
            empty_batch.get("error").unwrap().get("code"),
            Some(&Value::Number(-32600.0))
        );

        // Non-object request or wrong jsonrpc version rejected with -32600.
        let bad_ver = call(r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#);
        assert_eq!(
            bad_ver.get("error").unwrap().get("code"),
            Some(&Value::Number(-32600.0))
        );

        // Object/Array/oversized id must be rejected without echoing the payload.
        let obj_id = call(r#"{"jsonrpc":"2.0","id":{"evil":true},"method":"ping"}"#);
        assert_eq!(
            obj_id.get("error").unwrap().get("code"),
            Some(&Value::Number(-32600.0))
        );
        assert_eq!(obj_id.get("id"), Some(&Value::Null));

        // Unknown protocolVersion must negotiate back to default, never echo arbitrary string.
        let init = call(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"9999-evil-payload"}}"#,
        );
        assert_eq!(
            init.get("result")
                .unwrap()
                .get("protocolVersion")
                .unwrap()
                .as_str(),
            Some(DEFAULT_PROTOCOL_VERSION)
        );

        // Unknown tool with args reports unknown tool (not unknown argument) and truncates echo.
        let long_name = "x".repeat(300);
        let req = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{long_name}","arguments":{{"a":1}}}}}}"#
        );
        let resp = call(&req);
        let msg = match resp.get("result").unwrap().get("content").unwrap() {
            Value::Array(items) => items[0].get("text").unwrap().as_str().unwrap().to_string(),
            _ => panic!("content array"),
        };
        assert!(msg.starts_with("unknown tool '"), "{msg}");
        assert!(msg.len() < 180, "reflected tool name must be truncated: {}", msg.len());

        // Whitespace-only path rejected.
        let empty_path = call(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"scan","arguments":{"source":"   "}}}"#,
        );
        assert_eq!(
            empty_path.get("result").unwrap().get("isError"),
            Some(&Value::Bool(true))
        );

        // tools/list advertises additionalProperties: false on every tool schema.
        let list = call(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
        if let Value::Array(tools) = list.get("result").unwrap().get("tools").unwrap() {
            for t in tools {
                assert_eq!(
                    t.get("inputSchema").unwrap().get("additionalProperties"),
                    Some(&Value::Bool(false))
                );
            }
        } else {
            panic!("expected tools array");
        }
    }

    #[test]
    fn status_tool_reads_porting_state_and_validates_limit() {
        let dir = std::path::PathBuf::from("target").join(format!(
            "rustport_mcp_status_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("PORTING_STATE.json"),
            r#"{"schema_version":1,"tool":"rustport","framework":"leptos","truncated":false,"converted_modules":["src/converted/page.rs"],"preexisting_modules":[],"module_sources":[{"module":"src/converted/page.rs","source":"src/page.svelte"}],"styles":[],"assets":[],"warnings":[],"pending":[{"path":"src/api.ts","status":"pending"},{"path":"src/store.ts","status":"pending"},{"path":"src/big.tsx","status":"skipped","reason":"over cap"}]}"#,
        )
        .unwrap();
        let out_str = dir.to_string_lossy().replace('\\', "/");

        // tools/list includes status with additionalProperties: false
        let list_reply = handle_message(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
        assert!(list_reply.contains("\"name\":\"status\""));

        // Valid status call with limit=2
        let req = format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"status","arguments":{{"output":"{out_str}","limit":2}}}}}}"#
        );
        let reply = handle_message(&req).unwrap();
        let v = json::parse(&reply).unwrap();
        let res = v.get("result").unwrap();
        assert_eq!(res.get("isError").and_then(|b| b.as_bool()), Some(false));
        let sc = res.get("structuredContent").unwrap();
        assert!(matches!(sc.get("schema_version"), Some(Value::Number(n)) if *n == 1.0));
        assert_eq!(sc.get("framework").and_then(|s| s.as_str()), Some("leptos"));
        assert!(matches!(sc.get("next_batch"), Some(Value::Array(a)) if a.len() == 2));

        // Non-integer / out-of-range limit rejected
        let bad_limit = format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"status","arguments":{{"output":"{out_str}","limit":1.5}}}}}}"#
        );
        let bad_reply = handle_message(&bad_limit).unwrap();
        let bv = json::parse(&bad_reply).unwrap();
        assert_eq!(
            bv.get("result").and_then(|r| r.get("isError")).and_then(|b| b.as_bool()),
            Some(true)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_tool_compares_versions_and_parses_release_json() {
        let offline = handle_message(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"update","arguments":{}}}"#,
        )
        .unwrap();
        let ov = json::parse(&offline).unwrap();
        let osc = ov.get("result").and_then(|r| r.get("structuredContent")).unwrap();
        assert!(matches!(osc.get("schema_version"), Some(Value::Number(n)) if *n == 1.0));
        assert_eq!(osc.get("status").and_then(|s| s.as_str()), Some("check_required"));

        let newer = handle_message(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"update","arguments":{"latest_version":"v9.9.9"}}}"#,
        )
        .unwrap();
        let nv = json::parse(&newer).unwrap();
        let nsc = nv.get("result").and_then(|r| r.get("structuredContent")).unwrap();
        assert_eq!(nsc.get("status").and_then(|s| s.as_str()), Some("update_available"));
        assert_eq!(nsc.get("update_available").and_then(|b| b.as_bool()), Some(true));

        let both = handle_message(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"update","arguments":{"latest_version":"1.0.0","release_json":"{}"}}}"#,
        )
        .unwrap();
        let bv = json::parse(&both).unwrap();
        assert_eq!(
            bv.get("result").and_then(|r| r.get("isError")).and_then(|b| b.as_bool()),
            Some(true)
        );
    }

    #[test]
    fn prompts_list_and_get_workflows_and_validation() {
        // initialize advertises prompts capability
        let init = handle_message(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
        assert!(init.contains("\"prompts\":{\"listChanged\":false}"));

        // prompts/list exposes port-project and continue-port
        let list = handle_message(r#"{"jsonrpc":"2.0","id":2,"method":"prompts/list"}"#).unwrap();
        let lv = json::parse(&list).unwrap();
        let prompts = match lv.get("result").and_then(|r| r.get("prompts")) {
            Some(Value::Array(a)) => a,
            _ => panic!("expected prompts array"),
        };
        assert_eq!(prompts.len(), 2);

        // prompts/get port-project renders dry-run-first instructions
        let p1 = handle_message(
            r#"{"jsonrpc":"2.0","id":3,"method":"prompts/get","params":{"name":"port-project","arguments":{"source":"./app","output":"./out","framework":"leptos","only":"src/pages/*.tsx"}}}"#,
        )
        .unwrap();
        let v1 = json::parse(&p1).unwrap();
        let msg1 = match v1.get("result").and_then(|r| r.get("messages")) {
            Some(Value::Array(a)) => a[0].get("content").and_then(|c| c.get("text")).and_then(|t| t.as_str()).unwrap(),
            _ => panic!("expected messages array"),
        };
        assert!(msg1.contains("dry_run: true"));
        assert!(msg1.contains("leptos"));
        assert!(msg1.contains("src/pages/*.tsx"));

        // prompts/get continue-port renders status + resume workflow
        let p2 = handle_message(
            r#"{"jsonrpc":"2.0","id":4,"method":"prompts/get","params":{"name":"continue-port","arguments":{"source":"./app","output":"./out","limit":"5"}}}"#,
        )
        .unwrap();
        assert!(p2.contains("limit") && p2.contains("5"));
        assert!(p2.contains("resume: true"));

        // Invalid cases return JSON-RPC -32602
        for bad_req in [
            r#"{"jsonrpc":"2.0","id":5,"method":"prompts/get","params":{"name":"unknown-prompt"}}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"prompts/get","params":{"name":"port-project","arguments":{"source":"./app"}}}"#,
            r#"{"jsonrpc":"2.0","id":7,"method":"prompts/get","params":{"name":"port-project","arguments":{"source":"./app","output":"./out","framework":"evil\n"}}}"#,
            r#"{"jsonrpc":"2.0","id":8,"method":"prompts/get","params":{"name":"port-project","arguments":{"source":"./app","output":"./out","only":"../secret"}}}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"prompts/get","params":{"name":"continue-port","arguments":{"source":"./app","output":"./out","limit":"0"}}}"#,
            r#"{"jsonrpc":"2.0","id":10,"method":"prompts/get","params":{"name":"continue-port","arguments":{"source":"./app","output":"./out","extra":"nope"}}}"#,
        ] {
            let reply = handle_message(bad_req).unwrap();
            let bv = json::parse(&reply).unwrap();
            assert!(
                matches!(bv.get("error").and_then(|e| e.get("code")), Some(Value::Number(n)) if *n == -32602.0),
                "expected -32602 for {bad_req}, got {reply}"
            );
        }
    }

    #[test]
    fn enforces_32kib_output_cap_with_deterministic_truncated_files_count() {
        // 1. Oversized JSON payload triggers deterministic per-file truncation <= 32 KiB.
        let mut files = Vec::new();
        for i in 0..800 {
            files.push(Value::String(format!(
                "src/pages/very_long_nested_directory_name/component_{i:04}.tsx"
            )));
        }
        let big_json = Value::Object(vec![
            ("schema_version".into(), Value::Number(1.0)),
            ("tool".into(), Value::String("rustport".into())),
            ("jsx_files".into(), Value::Array(files)),
            ("hook_todo_count".into(), Value::Number(3.0)),
        ])
        .to_json();
        assert!(big_json.len() > MAX_MCP_TOOL_OUTPUT_BYTES);

        let res = tool_result(big_json, false);
        let text = res
            .get("content")
            .and_then(|c| match c {
                Value::Array(a) => a.first(),
                _ => None,
            })
            .and_then(|item| item.get("text"))
            .and_then(|t| t.as_str())
            .expect("text content");
        assert!(
            text.len() <= MAX_MCP_TOOL_OUTPUT_BYTES,
            "capped JSON len {} > {}",
            text.len(),
            MAX_MCP_TOOL_OUTPUT_BYTES
        );
        let sc = res.get("structuredContent").expect("structuredContent");
        assert_eq!(sc.get("output_truncated"), Some(&Value::Bool(true)));
        let trunc_count = match sc.get("truncated_files_count") {
            Some(Value::Number(n)) => *n as usize,
            other => panic!("expected numeric truncated_files_count, got {other:?}"),
        };
        assert!(trunc_count > 0, "expected truncated_files_count > 0");
        assert_eq!(sc.get("hook_todo_count"), Some(&Value::Number(3.0)));

        // 2. Oversized plain text (e.g., convert_html output) truncates cleanly on UTF-8 boundary <= 32 KiB.
        let big_code = "<div>Halo 🌍</div>
".repeat(3000);
        assert!(big_code.len() > MAX_MCP_TOOL_OUTPUT_BYTES);
        let text_res = tool_result(big_code, false);
        let capped_code = text_res
            .get("content")
            .and_then(|c| match c {
                Value::Array(a) => a.first(),
                _ => None,
            })
            .and_then(|item| item.get("text"))
            .and_then(|t| t.as_str())
            .expect("capped text");
        assert!(capped_code.len() <= MAX_MCP_TOOL_OUTPUT_BYTES);
        assert!(capped_code.contains("truncated by rustport MCP 32 KiB output cap"));

        // 3. Pretty-printed JSON object > 32 KiB whose compact form fits stays valid JSON with structuredContent.
        let mut pretty = String::from("{\n  \"schema_version\": 1,\n  \"items\": [\n");
        for i in 0..900 {
            let comma = if i + 1 == 900 { "" } else { "," };
            pretty.push_str(&format!("                                        \"f{i}\"{comma}\n"));
        }
        pretty.push_str("  ]\n}\n");
        assert!(pretty.len() > MAX_MCP_TOOL_OUTPUT_BYTES);
        let pretty_res = tool_result(pretty, false);
        let pretty_text = pretty_res
            .get("content")
            .and_then(|c| match c { Value::Array(a) => a.first(), _ => None })
            .and_then(|item| item.get("text"))
            .and_then(|t| t.as_str())
            .expect("pretty text");
        assert!(pretty_text.len() <= MAX_MCP_TOOL_OUTPUT_BYTES);
        assert!(json::parse(pretty_text).is_ok(), "compacted JSON must remain valid");
        let pretty_sc = pretty_res.get("structuredContent").expect("structuredContent preserved");
        assert!(pretty_sc.get("output_truncated").is_none());

        // 4. Oversized non-object JSON array > 32 KiB stays valid JSON with structuredContent.
        let arr: Vec<Value> = (0..900)
            .map(|i| Value::String(format!("src/components/very_long_array_entry_{i:04}.tsx")))
            .collect();
        let big_arr = Value::Array(arr).to_json();
        assert!(big_arr.len() > MAX_MCP_TOOL_OUTPUT_BYTES);
        let arr_res = tool_result(big_arr, false);
        let arr_text = arr_res
            .get("content")
            .and_then(|c| match c { Value::Array(a) => a.first(), _ => None })
            .and_then(|item| item.get("text"))
            .and_then(|t| t.as_str())
            .expect("arr text");
        assert!(arr_text.len() <= MAX_MCP_TOOL_OUTPUT_BYTES);
        assert!(json::parse(arr_text).is_ok(), "capped JSON array must remain valid JSON");
        let arr_sc = arr_res.get("structuredContent").expect("array structuredContent");
        assert_eq!(arr_sc.get("output_truncated"), Some(&Value::Bool(true)));
    }

    #[test]
    fn tool_schemas_match_allowed_arguments() {
        let tools = match tools_list() {
            Value::Array(items) => items,
            other => panic!("expected tools array, got {other:?}"),
        };
        assert!(!tools.is_empty());
        for t in tools {
            let name = t
                .get("name")
                .and_then(Value::as_str)
                .expect("tool name");
            let allowed = allowed_args_for_tool(name)
                .unwrap_or_else(|| panic!("tool '{name}' missing from allowed_args_for_tool"));
            let props = t
                .get("inputSchema")
                .and_then(|s| s.get("properties"))
                .and_then(|p| match p {
                    Value::Object(entries) => Some(entries),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("tool '{name}' missing inputSchema.properties"));
            let mut schema_keys: Vec<&str> = props.iter().map(|(k, _)| k.as_str()).collect();
            let mut allowed_keys: Vec<&str> = allowed.to_vec();
            schema_keys.sort_unstable();
            allowed_keys.sort_unstable();
            assert_eq!(
                schema_keys, allowed_keys,
                "inputSchema.properties drifted from call_tool allowed args for tool '{name}'"
            );
        }
    }

    #[test]
    fn enforce_mcp_output_cap_truncates_unmapped_components_preserving_totals() {
        let mut unmapped = Vec::new();
        for i in 0..800 {
            unmapped.push(format!(
                "{{\"tag\": \"VeryLongCustomDesignSystemComponentName{i:04}\", \"count\": {}}}",
                1000 - i
            ));
        }
        let payload = format!(
            "{{\"schema_version\": 1, \"custom_mappings_applied\": {{\"components\": 12, \"attributes\": 5, \"gui_tags\": 3, \"total\": 20}}, \"unmapped_components\": [{}]}}",
            unmapped.join(", ")
        );
        assert!(payload.len() > MAX_MCP_TOOL_OUTPUT_BYTES);
        let (capped, structured) = enforce_mcp_output_cap(payload);
        assert!(capped.len() <= MAX_MCP_TOOL_OUTPUT_BYTES);
        let val = structured.expect("structured JSON");
        assert_eq!(val.get("output_truncated"), Some(&Value::Bool(true)));
        let applied = val.get("custom_mappings_applied").expect("totals preserved");
        assert_eq!(applied.get("total"), Some(&Value::Number(20.0)));
    }

    #[test]
    fn mcp_convert_html_supports_desktop_targets_envelope_warnings_and_known_classes_cap() {
        let sidebar = r#"<aside class="nada-sidebar blur-md"><nav><button class="sb-item active" type="button">Home</button></nav><div class="sb-footer">v1</div></aside>"#;

        // 1. Desktop GUI targets (egui, iced, slint) with snippet + interactive no-op warnings
        for (fw, expected_snippet) in [
            ("egui", "egui::Button::new(\"Home\")"),
            ("iced", "button("),
            ("slint", "export component Sidebar"),
        ] {
            let req = format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"convert_html","arguments":{{"input":{},"framework":"{fw}","component":"Sidebar","mode":"snippet","interactive":true,"known_classes":["nada-sidebar","sb-item"]}}}}}}"#,
                json::escape(sidebar)
            );
            let resp = handle_message(&req).expect("response");
            let parsed = json::parse(&resp).expect("valid rpc json");
            let result = parsed.get("result").expect("result");
            assert_eq!(result.get("isError"), Some(&Value::Bool(false)), "{resp}");
            let sc = result.get("structuredContent").expect("structuredContent envelope");
            assert_eq!(sc.get("schema_version"), Some(&Value::Number(1.0)));
            assert_eq!(sc.get("framework"), Some(&Value::String(fw.to_string())));
            assert_eq!(sc.get("mode"), Some(&Value::String("snippet".to_string())));
            let code = sc.get("code").and_then(|v| v.as_str()).expect("code");
            assert!(code.contains(expected_snippet), "{fw}: {code}");
            let warnings = match sc.get("warnings") {
                Some(Value::Array(arr)) => arr
                    .iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>(),
                other => panic!("expected warnings array, got {other:?}"),
            };
            assert!(warnings.iter().any(|w| w.contains("no-op") && w.contains("snippet")), "{warnings:?}");
            assert!(warnings.iter().any(|w| w.contains("no-op") && w.contains("interactive=true")), "{warnings:?}");
            assert!(warnings.iter().any(|w| w.contains("lowering_loss:")), "{warnings:?}");
            assert!(warnings.iter().any(|w| w.contains("sb-footer")), "{warnings:?}");
        }

        // 2. Exceeding 1,024 known_classes cap is rejected cleanly naming 1024
        let too_many: Vec<String> = (0..1025).map(|i| format!("\"c{i}\"")).collect();
        let over_req = format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"convert_html","arguments":{{"input":"<div>hi</div>","known_classes":[{}]}}}}}}"#,
            too_many.join(",")
        );
        let over_resp = handle_message(&over_req).expect("response");
        assert!(over_resp.contains("1024"), "must name 1024 cap: {over_resp}");
        assert!(over_resp.contains("\"isError\":true"), "{over_resp}");
        let req_bidi = r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"convert_html","arguments":{"input":"<div class=\"a\"></div>","framework":"leptos","known_classes":["ok\u202Ebad"]}}}"#;
        let resp_bidi = handle_message(req_bidi).expect("response");
        assert!(resp_bidi.contains("\"isError\":true"), "{resp_bidi}");

        let req_wj = r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"convert_html","arguments":{"input":"<div class=\"a\"></div>","framework":"leptos","known_classes":["ok\u2060bad"]}}}"#;
        let resp_wj = handle_message(req_wj).expect("response");
        assert!(resp_wj.contains("\"isError\":true"), "{resp_wj}");

        // 128 multi-byte Unicode scalar values should pass; 129 should fail
        let ok_utf8 = "é".repeat(html_convert::MAX_KNOWN_CLASS_CHARS);
        let req_utf8_ok = format!(
            r#"{{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{{"name":"convert_html","arguments":{{"input":"<div class=\"a\"></div>","framework":"leptos","known_classes":["{ok_utf8}"]}}}}}}"#
        );
        let resp_utf8_ok = handle_message(&req_utf8_ok).expect("response");
        assert!(!resp_utf8_ok.contains("\"isError\":true"), "{resp_utf8_ok}");

        let bad_utf8 = "é".repeat(html_convert::MAX_KNOWN_CLASS_CHARS + 1);
        let req_utf8_bad = format!(
            r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{{"name":"convert_html","arguments":{{"input":"<div class=\"a\"></div>","framework":"leptos","known_classes":["{bad_utf8}"]}}}}}}"#
        );
        let resp_utf8_bad = handle_message(&req_utf8_bad).expect("response");
        assert!(resp_utf8_bad.contains("\"isError\":true"), "{resp_utf8_bad}");

        // 3. convert_jsx must reject convert_html-only arguments (split in allowed_args_for_tool)
        let jsx_req = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"convert_jsx","arguments":{"input":"<div>hi</div>","mode":"snippet"}}}"#;
        let jsx_resp = handle_message(jsx_req).expect("response");
        assert!(jsx_resp.contains("unknown argument 'mode'"), "{jsx_resp}");
    }

    #[test]
    fn enforce_mcp_output_cap_truncates_oversized_convert_html_code_preserving_envelope() {
        let big_code = "let label = \"héllo\";\n".repeat(2500);
        let structured = Value::Object(vec![
            ("schema_version".into(), Value::Number(1.0)),
            ("framework".into(), Value::String("leptos".into())),
            ("mode".into(), Value::String("snippet".into())),
            ("code".into(), Value::String(big_code)),
            (
                "warnings".into(),
                Value::Array(vec![Value::String("sample warning".into())]),
            ),
        ]);
        let raw = structured.to_json();
        assert!(raw.len() > MAX_MCP_TOOL_OUTPUT_BYTES);
        let (capped, capped_val) = enforce_mcp_output_cap(raw);
        assert!(capped.len() <= MAX_MCP_TOOL_OUTPUT_BYTES, "len={}", capped.len());
        let val = capped_val.expect("structured");
        assert_eq!(val.get("framework").and_then(Value::as_str), Some("leptos"));
        assert_eq!(val.get("mode").and_then(Value::as_str), Some("snippet"));
        assert_eq!(val.get("output_truncated").and_then(Value::as_bool), Some(true));
        let code = val.get("code").and_then(Value::as_str).expect("code preserved");
        assert!(code.contains("truncated by rustport MCP 32 KiB output cap"), "{code}");
        assert!(code.starts_with("let label ="), "{code}");
    }
}
