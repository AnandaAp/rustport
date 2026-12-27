<p align="center">
  <img src="./assets/logo.png" alt="rustport logo" width="160" />
</p>

<h1 align="center">rustport</h1>

> **Agent-safe, pure Rust CLI + MCP server** that scans **Web, Desktop & Backend** projects (React, Next.js, Vite, Vue, Nuxt, Svelte, SvelteKit, Angular, Astro, Electron, Tauri, Node.js, Python, Go, C/C++, C#/.NET, static HTML), converts HTML/JSX/SFC UI to Dioxus `rsx!`, Leptos `view!`, Yew `html!`, `egui` (`eframe 0.31`), `iced` (`0.13`), or `Slint` (`1.9`), and scaffolds guarded, resumable ports into 8 Rust frameworks (`Dioxus`, `Leptos`, `Yew`, `egui`, `iced`, `Slint`, `Tauri v2`, `Axum`) → **zero external dependencies** (standard library only). Non-UI code is inventoried as pending port, never silently dropped.

[![Rust](https://img.shields.io/badge/rust-100%25%20std-orange?logo=rust)](https://www.rust-lang.org/)
[![Dependencies](https://img.shields.io/badge/dependencies-0-brightgreen)](#why-zero-dependencies)
[![Agent Safe](https://img.shields.io/badge/agent--safe-strict%20guardrails-blue)](#agent-safety-guarantees)
[![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red.svg)](#license)

[![rustport MCP server](https://mcprush.com/badge/rustport-mcp/card.svg)](https://mcprush.com/to/rustport-mcp?ref=badge)

---

## Quick start

```bash
cargo install rustport
rustport setup             # interactive wizard (project-first MCP + optional SKILL.md, --copy or --symlink)
rustport scan --source ./my-react-app
rustport port --source ./my-react-app --output ./my-dioxus-app --framework dioxus --dry-run
rustport verify --output ./my-dioxus-app --strict   # audit output drift, orphans, and {{rustport:...}} placeholders
```

Note: MSRV `1.70` applies to the `rustport` CLI binary itself; generated desktop scaffolds pin upstream crate versions (`eframe = "0.31"` for `egui`, `iced = "0.13"`, `slint = "1.9"` for `slint`) that follow their respective crate MSRVs.

Or let your coding agent drive it over MCP: `rustport mcp` exposes scan, convert
and port as native tools, with writes gated behind an explicit confirm.

### Before / after

React in:

```tsx
export function TaskCard({ title, done, onToggle }: Props) {
  return (
    <li className={done ? "task done" : "task"}>
      <label>
        <input type="checkbox" checked={done} onChange={onToggle} />
        <span>{title}</span>
      </label>
      {done && <span className="badge">done</span>}
    </li>
  );
}
```

Dioxus out (real `convert-jsx` output; expressions it cannot map yet stay as
visible placeholders, never silently dropped):

```rust
use dioxus::prelude::*;

#[component]
pub fn TaskCard() -> Element {
    rsx! {
        li {
            class: "{{rustport: done ? \"task done\" : \"task\"}}",
            label {
                input {
                    r#type: "checkbox",
                    checked: "{{rustport: done}}",
                    onchange: move |_| { /* TODO port handler: onToggle */ },
                }
                span {
                    "{title}"
                }
            }
            if done {
                span {
                    class: "badge",
                    "done"
                }
            }
        }
    }
}
```

#### Visual before / after previews (Login Portal suite — all 8 frameworks)

| Web UI: React 19 + Next.js -> Dioxus (`dioxus`) | Web UI: SvelteKit Runes -> Leptos (`leptos`) |
|---|---|
| ![Login Portal React to Dioxus preview](./examples/ported-login-dioxus/preview.png) | ![Login Portal SvelteKit to Leptos preview](./examples/ported-login-leptos/preview.png) |

| Native GUI: HTML + Tailwind v4 -> egui (`egui`) | Backend API: Express + FastAPI + Go -> Axum (`axum`) |
|---|---|
| ![Login Console HTML to egui preview](./examples/ported-login-egui/preview.png) | ![Auth API Express FastAPI Go to Axum preview](./examples/ported-login-axum/preview.png) |

<details>
<summary>More Login Portal & starter before / after previews (Yew, iced, Slint, Tauri v2 + starter apps)</summary>

| Web UI: Vue 3 SFC + Astro -> Yew (`yew`) | Native GUI: React TSX -> iced (`iced`) |
|---|---|
| ![Login Portal Vue Astro to Yew preview](./examples/ported-login-yew/preview.png) | ![Vault Login React TSX to iced preview](./examples/ported-login-iced/preview.png) |

| Native GUI: Qt QML + HTML -> Slint (`slint`) | Desktop IPC: Electron -> Tauri v2 (`tauri`) |
|---|---|
| ![Kiosk Login Qt QML to Slint preview](./examples/ported-login-slint/preview.png) | ![Desktop Auth Electron to Tauri v2 preview](./examples/ported-login-tauri/preview.png) |

| Starter: React -> Dioxus (`dioxus`) | Starter: SvelteKit -> Leptos (`leptos`) |
|---|---|
| ![React to Dioxus starter preview](./examples/ported-react-app/preview.png) | ![SvelteKit Tailwind to Leptos starter preview](./examples/ported-sveltekit-tailwind-app/preview.png) |

| Starter: Electron -> Tauri v2 (`tauri`) | Starter: Express -> Axum 0.8 (`axum`) |
|---|---|
| ![Electron to Tauri v2 starter preview](./examples/ported-tauri-ipc-app/preview.svg) | ![Express to Axum 0.8 starter preview](./examples/ported-axum-api-app/preview.svg) |

</details>

#### Porting Benchmarks (18 Examples · 22 Runs · 100% `verify` PASS)

![rustport Porting Pipeline Benchmarks](./docs/benchmarks-chart.png)

Release binary (`cargo build --release --locked`, median of 5 timed runs after 1 warmup): `port` completes in **1.15 ms – 4.94 ms**, and the full 3-invocation `scan -> port -> verify` pipeline completes in **2.91 ms – 7.22 ms** across all 18 examples (22 target runs, **22 / 22 `verify` PASS**).

| Example Tier | Target Coverage | `port` Median Range | Full `scan -> port -> verify` | Verify Pass Rate |
| --- | --- | ---: | ---: | --- |
| **Login Portal Suite** (8 examples) | All 8 frameworks (`dioxus`, `leptos`, `yew`, `egui`, `iced`, `slint`, `tauri`, `axum`) | 1.24 – 2.81 ms | 3.04 – 4.85 ms | 8 / 8 (100%) |
| **Starter Examples** (8 examples) | All 8 frameworks | 1.15 – 1.94 ms | 2.91 – 3.98 ms | 8 / 8 (100%) |
| **Medium-Scale Apps** (2 apps, 6 runs) | `dioxus`, `egui`, `iced`, `leptos`, `axum`, `tauri` | 1.41 – 4.94 ms | 3.36 – 7.22 ms | 6 / 6 (100%) |

> **Explore all 18 examples & full 22-run benchmark tables:** see [examples/README.md](./examples/README.md) and [docs/BENCHMARKS.md](./docs/BENCHMARKS.md).

---

## Why `rustport`?

`rustport` is **not** a single-command syntax transpiler. Early Rust migration tools (`Corrode`, `C2Rust`) and later safety/de-unsafing efforts (`Laertes`, `Crown`, `CRustS`, `DARPA TRACTOR`) focused on mechanically translating C into Rust. Today, no single tool reliably turns an arbitrary codebase into safe, idiomatic Rust without human review and tests.

For **Web, Desktop & Backend** apps, `rustport` provides a **deterministic, inspectable starting point**:

1. **Read-only project discovery** (`scan`) → detects stacks (React, Next.js, Vite, Vue, Nuxt, Svelte, SvelteKit, Angular, Astro, Electron, Tauri, Python Qt/Tk/FastAPI/Flask, Go, C/C++, C#), skips generated/dependency dirs (e.g., `.git`, `node_modules`, `target`), and recommends Rust targets.
2. **Framework selector with trade-offs** (`frameworks`) → every supported Rust target includes a description, **pros**, **cons**, targets, and maturity.
3. **Pure-Rust HTML/JSX/SFC → Rust UI conversion** (`convert-html`, `convert-jsx`, `convert-sfc`) → converts HTML markup, JSX/TSX components, and Vue/Svelte/Astro single-file components into `Dioxus rsx!`, `Leptos view!`, or `Yew html!` (`convert-html` also supports native GUI targets `egui`, `iced`, and `slint`, `--mode <component|snippet>`, and `--interactive` click stubs). Common JSX patterns (`useState`, `useEffect`, `useRef`, event handlers, `.map` lists, `&&`/ternary conditionals, `{children}`, spread props, conditional classes) map to target idioms; other expressions become clearly-marked placeholders and business logic is ported separately.
4. **Non-destructive project scaffolding & verification** (`port`, `verify`, `setup --refresh`, `update`) → generates `Cargo.toml`, `src/main.rs`, converted UI modules (`src/converted/*.rs` for `dioxus`/`leptos`/`yew`/`egui`/`iced` with interactive state/`onClick` lowering, and `ui/converted/*.slint` + `build.rs` + `ui/app.slint` for `slint`), native GUI layout/widget hints (`src/ui_hints.rs`), optional multi-crate monorepo Cargo workspaces (`--workspace`), copied static assets (optional), `PORTING_MANIFEST.json`, `PORTING_STATE.json`, and `PORTING_PLAN.md` into an isolated `--output` directory, with post-port drift verification (`verify --strict`) and safe interactive self-upgrade (`update` + automatic `setup --refresh` + opt-in `--update-local-plugins`).

### How `rustport` Compares

| Approach | Primary Focus | Output | Safety & Determinism |
|---|---|---|---|
| **C → Rust transpilers & de-unsafing** (`Corrode`, `C2Rust`, `Laertes`, `Crown`, `CRustS`, `DARPA TRACTOR`) | Low-level C codebases | Automated C-to-Rust translation (safety/de-unsafing passes follow separately) | Targets low-level C, not Web/Desktop frameworks |
| **LLM-only migration** | Arbitrary codebases via prompts | Ad-hoc generated code | Non-deterministic; risks silent overwrites, missed files, or hallucinated structure |
| **`rustport`** | **Web, Desktop & Backend → 8 Rust frameworks** | Deterministic scaffold (single-crate or `--workspace` monorepo), converted HTML/JSX/SFC UI (`rsx!`/`view!`/`html!`/`egui`/`iced`/`.slint`), `PORTING_MANIFEST.json`, `PORTING_STATE.json`, `PORTING_PLAN.md` | **Agent-safe** (read-only `--source`, `--dry-run`, no silent overwrites, zero external deps) → built as the starting point for humans and AI agents |

---

## Why Zero Dependencies?

`rustport` is written using **only the Rust standard library (`std`)**:
- No external crate downloads during compilation.
- Stripped release binary with no bundled runtime dependencies (size varies by target platform).
- No third-party crate dependencies to audit.

---

## Agent-Safety Guarantees

Commands enforce the following filesystem and CLI guardrails (see [AGENTS.md](./AGENTS.md) for the full agent contract):

- **Read-only source:** `--source` is never modified or deleted.
- **Strict output boundary:** `--output` must be explicit, cannot contain `..` traversal, cannot target protected system directories (Unix: `/`, `/bin`, `/boot`, `/dev`, `/etc`, `/lib`, `/lib64`, `/proc`, `/run`, `/sbin`, `/sys`, `/usr`, `/var`; Windows: drive roots such as `C:\`, `C:\Windows`, `C:\Program Files`, `C:\Program Files (x86)`, `C:\ProgramData`), and cannot overlap `--source` (same dir, child, or parent).
- **Symlink protection:** symlinks are skipped during scanning and asset copying; symlink source/output roots are rejected.
- **No silent overwrites:** existing files in `--output` are skipped unless `--force` is explicitly passed.
- **Preview mode:** `--dry-run` prints every planned action without touching the filesystem.
- **Never hangs on stdin:** if stdin is non-interactive and `--framework` is omitted, exits with code `2`.
- **Bounded limits:** `--max-files` (default `5000`) and `--max-bytes` (default `256 MiB`, cumulative across converted HTML/JSX/SFC sources and copied assets). `convert-html`/`convert-jsx`/`convert-sfc` input is capped at 8 MiB.
- **Portable generated names:** asset/module filenames are sanitized for every OS (Windows reserved names like `CON.png`, invalid characters, trailing dots/spaces, length caps) and case-insensitive collisions (`Logo.png` vs `logo.PNG` on NTFS/APFS) are deduped deterministically. Windows drive/UNC/backslash traversal and case-insensitive source/output overlap are refused on any host OS.
- **Deterministic exit codes:** `0` = success, `1` = runtime error, `2` = usage or safety violation.
- **Machine-readable output & adaptive human UI:** `--json` supported on `frameworks`, `scan`, `port`, `status`, `verify`, `update`, `setup`, and `doctor`. Human terminal output adapts to `IsTerminal`, `NO_COLOR`, and `TERM=dumb` (grouped ASCII tree for `scan` & `port --dry-run`, actionable `hint:` lines on exit code `2`, TTY-only `stderr` progress; zero ANSI codes on pipes or `--json`). Port JSON reports `truncated` and `skipped_with_reason`; no scanned file is dropped silently.

---

## Supported Target Frameworks

| ID | Framework | Category | Targets | Auto HTML/JSX/SFC Convert |
|---|---|---|---|---|
| `dioxus` | **Dioxus** | Cross-platform | Web WASM, Desktop, Mobile, SSR | Yes (`rsx!`) |
| `leptos` | **Leptos** | Web Fullstack | Web WASM, SSR, Hydration | Yes (`view!`) |
| `yew` | **Yew** | Web SPA | Web WASM, SSR | Yes (`html!`) |
| `egui` | **egui (eframe 0.31)** | Immediate Mode GUI | Desktop, Web WASM | Yes (Two-Tier GUI IR + Tailwind -> `src/converted/*.rs` + `src/ui_hints.rs`) |
| `iced` | **iced (0.13)** | Elm-like GUI | Desktop, Web WASM | Yes (Two-Tier GUI IR + Tailwind -> `src/converted/*.rs` + `src/ui_hints.rs`) |
| `slint` | **Slint (1.9)** | Declarative GUI | Desktop, Embedded, Web WASM | Yes (Two-Tier GUI IR + Tailwind -> `ui/converted/*.slint` + `build.rs` + `ui/app.slint` + `src/ui_hints.rs`) |
| `tauri` | **Tauri v2** | Hybrid Desktop | Desktop, Mobile (Rust + Web UI) | Keeps Web UI |
| `axum` | **Axum** | Backend / API | Server, API, SSR | Keeps Web UI |

Run `rustport frameworks` (or `rustport frameworks --json`) to read the full descriptions, **pros**, **cons**, and best-for guidance for every framework.

---

## Installation

### Option 1: Prebuilt Binary (Recommended for AI Agents)

Download the archive for your platform from [GitHub Releases](https://github.com/AnandaAp/rustport/releases/latest) (each archive includes the `rustport` binary, `README.md`, and `AGENTS.md`), verify `SHA256SUMS.txt` (or the per-archive `.sha256` sidecar), and place `rustport` on your `PATH`:

- **Linux:** `x86_64`, `aarch64` (`.tar.gz`)
- **macOS:** `x86_64`, `aarch64` (`.tar.gz`)
- **Windows:** `x86_64`, `aarch64` (`.zip`)
- **Android:** `aarch64` (`.tar.gz`)

```bash
# Example (Linux x86_64, latest stable release v0.3.3)
curl -fsSL https://github.com/AnandaAp/rustport/releases/download/v0.3.3/rustport-v0.3.3-linux-x86_64.tar.gz \
  | tar -xz
sudo mv rustport-v0.3.3-linux-x86_64/rustport /usr/local/bin/
rustport --help
```

### Option 2: Build from Source

Requires a Rust toolchain (`rustc` + `cargo`).

```bash
git clone https://github.com/AnandaAp/rustport.git
cd rustport
cargo test
cargo build --release
```

The compiled binary will be at `target/release/rustport`.

---

## Usage

### 1. List frameworks (with pros & cons)

```bash
rustport frameworks
rustport frameworks --json
```

### 2. Scan an existing Web or Desktop project (read-only)

```bash
rustport scan --source ./my-web-app
rustport scan --source ./my-web-app --json
```

### 3. Convert HTML to Rust UI markup

```bash
rustport convert-html --input ./index.html --target dioxus --component HomePage
rustport convert-html --input ./index.html --target leptos --component HomePage --mode snippet --interactive
rustport convert-html --input ./index.html --target yew --component HomePage
rustport convert-html --input ./index.html --target slint --component HomePage   # also: egui, iced
cat ./index.html | rustport convert-html --target dioxus --component HomePage
```

### 3b. Convert JSX/TSX to Rust UI markup

```bash
rustport convert-jsx --input ./src/App.tsx --target dioxus --component App
rustport convert-jsx --input ./src/App.tsx --target leptos --component App
cat ./src/App.tsx | rustport convert-jsx --target yew --component App
```

Fragments, component tags, `className`/`htmlFor` mapping, and self-closing tags are handled. `useState`/`useEffect`/`useRef` become target hook declarations (effect bodies and ref wiring stay as TODO comments), `{children}` renders through the target children prop, spread props (`{...props}`) become TODO placeholders naming the spread, and simple conditional classes (`className={cond ? "a" : "b"}`) become target conditional class expressions. Other `{expression}` children become `// rustport-expr: ...` placeholder comments and expression attributes become placeholder strings; logic is never evaluated and nothing is dropped silently.

### 3c. Convert Vue / Svelte / Astro SFC to Rust UI markup

```bash
rustport convert-sfc --input ./src/App.vue --target dioxus --component App
rustport convert-sfc --input ./src/App.svelte --target leptos --component App
cat ./src/Page.astro | rustport convert-sfc --format astro --target yew --component Page
```

Format is detected from the `--input` extension or set with `--format <vue|svelte|astro>` (required for stdin). Template markup converts like HTML; directives (`v-if`, `@click`, `on:click`, `client:load`, ...), expressions, and script/style/frontmatter blocks become placeholder comments, never silently dropped.

### 4. Port / scaffold into a new Rust project

```bash
# Interactive mode (human chooses framework with full pros/cons menu)
rustport port --source ./my-app --output ./my-app-rust --copy-assets

# Agent-safe preview (zero writes)
rustport port --source ./my-app --output ./my-app-rust \
  --framework dioxus --copy-assets --dry-run --json

# Execute scaffold (never overwrites existing files unless --force is passed)
rustport port --source ./my-app --output ./my-app-rust \
  --framework dioxus --copy-assets --json

# Generate standalone .rs file(s) only (no Cargo.toml, assets, manifest, state, or plan)
rustport port --source ./my-app --output ./my-app-rs \
  --framework dioxus --files-only --json

# Selective porting in small batches (non-matching UI files recorded as filtered_by_only)
rustport port --source ./my-app --output ./my-app-rust \
  --framework dioxus --only "src/pages/**/*.tsx" --dry-run

# Inspect read-only progress and next batch suggestions from PORTING_STATE.json
rustport status --output ./my-app-rust --limit 10 --json

# Verify output integrity (missing files, orphans, manifest drift, {{rustport:...}} placeholders)
rustport verify --output ./my-app-rust --strict --json

# Scaffold an explicit multi-crate Cargo workspace for a detected monorepo
# (default remains single-crate with a stderr hint; pass --no-workspace to silence)
rustport port --source ./my-monorepo --output ./my-workspace-rust \
  --workspace --dry-run --json

# Resume a previous port: leave converted modules untouched, retry skipped
# files under current limits, pick up new sources
rustport port --source ./my-app --output ./my-app-rust \
  --framework dioxus --copy-assets --resume --json
```

Optional `rustport.toml` (v1 or backward-compatible v2) in the source root (or current directory) sets defaults; precedence is `CLI flags > [workspace.members."<rel_path>"] > [workspace] > root v2 > root v1 > defaults`, and `--no-config` disables lookup. `scan` also performs bounded read-only monorepo workspace discovery (`package.json` `"workspaces"` and `pnpm-workspace.yaml`, up to `64` members):

```toml
config_version = 2
framework = "dioxus"
edition = "2021" # or "2024" for generated target crates (requires rustc >= 1.85)
copy_assets = true
max_files = 5000
exclude = ["dist/**", "*.log", "src/generated"]

[workspace]
mode = "multi" # or "single" (default)
shared_crate = "shared"

[workspace.members."apps/web"]
framework = "leptos"
crate_name = "web_app"

[mappings.components]
UiButton = "button"
UiLink = "a"

[mappings.attributes]
"UiButton.variant" = ""       # drop prop on UiButton only
"UiLink.goTo" = "href"        # rename before URL sanitization
"xlink:href" = "href"         # global attribute rename

[mappings.gui_tags]
UiButton = "button"           # map to closed 26-tag GUI allowlist
CardShell = "section"
```

Custom mapping tables (`[mappings.components]`, `[mappings.attributes]` with scoped `"Component.attr"` rules taking precedence over global `"attr"` rules, and `[mappings.gui_tags]`) are capped at `256` combined entries (`<= 128` chars per key/value), require `config_version = 2` (using them under `v1` emits a non-fatal warning), and apply strictly before URL/raw-HTML security filters during `rustport port`. If you downgrade a config containing quoted special-character keys (such as `"xlink:href"` or `"UiButton.variant"`) to `v0.3.3`, pass `--no-config`.

Unknown keys warn in scan/port output, malformed config exits `2`, and excluded files are reported (`excluded_files`), never silently dropped. With `--copy-assets`, images/fonts/media referenced from converted files (and from copied CSS `url(...)`) are copied under `assets/` with relative structure preserved, references in generated code are rewritten where they are simple string matches, and every mapping is recorded in `PORTING_STATE.json` under `assets` with `referenced_by`. Unreferenced public assets are copied as before. See the committed example: [examples/ported-react-app](./examples/ported-react-app/README.md) (hand-written React source plus the generated Dioxus scaffold; excluded from the crates.io package).

> Note: `--files-only` cannot be combined with `--copy-assets` or `--resume`. For HTML-convertible frameworks (`dioxus`, `leptos`, `yew`) with `.html`/`.jsx`/`.tsx`/`.vue`/`.svelte`/`.astro` files, it writes each converted `<page>.rs` directly into `--output`. For non-HTML frameworks (or when no convertible files exist), it writes `<pkg_name>.rs` from the framework template.

### 5. Self-check, update checks, agent setup, and shell completions

```bash
rustport doctor            # version, framework catalog, live guardrail checks
rustport doctor --json
rustport update            # interactive TTY: live HTTPS check + [y/N] cargo auto-upgrade + auto setup --refresh
rustport update --json     # offline-safe SemVer check (--latest / --release-json - / --no-prompt / /update)
rustport setup --refresh   # update only already-installed SKILL.md & MCP snippets after upgrading
rustport setup --refresh --update-local-plugins   # also refresh eligible unmanaged local Antigravity plugin bundles
rustport setup --list      # show supported harnesses & detected status (default: project scope; add -g for global)
rustport setup -a claude -a cursor --mcp --dry-run
rustport setup -a antigravity --plugin -g --yes
rustport setup -a hermes -g --yes
rustport setup -a claude -a cursor --plugin --symlink --dry-run
rustport setup --all --yes --json
rustport completions bash  # also: zsh, fish, powershell
```

Because `cargo install` does not execute interactive post-install hooks, running bare `rustport` (no subcommand) on the first interactive TTY launches the `rustport setup` wizard directly (default **project-level** scope, global via `-g` / `--global`; optional & independent `--mcp` / `--plugin` and `--skip-mcp` / `--skip-plugin`, plus `--copy` (default dedicated copy) or `--symlink` (canonical `.agents/skills/rustport` store with relative symlinks and Windows fallback); non-destructive — supports **8 harnesses** including **Hermes Agent**, and performs strictly read-only detection of existing harness plugin bundles and native MCP configs without ever editing user agent configs). Running a human subcommand on the first interactive TTY prompts once (`[y/N]`) on `stderr`, persisted via `onboarding_seen` in the global config dir. Non-TTY streams, `mcp`, `--json`, `--no-prompt`, `CI=true`, and `RUSTPORT_NO_ONBOARD=1` suppress auto-launch and prompts automatically.

### 6. MCP server mode (for coding agents)

`rustport mcp` runs a Model Context Protocol server over stdio (JSON-RPC 2.0,
zero dependencies), exposing 10 native tools (`scan`, `frameworks`, `doctor`,
`convert_html` supporting 6 targets `dioxus`/`leptos`/`yew`/`egui`/`iced`/`slint`, `mode`, `interactive`, and `known_classes` up to `1024` entries / `<= 128` chars with `{schema_version, framework, mode, code, warnings}` JSON envelope, `convert_jsx`, `convert_sfc`, `port` with `only`/`file`/`workspace`,
`status`, `verify`, and strictly offline `update`) plus built-in MCP `prompts` (`prompts/list`,
`prompts/get` with `port-project` and `continue-port` workflows). `port` is
dry-run by default; a real write requires `dry_run: false` together with
`confirm: true`.

MCP registry name: mcp-name: io.github.AnandaAp/rustport

Client configuration example (Claude Code / Muse / other MCP clients):

```json
{
  "mcpServers": {
    "rustport": {
      "command": "rustport",
      "args": ["mcp"]
    }
  }
}
```

---

## Generated Output Structure

```text
<output>/
├── Cargo.toml
├── build.rs                  # Auto-generated for slint (slint_build::compile("ui/app.slint"))
├── ui/                       # Auto-generated for slint (app.slint + converted/<page>.slint)
├── src/
│   ├── main.rs
│   ├── ui_hints.rs           # Native GUI layout & widget hints (egui / iced / slint)
│   ├── routes.rs             # Starter router stubs (routed web apps / axum)
│   ├── commands.rs           # Starter #[tauri::command] stubs (tauri)
│   └── converted/            # Auto-generated for dioxus / leptos / yew / egui / iced
│       ├── mod.rs
│       └── <page>.rs
├── assets/                   # Copied CSS & static files (when --copy-assets is passed)
├── PORTING_MANIFEST.json     # Structured inventory for AI agents
├── PORTING_STATE.json        # Converted modules, styles mapping + pending files for agent resume
└── PORTING_PLAN.md           # Step-by-step migration checklist with pros/cons
```

---

## Testing & Evidence

`cargo test --locked` runs **363 tests** (**291** library unit tests, **1** binary unit test, and **71** integration & E2E tests across [tests/porting_matrix.rs](./tests/porting_matrix.rs), [tests/cli_instrumentation.rs](./tests/cli_instrumentation.rs), [tests/fixture_corpus.rs](./tests/fixture_corpus.rs), and [tests/real_world_cases.rs](./tests/real_world_cases.rs)) covering the 12 scaffold matrix fixtures, an **8-project** real-world fixture corpus (Vite React TS, Next.js, Vue, SvelteKit, Astro, static site, Express -> Axum 0.8, and Electron -> Tauri v2), **10** seeded-LCG mutation fuzz suites (HTML, JSX, SFC, backend routes, Tauri IPC, native GUI hints, glob/exclude ReDoS, `PORTING_STATE.json`, file-based routes, and cross-OS path sanitization), semantic JSX/SFC conversion, custom `[mappings.*]` rules in `rustport.toml` v2 (pre-sanitization ordering, `unmapped_components` discovery, Levenshtein hints, `--resume` drift), Two-Tier native GUI interactive state/`onClick` lowering (`egui`/`iced`) and Slint `1.9` emission (`ui/converted/*.slint` + `build.rs` + `ui/app.slint` + `AppWindow` callback forwarding + `slint_callback_todo_count` + pure-`std` `verify` audit), stateless `convert-html` desktop GUI targets/`--mode`/`--interactive` + MCP JSON envelope/`warnings[]`/`known_classes`, pure-`std` Tailwind v3/v4 compiler, bounded React hooks (`hook_todo_count`), monorepo workspace discovery (`package.json` / `pnpm-workspace.yaml`) + explicit `--workspace` multi-crate Cargo scaffolding + `rustport.toml` v2 (`config_version = 2`, `edition = "2021"|"2024"`), MCP 32 KiB output cap & `port.workspace`, two medium-scale real-world examples, `rustport verify` CLI & MCP drift/placeholder checks, stable JSON `schema_version: 1` key-set snapshots, `rustport setup` (`--refresh`, opt-in `--update-local-plugins` with fail-closed marketplace/git/symlink/lock gates, `--copy` vs `--symlink` canonical store, Windows `1314` fallback, interactive onboarding & `CI`/`RUSTPORT_NO_ONBOARD` guards), `rustport update` interactive live check / safe auto-upgrade / post-upgrade local plugin refresh prompt, `rustport status`, selective `--only`/`--file`, MCP server tools & prompts, CSS/Tailwind/asset pipelines, `--files-only`, `--resume`, `doctor`, and `completions`.

| Stack / Language | Recommended Target | Scaffold Test |
|---|---|---|
| Static HTML/CSS/JS (Web) | `dioxus` | PASS |
| React (Web) | `dioxus` | PASS |
| Next.js (Web) | `leptos` | PASS |
| Vue (Web) | `yew` | PASS |
| Svelte (Web) | `dioxus` | PASS |
| Electron (Desktop) | `tauri` | PASS |
| Node.js Backend | `axum` | PASS |
| Python Desktop (Qt/Tk) | `egui` | PASS |
| Python Web Backend | `axum` | PASS |
| Go | `axum` | PASS |
| C/C++ | `slint` | PASS |
| C#/.NET | `iced` | PASS |

Full matrix, fixtures, and raw `cargo test` output: [docs/TEST_EVIDENCE.md](./docs/TEST_EVIDENCE.md).

```bash
cargo test                          # unit + integration tests
cargo test --test porting_matrix    # language/stack matrix only
```

---

## Documentation

- [AGENTS.md](./AGENTS.md) → Repo entry guide, operational contract, and safe workflow for AI coding agents.
- [CONTEXT.md](./CONTEXT.md) → Repo map: module graph, CLI flow, change-impact (`Hits` / `Does not hit`), and test gaps.
- [docs/TEST_EVIDENCE.md](./docs/TEST_EVIDENCE.md) → Recorded multi-language porting test evidence.
- [docs/JSON_SCHEMA.md](./docs/JSON_SCHEMA.md) → Stable JSON output schema (`schema_version: 1`), fields, types, and exit codes.
- [skills/rustport/SKILL.md](./skills/rustport/SKILL.md) → Reusable agent skill for porting projects with the `rustport` CLI.
- [CHANGELOG.md](./CHANGELOG.md) → Release history (Keep a Changelog format).
- [SECURITY.md](./SECURITY.md) → Vulnerability reporting policy.
- [docs/SECURITY_AUDIT.md](./docs/SECURITY_AUDIT.md) → `v0.1.2`-`v0.3.4` security audit scope, findings, hardening, and residual risks.
- [docs/ROADMAP.md](./docs/ROADMAP.md) → `v0.2.x` -> `v0.4.x` milestone plan and standing invariants.
- [examples/README.md](./examples/README.md) → Committed `source/` + `ported/` examples and previews for all 8 target frameworks (`Dioxus`, `Leptos`, `Yew`, `egui`, `iced`, `Slint`, `Tauri v2`, `Axum 0.8`).
- [examples/ported-react-app](./examples/ported-react-app/README.md) → Hand-written React source plus committed generated Dioxus scaffold.
- [examples/ported-sveltekit-tailwind-app](./examples/ported-sveltekit-tailwind-app/README.md) → Hand-written SvelteKit (Svelte 5 runes + Tailwind v4 + file-based routing) source plus committed generated Leptos scaffold.

### AI Agent & Plugin Support

This repository ships thin manifests/pointers that all route to [AGENTS.md](./AGENTS.md) and [skills/rustport/SKILL.md](./skills/rustport/SKILL.md):

| Agent / Tool | File(s) |
|---|---|
| **AGY (Antigravity)** | `plugin.json` |
| **Gemini CLI** | `gemini-extension.json`, [GEMINI.md](./GEMINI.md) |
| **Claude Code** | `.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json`, [CLAUDE.md](./CLAUDE.md) |
| **Muse** | `.muse-plugin/plugin.json`, [MUSE.md](./MUSE.md) |
| **Codex** | `.codex-plugin/plugin.json`, `.agents/plugins/marketplace.json` |
| **OpenCode** | `opencode.json` |
| **Hermes Agent** | `rustport setup -a hermes -g` (`~/.hermes/skills/rustport`, `mcp.hermes.yaml`, read-only `~/.hermes/config.yaml` detection) |
| **Grok** | `.grok-plugin/marketplace.json` |
| **Kimi** | `.kimi-plugin/plugin.json` |
| **Cursor / Windsurf / Copilot** | `.cursor/rules/rustport.mdc`, [.windsurf/rules/rustport.md](./.windsurf/rules/rustport.md), [.github/copilot-instructions.md](./.github/copilot-instructions.md) |

---

## License

[MITNC-1.0](./LICENSE) (MIT + NO CLAUDE License)
