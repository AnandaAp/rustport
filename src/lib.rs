//! rustport: port Web/Desktop apps to Rust frameworks, safely.
//!
//! `rustport` scans an existing project (React, Next.js, Vue, Svelte,
//! SvelteKit, Astro, Angular, Nuxt, Electron, Tauri and more), converts
//! HTML/JSX/SFC UI into Dioxus `rsx!`, Leptos `view!` or Yew `html!`, and
//! scaffolds the port into an isolated output directory with a manifest,
//! resume state and a porting plan.
//!
//! It is built for coding agents as much as for humans: a stdio MCP server
//! (`rustport mcp`), `--json` output, deterministic exit codes, a read-only
//! source tree, and no silent overwrites or dropped files. Pure Rust,
//! zero external dependencies.
//!
//! Most users want the `rustport` binary; this library surface exists so
//! the CLI and integration tests share the core modules.

pub mod completions;
pub mod config;
pub mod doctor;
pub mod frameworks;
pub mod html_convert;
pub mod html_parser;
pub mod jsx_convert;
pub mod mcp;
pub mod json;
pub mod paths;
pub mod porter;
pub mod safety;
pub mod scanner;
pub mod sfc_convert;
pub mod templates;
