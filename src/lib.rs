//! # rustport
//!
//! **Agent-safe, pure Rust CLI + MCP server** that scans **Web, Desktop & Backend**
//! projects (React, Next.js, Vite, Vue, Nuxt, Svelte, SvelteKit, Angular, Astro,
//! Electron, Tauri, Node.js, Python, Go, C/C++, C#/.NET, static HTML), converts
//! HTML/JSX/SFC UI to Dioxus `rsx!`, Leptos `view!` or Yew `html!`, and scaffolds
//! guarded, resumable ports into 8 Rust frameworks (`Dioxus`, `Leptos`, `Yew`,
//! `egui`, `iced`, `Slint`, `Tauri v2`, `Axum`) with **zero external dependencies**
//! (standard library only). Non-UI code is inventoried as pending port, never
//! silently dropped.
//!
//! Most users want the `rustport` binary; this library surface exists so the CLI
//! and integration tests share the core modules.
//!
//! ## Quick Start
//!
//! ```bash
//! cargo install rustport
//! rustport scan --source ./my-react-app
//! rustport port --source ./my-react-app --output ./my-dioxus-app --framework dioxus --dry-run
//! ```
//!
//! Or drive it from a coding agent over MCP: `rustport mcp` exposes `scan`,
//! `frameworks`, `doctor`, `convert_html`, `convert_jsx`, `convert_sfc`,
//! `port` (with selective `--only`/`--file` globs), `status`, and `update` as
//! native JSON-RPC 2.0 tools, plus `prompts/list` & `prompts/get` workflows
//! (`port-project`, `continue-port`), with real writes gated behind
//! `dry_run: false` and `confirm: true`. Human terminal output adapts to
//! `IsTerminal`, `NO_COLOR`, and `TERM=dumb` (grouped trees, exit-2 hints,
//! TTY-only progress; zero ANSI codes on pipes or `--json`).
//!
//! ## Why `rustport`?
//!
//! `rustport` provides a **deterministic, inspectable starting point** for
//! migrating Web, Desktop & Backend apps to Rust:
//!
//! 1. **Read-only project discovery (`scan`)**: detects stacks, skips generated
//!    and dependency directories (`.git`, `node_modules`, `target`), and recommends
//!    Rust targets.
//! 2. **Framework selector with trade-offs (`frameworks`)**: every supported Rust
//!    target includes a description, pros, cons, targets, and maturity.
//! 3. **Pure-Rust HTML/JSX/SFC to Rust UI conversion (`convert-html`, `convert-jsx`, `convert-sfc`)**:
//!    converts HTML markup, JSX/TSX components, and Vue/Svelte/Astro single-file
//!    components into Dioxus `rsx!`, Leptos `view!`, or Yew `html!`. Common
//!    patterns (`useState`, `useEffect`, `useRef`, `useMemo`, `useCallback`, Vue
//!    `<script setup>` `ref`/`computed`/`defineProps`, Svelte `$state`/`$derived`/
//!    `export let`, event handlers, lists, conditionals, `{children}`, spread
//!    props, dynamic & conditional classes) map to target idioms; unmapped
//!    expressions stay as visible placeholders.
//! 4. **Non-destructive project scaffolding (`port`)**: generates `Cargo.toml`,
//!    `src/main.rs`, `index.html` (Leptos/Yew with copied CSS/Tailwind),
//!    `src/routes.rs` (starter router stubs from Next.js/SvelteKit/Astro file
//!    routes or Express/FastAPI/Flask/Go/Next.js API backends for Axum 0.8),
//!    `src/commands.rs` (starter `#[tauri::command]` IPC stubs from Electron
//!    `ipcMain`/`ipcRenderer` channels for Tauri v2), converted UI modules,
//!    copied static assets (optional),
//!    `PORTING_MANIFEST.json`, `PORTING_STATE.json` (agent resume state), and
//!    `PORTING_PLAN.md` into an isolated `--output` directory.
//!
//! ## Why Zero Dependencies?
//!
//! `rustport` is written using **only the Rust standard library (`std`)**:
//!
//! - No external crate downloads during compilation.
//! - Stripped release binary with no bundled runtime dependencies.
//! - No third-party crate dependencies to audit.
//!
//! ## Agent-Safety Guarantees
//!
//! - **Read-only source**: `--source` is never modified or deleted.
//! - **Strict output boundary**: `--output` must be explicit, cannot contain `..`
//!   traversal, cannot target protected system directories, and cannot overlap
//!   `--source` (same dir, child, or parent).
//! - **Symlink protection**: symlinks are skipped during scanning and asset
//!   copying; symlink source/output roots are rejected.
//! - **No silent overwrites**: existing files in `--output` are skipped unless
//!   `--force` is explicitly passed.
//! - **Preview mode**: `--dry-run` prints every planned action without touching
//!   the filesystem.
//! - **Never hangs on stdin**: non-interactive stdin without `--framework` exits
//!   with code `2`.
//! - **Bounded limits**: `--max-files` (default `5000`), `--max-bytes` (default
//!   `256 MiB`), and `8 MiB` convert input cap.
//! - **Portable generated names**: sanitizes Windows reserved names, invalid
//!   characters, trailing dots/spaces, and case-insensitive collisions across
//!   NTFS/APFS/ext4.
//! - **Deterministic exit codes**: `0` = success, `1` = runtime error,
//!   `2` = usage or safety violation.
//! - **Machine-readable output**: `--json` (`schema_version: 1`) on `frameworks`,
//!   `scan`, `port`, `status`, `update`, `setup`, and `doctor`.
//! - **First-run onboarding (`setup`)**: bare `rustport` auto-launches the
//!   interactive setup wizard on first TTY run, and human subcommands prompt
//!   once (`[y/N]` on `stderr`); supports **8 harnesses** (`claude`, `gemini`,
//!   `codex`, `cursor`, `antigravity`, `opencode`, `hermes`, `generic`),
//!   defaults to **project-level** scope (global via `-g`/`--global`) with
//!   optional `--mcp` snippets and `--plugin` (`SKILL.md`) files in `--copy`
//!   (default) or `--symlink` canonical-store mode, and performs strictly
//!   read-only detection of existing harness-managed plugin bundles and native
//!   MCP configs (never modifies existing user agent configs); suppressed on
//!   non-TTY, `mcp`, `--json`, `--no-prompt`, `CI=true`, or
//!   `RUSTPORT_NO_ONBOARD=1`.
//!
//! ## Supported Target Frameworks
//!
//! | ID | Framework | Category | Targets | Auto HTML/JSX/SFC Convert |
//! |---|---|---|---|---|
//! | `dioxus` | **Dioxus** | Cross-platform | Web WASM, Desktop, Mobile, SSR | Yes (`rsx!`) |
//! | `leptos` | **Leptos** | Web Fullstack | Web WASM, SSR, Hydration | Yes (`view!`) |
//! | `yew` | **Yew** | Web SPA | Web WASM, SSR | Yes (`html!`) |
//! | `egui` | **egui (eframe 0.31)** | Immediate Mode GUI | Desktop, Web WASM | Yes (Two-Tier GUI IR + Tailwind) |
//! | `iced` | **iced (0.13)** | Elm-like GUI | Desktop, Web WASM | Yes (Two-Tier GUI IR + Tailwind) |
//! | `slint` | **Slint** | Declarative GUI | Desktop, Embedded, Web WASM | Manual (`src/ui_hints.rs`) |
//! | `tauri` | **Tauri v2** | Hybrid Desktop | Desktop, Mobile (Rust + Web UI) | Keeps Web UI |
//! | `axum` | **Axum** | Backend / API | Server, API, SSR | Keeps Web UI |
//!
//! ## CLI Usage
//!
//! ```bash
//! rustport frameworks --json
//! rustport scan --source ./my-web-app --json
//! rustport convert-html --input ./index.html --target dioxus --component HomePage
//! rustport convert-jsx --input ./src/App.tsx --target leptos --component App
//! rustport convert-sfc --input ./src/App.vue --target yew --component App
//! rustport port --source ./my-app --output ./my-app-rust --framework dioxus --copy-assets --dry-run --json
//! rustport status --output ./my-app-rust --json
//! rustport update --json
//! rustport setup --agent all --dry-run --json
//! rustport doctor --json
//! rustport completions bash
//! rustport mcp
//! ```
//!
//! ## Generated Output Structure
//!
//! ```text
//! <output>/
//! ??? Cargo.toml
//! ??? index.html                # Auto-generated for leptos / yew when CSS is wired
//! ??? src/
//! ?   ??? main.rs
//! ?   ??? routes.rs             # Starter router stub when file-based pages are detected
//! ?   ??? converted/            # Auto-generated when targeting dioxus / leptos / yew
//! ?       ??? mod.rs
//! ?       ??? <page>.rs
//! ??? assets/                   # Copied CSS & static files (when --copy-assets is passed)
//! ??? PORTING_MANIFEST.json     # Structured inventory for AI agents
//! ??? PORTING_STATE.json        # Converted modules, styles mapping + pending files for resume
//! ??? PORTING_PLAN.md           # Step-by-step migration checklist with routes, styles & pros/cons
//! ```
//!
//! ## Stability & Deprecation Notes (`v0.3.x`)
//!
//! `v0.3.0` is additive over `v0.2.5`: no CLI flags, MCP tools, or
//! `schema_version: 1` JSON fields are deprecated or broken. Compatibility
//! flags (`setup --no-prompt`, `/update` alias) remain supported across
//! `v0.3.x`. Future deprecations require at least one full minor release
//! grace period, emit notices only to `stderr`, and bump `schema_version` for
//! any breaking JSON change (see `docs/ROADMAP.md`).
//!
//! ## License
//!
//! `MITNC-1.0` (MIT + NO CLAUDE License) ? see the repository
//! [`LICENSE`](https://github.com/AnandaAp/rustport/blob/main/LICENSE) and
//! [`README.md`](https://github.com/AnandaAp/rustport/blob/main/README.md).

pub mod completions;
pub mod config;
pub mod doctor;
pub mod frameworks;
pub mod gui_emit;
pub mod gui_ir;
pub mod html_convert;
pub mod html_parser;
pub mod json;
pub mod jsx_convert;
pub mod mcp;
pub mod paths;
pub mod porter;
pub mod safety;
pub mod scanner;
pub mod setup;
pub mod sfc_convert;
pub mod tailwind;
pub mod templates;
pub mod ui;
pub mod update;
pub mod verify;
