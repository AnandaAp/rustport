# Test Evidence → Multi-Language Porting Matrix

Verification output from running `cargo test` on **Linux (`x86_64`)** for `rustport` v0.1.2-beta01, covering library unit tests (`src/lib.rs`) and CLI integration suites ([tests/cli_instrumentation.rs](../tests/cli_instrumentation.rs), [tests/porting_matrix.rs](../tests/porting_matrix.rs), and [tests/fixture_corpus.rs](../tests/fixture_corpus.rs)).

Every case runs three end-to-end steps against a temporary fixture under `target/rustport-matrix/` (cleaned up after each run; avoids macOS `/var/folders` hitting the `/var` safety block):

1. `rustport scan --source <dir> --json` (read-only stack detection & framework recommendations)
2. `rustport port --dry-run --copy-assets --json` (asserts exit `0` and **zero** files written)
3. `rustport port --copy-assets --json` (asserts `Cargo.toml`, `src/main.rs`, `PORTING_MANIFEST.json`, `PORTING_STATE.json`, `PORTING_PLAN.md`, and `src/converted/*.rs` when applicable)

## Supported Language & Stack Matrix

| # | Case ID | Fixture Files | Detected Stack | Recommended Target | Ported To | Auto HTML Convert | Result |
|---|---|---|---|---|---|---|---|
| 1 | `html_static` | `index.html`, `styles.css` | `Static HTML/CSS/JS (Web)` | `dioxus` | `dioxus` | Yes (`src/converted/index.rs`) | PASS |
| 2 | `react_vite` | `package.json`, `index.html`, `src/App.tsx` | `React (Web)` | `dioxus` | `dioxus` | Yes (`index.rs`, `app.rs` from JSX) | PASS |
| 3 | `nextjs` | `package.json`, `src/app/page.tsx` | `Next.js (Web)` | `leptos` | `leptos` | Yes (`page.rs` from JSX) | PASS |
| 4 | `vue` | `package.json`, `index.html`, `src/App.vue` | `Vue (Web)` | `yew` | `yew` | Yes (`index.rs`, `app.rs` from SFC) | PASS |
| 5 | `svelte` | `package.json`, `index.html`, `src/App.svelte` | `Svelte (Web)` | `dioxus` | `dioxus` | Yes (`index.rs`, `app.rs` from SFC) | PASS |
| 6 | `electron_desktop` | `package.json`, `index.html`, `main.js` | `Electron (Desktop)` | `tauri` | `tauri` | No (keeps Web UI) | PASS |
| 7 | `nodejs_backend` | `package.json`, `server.js` | `Node.js Backend` | `axum` | `axum` | No | PASS |
| 8 | `python_desktop` | `requirements.txt`, `app.py` | `Python Desktop (Qt/Tk)` | `egui` | `egui` | No | PASS |
| 9 | `python_web_backend` | `requirements.txt`, `main.py` | `Python Web Backend` | `axum` | `axum` | No | PASS |
| 10 | `go_backend` | `go.mod`, `main.go` | `Go` | `axum` | `axum` | No | PASS |
| 11 | `cpp_desktop` | `CMakeLists.txt`, `src/main.cpp` | `C/C++` | `slint` | `slint` | No | PASS |
| 12 | `csharp_dotnet` | `Program.cs` | `C#/.NET` | `iced` | `iced` | No | PASS |

*(Additional source extensions classified into `code_files_pending_port` during scan: `.java`, `.kt`, `.php`, `.rb`, `.rs`, `.js`, `.jsx`, `.ts`, `.tsx`, `.mjs`, `.cjs`, `.vue`, `.svelte`, `.py`, `.go`, `.c`, `.h`, `.cpp`, `.cc`, `.hpp`, `.cs`.)*

## HTML/JSX/SFC Markup Conversion & Safety Verification

