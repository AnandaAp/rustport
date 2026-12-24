//! Adaptive `std`-only CLI UI/UX helpers:
//! - ANSI highlighting that respects `IsTerminal`, `NO_COLOR`, and `TERM=dumb`.
//! - Deterministic ASCII grouped-tree renderer for `port --dry-run` and `scan`.
//! - Actionable one-line fix hints for exit-code-2 safety and usage errors.
//! - Lightweight, non-blocking TTY progress counter on `stderr` (no-op on pipes).

use std::collections::BTreeMap;
use std::env;
use std::io::{self, IsTerminal, Write};

/// Adaptive ANSI styling. Automatically disables escape codes when output is
/// not a terminal, when `NO_COLOR` is set (non-empty), or when `TERM=dumb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    color: bool,
}

impl Style {
    pub fn stdout() -> Self {
        Self {
            color: io::stdout().is_terminal() && color_env_allows(),
        }
    }

    pub fn stderr() -> Self {
        Self {
            color: io::stderr().is_terminal() && color_env_allows(),
        }
    }

    pub fn plain() -> Self {
        Self { color: false }
    }

    pub fn ansi() -> Self {
        Self { color: true }
    }

    pub fn is_colored(self) -> bool {
        self.color
    }

    fn paint(self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    pub fn ok(self, text: &str) -> String {
        self.paint("32", text)
    }

    pub fn warn(self, text: &str) -> String {
        self.paint("33", text)
    }

    pub fn err(self, text: &str) -> String {
        self.paint("31", text)
    }

    pub fn info(self, text: &str) -> String {
        self.paint("36", text)
    }

    pub fn dim(self, text: &str) -> String {
        self.paint("2", text)
    }

    pub fn bold(self, text: &str) -> String {
        self.paint("1", text)
    }
}

/// Pure helper so unit tests can verify `NO_COLOR` / `TERM=dumb` rules
/// without mutating process-global environment variables.
pub fn color_env_allows_with(no_color: Option<&str>, term: Option<&str>) -> bool {
    if let Some(v) = no_color {
        if !v.is_empty() {
            return false;
        }
    }
    !matches!(term, Some("dumb"))
}

fn color_env_allows() -> bool {
    let no_color = env::var("NO_COLOR").ok();
    let term = env::var("TERM").ok();
    color_env_allows_with(no_color.as_deref(), term.as_deref())
}

/// Replace ASCII C0/DEL and Unicode C1 control characters (including ESC `\x1b`,
/// CR `\r`, BEL `\x07`, and newlines) with `?` so untrusted filenames or state
/// strings cannot inject ANSI/OSC terminal escape sequences or spoof lines.
pub fn sanitize_terminal_text(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

/// Render a deterministic ASCII grouped tree by top-level directory.
/// Each item is `(relative_path, marker, optional_note)`. Caps output at
/// `max_entries` so huge repositories stay scannable in a terminal.
pub fn render_grouped_tree(
    items: &[(&str, &str, Option<&str>)],
    max_entries: usize,
    style: Style,
) -> String {
    if items.is_empty() || max_entries == 0 {
        return String::new();
    }
    type TreeLeaf<'a> = (String, &'a str, Option<&'a str>);
    let mut groups: BTreeMap<String, Vec<TreeLeaf<'_>>> = BTreeMap::new();
    let shown = items.len().min(max_entries);
    for (raw_path, marker, note) in items.iter().take(shown) {
        let clean_path = sanitize_terminal_text(raw_path);
        let norm = clean_path.replace('\\', "/");
        let (group, leaf) = match norm.split_once('/') {
            Some((dir, rest)) => (format!("{dir}/"), rest.to_string()),
            None => ("./".to_string(), norm),
        };
        groups.entry(group).or_default().push((leaf, marker, *note));
    }

    let mut out = String::new();
    let group_count = groups.len();
    for (g_idx, (group, entries)) in groups.into_iter().enumerate() {
        let is_last_group = g_idx + 1 == group_count;
        let g_branch = if is_last_group { "`-- " } else { "|-- " };
        let g_prefix = if is_last_group { "    " } else { "|   " };
        out.push_str(&format!("  {g_branch}{}\n", style.bold(&group)));
        let e_count = entries.len();
        for (e_idx, (leaf, marker, note)) in entries.into_iter().enumerate() {
            let e_branch = if e_idx + 1 == e_count { "`-- " } else { "|-- " };
            let styled_marker = match marker {
                "+" => style.ok(marker),
                "~" | "!" => style.warn(marker),
                "-" => style.dim(marker),
                _ => style.info(marker),
            };
            match note {
                Some(n) if !n.is_empty() => {
                    let clean_note = sanitize_terminal_text(n);
                    out.push_str(&format!(
                        "  {g_prefix}{e_branch}[{styled_marker}] {leaf} {}\n",
                        style.dim(&format!("({clean_note})"))
                    ));
                }
                _ => {
                    out.push_str(&format!("  {g_prefix}{e_branch}[{styled_marker}] {leaf}\n"));
                }
            }
        }
    }
    if items.len() > shown {
        out.push_str(&format!(
            "  {}\n",
            style.dim(&format!("... and {} more file(s)", items.len() - shown))
        ));
    }
    out
}

/// Return a concise, actionable one-line fix hint for exit-code-2 safety or
/// usage errors, or `None` if no specialized hint applies.
pub fn actionable_hint(message: &str) -> Option<&'static str> {
    let m = message.to_ascii_lowercase();
    if m.contains("overlap") || m.contains("inside source") || m.contains("inside it") || m.contains("parent of the source") || m.contains("parent of source") {
        Some("choose an --output directory outside --source (e.g. ../ported-app)")
    } else if m.contains("traversal") || m.contains("'..'") || m.contains("..") && m.contains("path") {
        Some("use clean relative or absolute paths without '..' segments")
    } else if m.contains("system directory") || m.contains("protected system") {
        Some("pick a project-local directory instead of a protected system path")
    } else if m.contains("symlink") {
        Some("pass a regular non-symlink file or directory path")
    } else if m.contains("unknown framework") || m.contains("non-interactive") && m.contains("framework") {
        Some("pass --framework <ID> (run `rustport frameworks` to list supported IDs)")
    } else if m.contains("--files-only") && (m.contains("--resume") || m.contains("--copy-assets")) {
        Some("remove --files-only when combining with --resume or --copy-assets")
    } else if m.contains("max-files") || m.contains("max-bytes") || m.contains("byte limit") || m.contains("size limit") {
        Some("raise --max-files / --max-bytes or narrow conversion scope with --only <GLOB>")
    } else if m.contains("no porting_state.json") {
        Some("run `rustport port --source <DIR> --output <DIR> --framework <ID>` first")
    } else if m.contains("directory unavailable") {
        Some("verify the path exists and is readable, or run `rustport port` first")
    } else if m.contains("--release-json -") && m.contains("tty") {
        Some("pipe JSON into stdin, e.g. `curl --proto '=https' --tlsv1.2 -fsSL <api> | rustport update --release-json - --json`")
    } else if m.contains("rustport.toml") {
        Some("fix rustport.toml syntax or pass --no-config to ignore it")
    } else if m.contains("--only") || m.contains("--file") {
        Some("use safe relative glob patterns like `src/pages/**/*.tsx` without leading '/' or '..'")
    } else if m.contains("unknown flag") || m.contains("unknown command") {
        Some("run `rustport --help` to inspect supported commands and flags")
    } else {
        None
    }
}

/// Apply lightweight adaptive ANSI highlighting to human-readable status lines
/// without altering any plain-text structure when colors are disabled.
pub fn highlight_human_output(text: &str, style: Style) -> String {
    let mut out = String::with_capacity(text.len() + 128);
    for raw_line in text.lines() {
        let clean = sanitize_terminal_text(raw_line);
        let line = clean.as_str();
        if !style.is_colored() {
            out.push_str(line);
        } else if line.starts_with("Status         : DRY-RUN") {
            out.push_str(&style.info(line));
        } else if line.starts_with("Status         : PORTED") {
            out.push_str(&style.ok(line));
        } else if line.starts_with("Warning") || line.starts_with("Truncated") || line.starts_with("  ! ") {
            out.push_str(&style.warn(line));
        } else if line.starts_with("  + ") {
            out.push_str(&style.ok(line));
        } else if line.starts_with("  ~ ") {
            out.push_str(&style.dim(line));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    if !text.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    out
}

/// Non-blocking TTY progress counter on `stderr`. Automatically becomes a
/// zero-output no-op when `stderr` is not a terminal or when `quiet` is true.
pub struct ProgressCounter {
    enabled: bool,
    label: &'static str,
    style: Style,
}

impl ProgressCounter {
    pub fn new(label: &'static str, quiet: bool) -> Self {
        let enabled = !quiet && io::stderr().is_terminal();
        Self {
            enabled,
            label,
            style: Style::stderr(),
        }
    }

    pub fn start(&self, detail: &str) {
        if !self.enabled {
            return;
        }
        let clean_detail = sanitize_terminal_text(detail);
        let mut err = io::stderr().lock();
        let _ = write!(
            err,
            "\r{} {}: {}...",
            self.style.info("[rustport]"),
            self.label,
            clean_detail
        );
        let _ = err.flush();
    }

    pub fn finish(&self) {
        if !self.enabled {
            return;
        }
        let mut err = io::stderr().lock();
        let _ = write!(err, "\r\x1b[2K");
        let _ = err.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_color_and_dumb_term_disable_ansi() {
        assert!(color_env_allows_with(None, Some("xterm-256color")));
        assert!(color_env_allows_with(Some(""), Some("xterm-256color")));
        assert!(!color_env_allows_with(Some("1"), Some("xterm-256color")));
        assert!(!color_env_allows_with(None, Some("dumb")));
        assert_eq!(Style::plain().ok("PORTED"), "PORTED");
        assert_eq!(Style::ansi().ok("PORTED"), "\x1b[32mPORTED\x1b[0m");
    }

    #[test]
    fn grouped_tree_groups_by_dir_and_caps_entries() {
        let items = vec![
            ("Cargo.toml", "+", None),
            ("src/main.rs", "+", None),
            ("src/routes.rs", "+", Some("3 routes")),
            ("assets/app.css", "+", None),
        ];
        let tree = render_grouped_tree(&items, 3, Style::plain());
        assert!(tree.contains("./"));
        assert!(tree.contains("src/"));
        assert!(tree.contains("[+] Cargo.toml"));
        assert!(tree.contains("[+] routes.rs (3 routes)"));
        assert!(tree.contains("... and 1 more file(s)"));
        assert!(!tree.contains("\x1b["));
    }

    #[test]
    fn actionable_hints_cover_common_exit_two_errors() {
        assert!(actionable_hint("safety block: output overlaps source").is_some());
        assert!(actionable_hint("safety block: path contains '..' traversal").is_some());
        assert!(actionable_hint("safety block: protected system directory").is_some());
        assert!(actionable_hint("no PORTING_STATE.json found in output").is_some());
        assert!(actionable_hint("unknown flag '--bogus' for port").is_some());
        assert!(actionable_hint("completely unrelated runtime failure").is_none());
    }
}
