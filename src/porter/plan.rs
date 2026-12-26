//! `PORTING_PLAN.md` builder.

use crate::frameworks::FrameworkInfo;
use crate::scanner::ProjectScan;

use super::backend_routes::{is_bidi_or_invisible, BackendRoute};
use super::gui_hints::{format_hint_sources, GuiMappingHint};
use super::routes::PageRoute;
use super::tauri_ipc::{format_sources_summary, TauriIpcCommand};
use super::{PortReport, StyleMapping};

#[allow(clippy::too_many_arguments)]
pub(super) fn build_porting_plan(
    scan: &ProjectScan,
    fw: &FrameworkInfo,
    converted_mods: &[String],
    preexisting_mods: &[String],
    styles: &[StyleMapping],
    routes: &[PageRoute],
    backend_routes: &[BackendRoute],
    tauri_commands: &[TauriIpcCommand],
    gui_hints: &[GuiMappingHint],
    report: &PortReport,
) -> String {
    let mut md = String::new();
    md.push_str(&format!("# Porting Plan: {} -> {}\n\n", scan.project_name, fw.name));
    md.push_str(&format!("- **Source (read-only):** `{}`\n", scan.root.display()));
    md.push_str(&format!("- **Detected stack:** {}\n", scan.detected_stacks.join(", ")));
    md.push_str(&format!("- **Target framework:** **{}** (`{}`) -> {}\n", fw.name, fw.id, fw.category));
    md.push_str(&format!("- **Targets:** {}\n\n", fw.targets.join(", ")));

    md.push_str("## Plus\n");
    for p in fw.pros {
        md.push_str(&format!("- {p}\n"));
    }
    md.push_str("\n## Minus\n");
    for c in fw.cons {
        md.push_str(&format!("- {c}\n"));
    }

    md.push_str("\n## Converted HTML/JSX/SFC Modules\n");
    if converted_mods.is_empty() {
        md.push_str("- _(none -> convert/design UI manually for this framework)_\n");
    } else {
        for m in converted_mods {
            md.push_str(&format!("- `src/converted/{m}.rs`\n"));
        }
    }

    if !preexisting_mods.is_empty() {
        md.push_str("\n## Pre-existing Converted Modules (skipped, not written by rustport)\n");
        for m in preexisting_mods {
            md.push_str(&format!("- `src/converted/{m}.rs`\n"));
        }
    }
    if report.truncated {
        md.push_str("\n> Scan truncated by --max-files/--max-bytes; this scaffold may be incomplete.\n");
    }
    if !report.skipped_with_reason.is_empty() {
        md.push_str("\n## Skipped With Reason\n");
        for (path, reason) in &report.skipped_with_reason {
            md.push_str(&format!("- `{}` ({reason})\n", escape_md_inline(path)));
        }
    }

    if !routes.is_empty() {
        md.push_str("\n## Routes\n");
        md.push_str("Detected file-based page routes (starter router stub generated at `src/routes.rs` for Dioxus, Leptos, and Yew):\n\n");
        md.push_str("| Route | Source Page | Converted Module | Source Framework |\n");
        md.push_str("| --- | --- | --- | --- |\n");
        for route in routes {
            let converted = route
                .converted_module
                .as_deref()
                .map(|m| format!("`{}`", escape_md_cell(m)))
                .unwrap_or_else(|| "_(manual)_".to_string());
            md.push_str(&format!(
                "| `{}` | `{}` | {} | {} |\n",
                escape_md_cell(&route.route_path),
                escape_md_cell(&route.source_file),
                converted,
                route.source_kind
            ));
        }
    }

    if !backend_routes.is_empty() {
        md.push_str("\n## Backend Routes\n");
        md.push_str("Detected backend HTTP endpoints (starter Axum router stub generated at `src/routes.rs`):\n\n");
        md.push_str("| Method | Axum Path | Handler | Source File | Source Framework |\n");
        md.push_str("| --- | --- | --- | --- | --- |\n");
        for route in backend_routes {
            md.push_str(&format!(
                "| `{}` | `{}` | `{}` | `{}` | {} |\n",
                route.method,
                escape_md_cell(&route.axum_path),
                escape_md_cell(&route.handler_name),
                escape_md_cell(&route.source_file),
                route.source_kind
            ));
        }
    }

    if !tauri_commands.is_empty() {
        md.push_str("\n## Tauri IPC Commands\n");
        md.push_str("Detected Electron IPC channels (starter `#[tauri::command]` stubs generated at `src/commands.rs`):\n\n");
        md.push_str("| Electron Channel | Tauri Command | Direction | Source Files |\n");
        md.push_str("| --- | --- | --- | --- |\n");
        for cmd in tauri_commands {
            let sources = format_sources_summary(cmd);
            md.push_str(&format!(
                "| `{}` | `{}` | {} | `{}` |\n",
                escape_md_cell(&cmd.channel),
                escape_md_cell(&cmd.command_name),
                cmd.direction,
                escape_md_cell(&sources)
            ));
        }
    }

    if !gui_hints.is_empty() {
        md.push_str("\n## Native GUI Layout & Widget Mapping Hints\n");
        md.push_str(&format!(
            "Detected HTML/JSX/SFC, Qt, and Tkinter/Tk layout & widget patterns mapped to **{}** (starter reference table generated at `src/ui_hints.rs`):\n\n",
            fw.name
        ));
        md.push_str("| Category | Source Pattern | Source Kind | Target Mapping | Notes | Count | Source Files |\n");
        md.push_str("| --- | --- | --- | --- | --- | --- | --- |\n");
        for hint in gui_hints {
            let sources = format_hint_sources(hint);
            md.push_str(&format!(
                "| {} | `{}` | {} | `{}` | {} | {} | `{}` |\n",
                hint.category,
                escape_md_cell(&hint.source_pattern),
                hint.source_kind,
                escape_md_cell(hint.target_mapping),
                escape_md_cell(hint.notes),
                hint.occurrences,
                escape_md_cell(&sources)
            ));
        }
    }

    if !styles.is_empty() {
        md.push_str("\n## Styles\n");
        md.push_str("Copied stylesheets and the converted modules whose source markup references classes (same directory tree heuristic):\n");
        for style in styles {
            let tw_tag = if style.is_tailwind {
                " [Tailwind entry]"
            } else {
                ""
            };
            if style.used_by.is_empty() {
                md.push_str(&format!(
                    "- `{}` -> `{}`{tw_tag} (no converted module references classes)\n",
                    escape_md_inline(&style.source), escape_md_inline(&style.copied_to)
                ));
            } else {
                let users: Vec<String> =
                    style.used_by.iter().map(|m| format!("`{m}`")).collect();
                md.push_str(&format!(
                    "- `{}` -> `{}`{tw_tag} (used by: {})\n",
                    escape_md_inline(&style.source),
                    escape_md_inline(&style.copied_to),
                    users.join(", ")
                ));
            }
        }
    }

    if !report.assets.is_empty() {
        md.push_str("\n## Assets\n");
        for asset in &report.assets {
            if asset.referenced_by.is_empty() {
                md.push_str(&format!("- `{}` -> `{}` (unreferenced)\n", escape_md_inline(&asset.source), escape_md_inline(&asset.copied_to)));
            } else {
                let users: Vec<String> =
                    asset.referenced_by.iter().map(|m| format!("`{m}`")).collect();
                md.push_str(&format!(
                    "- `{}` -> `{}` (referenced by: {})\n",
                    escape_md_inline(&asset.source),
                    escape_md_inline(&asset.copied_to),
                    users.join(", ")
                ));
            }
        }
    }
    if !report.workspace_crates.is_empty() {
        md.push_str("\n## Workspace Crates\n");
        md.push_str("Multi-crate Cargo workspace scaffolded from detected monorepo members (member crate layouts and internal sibling dependency wiring only; per-member source file lowering is not run in multi-crate scaffold mode):\n\n");
        md.push_str("| Source Member | Crate Name | Crate Path | Role | Framework | Sibling Dependencies |\n");
        md.push_str("| --- | --- | --- | --- | --- | --- |\n");
        for wc in &report.workspace_crates {
            let fw_cell = wc
                .framework
                .as_deref()
                .map(|f| format!("`{}`", escape_md_cell(f)))
                .unwrap_or_else(|| "`lib`".to_string());
            let deps_cell = if wc.sibling_deps.is_empty() {
                "_(none)_".to_string()
            } else {
                wc.sibling_deps
                    .iter()
                    .map(|d| format!("`{}`", escape_md_cell(d)))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            md.push_str(&format!(
                "| `{}` | `{}` | `{}` | {} | {} | {} |\n",
                escape_md_cell(&wc.rel_path),
                escape_md_cell(&wc.crate_name),
                escape_md_cell(&wc.crate_dir),
                escape_md_cell(&wc.role),
                fw_cell,
                deps_cell
            ));
        }
    }
    for w in &report.warnings {
        md.push_str(&format!("\n> Warning: {w}\n"));
    }

    md.push_str("\n## Source Files Pending Manual / Agent-Assisted Porting\n");
    if scan.code_files.is_empty() {
        md.push_str("- _(no code files detected)_\n");
    } else {
        for f in scan.code_files.iter().take(100) {
            md.push_str(&format!("- [ ] `{}`\n", escape_md_inline(f)));
        }
        if scan.code_files.len() > 100 {
            md.push_str(&format!("- ... and {} more (see `PORTING_MANIFEST.json`)\n", scan.code_files.len() - 100));
        }
    }

    md.push_str("\n## Next Steps\n");
    md.push_str("1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.\n");
    md.push_str("2. Port state, routing, and API calls into Rust.\n");
    md.push_str("3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.\n");
    md.push_str("4. Run `cargo check` and verify feature parity against the original app.\n");
    md
}

fn escape_md_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if is_bidi_or_invisible(c) {
            continue;
        }
        match c {
            '`' => out.push('\''),
            '\r' | '\n' | '\u{2028}' | '\u{2029}' => out.push(' '),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn escape_md_cell(s: &str) -> String {
    let inline = escape_md_inline(s);
    let mut out = String::with_capacity(inline.len());
    for c in inline.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '|' => out.push_str("\\|"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markdown_inline_and_table_cells() {
        assert_eq!(escape_md_inline("a`b\r\nc\u{202E}d"), "a'b  cd");
        assert_eq!(
            escape_md_cell("a\\|b`c\n<T>&"),
            "a\\\\\\|b'c <T>&"
        );
    }
}