- `convert_html_supports_all_markup_targets`: PASS (`dioxus` outputs `rsx!` with `view_box`, `leptos` outputs `view!`, `yew` outputs `html!` with snake_case `pub fn sample_page() -> Html`).
- `port_files_only_generates_only_rs_files`: PASS (`--files-only` writes only `<page>.rs` for HTML targets or `<pkg_name>.rs` for non-HTML targets with no `Cargo.toml`/`src/`/manifest/plan; `--files-only --dry-run` writes nothing; `--files-only --copy-assets` exits `2`).
- `enforces_safety_blocks_with_exit_code_2`: PASS (`--output` overlapping `--source` and `../unsafe-out` traversal both exit `2`).
- JSX conversion: PASS (`convert-jsx` fragments/components/`className` mapping, expression placeholders, generics/comparisons/strings ignored; scanner detects Angular/Astro/Nuxt/SvelteKit).
- `doctor --json`: PASS (catalog, blocked system dir, source overlap, symlinked parent, dry-run no-writes; exit `0`).
- `completions` for bash/zsh/fish/PowerShell: PASS (all commands and flags present; unknown shell exits `2`).
- Bounded convert input: PASS (input over 8 MiB exits `2` for all convert commands).
- Port honesty: PASS (`truncated` + `skipped_with_reason` in port JSON; invalid UTF-8 accounted; handwritten converted modules not claimed in `PORTING_STATE.json`).
- JSX converter audit fixes: PASS (explicit void close keeps wrapper, regex literals opaque, line comments in tags, `yield`/`await`, SVG camelCase attrs, boolean attrs, depth-cap comment).
- Scanner audit fixes: PASS (dependency-key parsing, keywords/scripts false positives rejected, extension/monorepo/`src-tauri` fallbacks, nofollow config checks).
- SFC conversion: PASS (Vue directives/nested template, Svelte `{#if}`/`{#each}`/events, Astro frontmatter; script/style noted as placeholders; porter converts `.vue`/`.svelte`, non-HTML targets account SFC as `framework_no_html_target`).
- Resume mode: PASS (done modules untouched with `already_done`, skipped retried after cap raised, new sources converted, dry-run plans only; malformed/traversal/wrong-framework state exits `2` with state untouched).
- CSS pipeline: PASS (copied CSS recorded in state `styles` with `used_by`, plan Styles section, module header comments; no-CSS projects unchanged; uncopied CSS keeps `copy_assets_not_requested` accounting).
- Fixture corpus: PASS (6 hand-written project trees under `tests/fixtures/` scan with expected stacks; dry-run port accounts every HTML/JSX/SFC/CSS/asset file with zero skips and zero writes; one real port writes non-empty modules).
- Converter fuzz: PASS (seeded LCG mutation, 2,400 cases each for JSX and SFC converters across dioxus/leptos/yew; no panic, output always produced).
- Semantic JSX conversion: PASS (`useState` -> dioxus `use_signal` / leptos `signal` / yew `use_state`, DOM handlers -> target handler syntax with TODO body, `.map` -> dioxus `for` / leptos `For` with key closure / yew iterator `html!`, `&&`/ternary -> dioxus `if`/`else` / leptos `Show`+fallback / yew `if` expression, identifier children as expressions; complex conditions keep structure with a TODO and `true` placeholder).
- MCP server mode: PASS (stdio JSON-RPC `initialize`/`ping`/`tools/list`/`tools/call` for 7 tools, `structuredContent` for JSON results, malformed line -> `-32700`, unknown method -> `-32601`, notifications silent, `port` write refused without `dry_run: false` + `confirm: true`).

## Dogfood: Two Real Projects (v0.1.2-beta01)

Read-only `scan --json` and `port --dry-run --json` (dioxus + leptos) against
two real React/Vite projects, plus real ports into a temp output for output
inspection. Sources were never modified.

| Project | Files | Stacks | Converted | Copied (css+assets) | Skipped w/ reason | Truncated |
|---|---|---|---|---|---|---|
| Portfolio site (React 19 + Vite + Tailwind) | 39 | React, Vite | 13 | 9 | 0 | no |
| Gamelan analysis frontend (React 18 + Vite) | 34 | React, Vite | 10 | 16 | 0 | no |

Findings fixed in beta01:

- Public videos (`.mp4`/`.webm`, 10 files), `robots.txt`, `sitemap.xml`,
  `public/index.md`, and lottie JSON under `src/assets/` were in no scan
  bucket: not copied, not pending, not skipped. Media/text extensions are
  now assets, data files under `public/`/`assets/` are assets, and every
  remaining file is listed in scan `other_files` and `PORTING_STATE.json`
  pending as `unclassified`. Both projects now account for every file.
- Component/module/prop names were flattened (`ScrollReveal.tsx` ->
  `scrollreveal.rs` / `Scrollreveal`, `currentTheme` -> `currenttheme`).
  Names now keep word boundaries (`scroll_reveal.rs` / `ScrollReveal`,
  `current_theme`).
- Ternary/`&&` JSX branches (mobile nav, theme icons) collapsed into
  truncated placeholder comments, losing whole subtrees. They now render
  as target conditional structure (see semantic conversion above).
- HTML `<title>` vanished with `<head>`; it now surfaces as a
  port-to-head comment. JSX `ref` attributes became invalid `ref:` attrs;
  they are TODO comments on dioxus/leptos now.
- `useState(null)` produced invalid `signal(null)`; it maps to `None`.
  `onDragEnter`/`onDragLeave` and leptos plain-element `key` attrs are
  handled instead of leaking camelCase attribute names.

Scoped down (honest limits, not fixed):

- Expression attributes (template-literal `className`, `aria-label={...}`)
  and complex child expressions (chained `.map` with block bodies,
  `useEffect`/`useRef` logic, custom hooks) remain visible placeholders;
  placeholder comments dropped from 16 to 7 in the portfolio port and the
  remaining ones are genuinely non-trivial logic.
- `index.html` conversion keeps body markup only (plus the title comment);
  meta tags, preloads, and the module script tag need manual head wiring.
- Generated components are scaffolds: state declarations and handler
  signatures exist, but handler bodies, effects, and data flow are TODOs
  for the porter. No claim that generated code compiles unedited.

## Raw `cargo test` Summary

```text
     Running unittests src/lib.rs
running 92 tests
test result: ok. 92 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.47s

     Running tests/cli_instrumentation.rs
running 13 tests
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.09s

     Running tests/fixture_corpus.rs
running 2 tests
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s

     Running tests/porting_matrix.rs
running 4 tests
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.07s
```

*(Tests in `tests/cli_instrumentation.rs` cover `--version`/`--help`, invalid usage/limits, JSON `schema_version: 1`, stdin sanitization, symlink guards, bounded convert input, `doctor`, `completions`, MCP stdio protocol, and malicious project-name escaping.)*

## Reproduce Locally

```bash
cargo test
cargo test --test porting_matrix
```
