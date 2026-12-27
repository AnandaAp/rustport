# Security Audit -> v0.1.2

Full-codebase audit performed for the beta03 release: threat model,
per-OS path handling, parser and MCP robustness, dependency and
workflow supply chain. Every real hole found was patched in the same
release with a regression test. Severity order below is the order
fixes were prioritized.

## Scope and method

- Read every module in `src/` (scan, port, resume, config, asset
  pipeline, converters, JSON, MCP, doctor, templates, completions).
- Threat model: an untrusted source tree (hostile filenames, symlinks,
  `rustport.toml`, `PORTING_STATE.json`, markup), an untrusted MCP
  client, and a hostile or careless CLI invocation. The operator's own
  account and the generated scaffold's dependencies are out of scope.
- Verified there is no shell-out anywhere: no `std::process::Command`
  in `src/`, and no `unsafe` blocks. All file writes go through the
  guarded helpers in `src/safety.rs`. *(Historical v0.1.2-v0.2.5 invariant; as of
  v0.3.0, `std::process::Command` is strictly isolated to `src/update.rs` with an
  explicit binary allowlist and zero shell invocations — see `v0.3.0 Security Audit`
  below.)*
- Dependencies: `Cargo.lock` contains exactly one package (rustport
  itself); zero third-party crates, so there is no crate CVE surface.
  `cargo audit` was not available in the audit environment and was
  not installed into the repo; with zero dependencies it has nothing
  to check beyond the lockfile fact above.

## Findings and fixes (severity order)

### High

1. **Doctor temp-dir adoption (symlink pre-plant -> arbitrary write +
   recursive delete).** `doctor` created a predictable temp directory
   with `create_dir_all`, wrote into it, and removed the whole tree
   afterwards. A pre-planted symlink at that path would redirect the
   writes and the recursive delete into the link target. Fixed:
   exclusive `create_dir` with retry suffixes; an existing path is
   never adopted.
2. **Case-insensitive source/output overlap bypass (Windows, macOS
   APFS).** Overlap checks compared path components case-sensitively,
   so an output path differing only in case from the source (for
   example `SRC/out` vs source `src`) passed validation and wrote
   inside the read-only source on case-insensitive filesystems.
   Fixed: component-wise case-insensitive prefix checks on Windows
   and macOS/iOS; the helper is unit-tested on Linux.
3. **Windows system paths only blocked on drive C:.** `D:\Windows`,
   other drive roots, UNC share roots, and root-relative `\Windows`
   were not refused, and on Unix hosts a Windows path was joined onto
   the cwd before checking. Fixed: drive/UNC/root-relative rules for
   any drive letter, applied to the raw path string on every host OS.

### Medium

4. **Unbounded reads/copies after metadata checks (TOCTOU growth).**
   Converted sources were read with `read_to_end` and assets copied
   without a during-copy cap, so a file growing after its size check
   could exceed `--max-bytes` without limit. Fixed: bounded reads
   (`take(cap + 1)`) everywhere, over-cap partial asset copies are
   removed and reported as `byte_cap_exceeded`, and converted sources
   plus copied assets now share one cumulative byte budget as
   documented.
5. **Generated filenames not portable (reserved/invalid/colliding).**
   Asset copies kept source names verbatim: `CON.png`, trailing
   dots/spaces, invalid characters, overlong components, and
   case-insensitive collisions (`Logo.png` vs `logo.PNG`) broke or
   silently merged on Windows/macOS. Fixed: `src/paths.rs` sanitizes
   every generated component (reserved device names with any
   extension, invalid/control characters, trailing dots/spaces,
   100-byte component cap) and dedupes case-insensitive file and
   directory collisions deterministically (`__2`, `__3`, ...).
   Module/package names `con`/`aux`/... also gain a suffix.
   `safe_join` additionally refuses backslash traversal, drive/UNC
   relative paths, and reserved components as defense in depth.
6. **Resume state backslash traversal.** `is_safe_rel_path` split only
   on `/`, so `..\evil` in `PORTING_STATE.json` passed validation
   (a traversal segment on Windows). Fixed: both separators checked,
   drive/UNC/control rejected, `assets` entries validated, and the
   duplicate hand-rolled state JSON parser was replaced with the
   shared hardened parser (see 8).
7. **Config file as a new attack surface.** `rustport.toml` (new in
   beta03) is read from the untrusted source root. Bounded by design:
   64 KiB cap, line/entry/pattern caps, symlinked config refused,
   exclude patterns must be relative (no absolute/drive/UNC/`..`),
   glob matching is dynamic-programming (no exponential
   backtracking), unknown keys warn instead of acting, malformed
   config exits 2, and `--no-config` disables lookup. Excluded files
   are reported in scan/port output and state, never silently
   dropped, and still count toward the traversal cap.
8. **JSON parser ambiguity and amplification (MCP + resume).**
   Duplicate object keys were first-wins (request ambiguity),
   numbers accepted non-JSON forms (`01`, `1.`) and overflowed to
   infinity (which then serialized as invalid JSON), and a document
   could contain unbounded tiny values. Fixed: duplicate keys
   rejected, strict number grammar, non-finite rejected, 100,000
   node cap on top of the existing depth cap of 64.
9. **MCP argument injection and batch amplification.** Unknown tool
   arguments were silently ignored (a misspelled or injected
   `force: true` looked accepted), JSON-RPC batches were unbounded,
   and path/component arguments had no length cap. Fixed: unknown
   arguments are an error, batches cap at 64 items, path arguments
   cap at 4096 characters without control characters, component
   names cap at 128. Existing gates kept: 16 MiB line cap, 8 MiB
   convert cap, port dry-run by default with `confirm: true`
   required to write.
10. **Convert input followed symlinks and could hang on FIFOs.**
    `convert-html/jsx/sfc --input` used plain `File::open`. Fixed:
    regular-file, no-follow open like every other rustport read;
    symlink input is a safety block (exit 2).

### Low

11. **Absurd limits sized allocations.** `--max-files`/`--max-bytes`
    accepted `usize::MAX`/`u64::MAX`, which sized traversal caps.
    Fixed: validated ranges (max-files 1..=1,000,000, max-bytes
    1..=16 GiB) in CLI, config, MCP, and the library entry points.
12. **Scanner silent drops and unbounded directory listing.**
    Unreadable directory entries were filtered out silently and one
    huge directory was collected without a cap. Fixed: unreadable
    entries are counted in `skipped_dirs`, entry collection is
    capped relative to `--max-files` with `truncated` set.
13. **Output-root creation traversed symlinks.** Missing output
    ancestors were created with `create_dir_all`. Fixed: stepwise
    creation refusing symlinked components.
14. **Workflow supply chain.** Actions were already pinned by full
    SHA. Gaps fixed: top-level least-privilege `permissions`
    (`contents: read`) in both workflows, build jobs read-only, the
    release job keeps only `contents: write` (cache purge stays in
    its own `actions: write` job), `secrets: inherit` removed from
    the reusable CI call, `persist-credentials: false` on every
    checkout, and `--locked` on every cargo build/test/check (the
    previous `cargo test --locked || cargo test` fallback masked
    lockfile drift and was removed).

## Per-OS path findings

- **Windows:** drive letters any letter (not only C:), UNC share
  roots, root-relative system dirs, backslash traversal segments,
  reserved device names (`CON/PRN/AUX/NUL/COM1-9/LPT1-9`, any
  extension, superscript forms), invalid characters `<>:"|?*` plus
  control characters, trailing dots/spaces, and case-insensitive
  NTFS collisions are all handled and unit-tested by simulating the
  rules on Linux; `cfg(windows)` tests cover the live paths in CI.
- **macOS/iOS:** case-insensitive APFS overlap and generated-name
  collisions handled as above; `/private/etc`, `/private/var`,
  `/System`, `/Library`, and `/Applications` are blocked output
  prefixes, and canonicalization resolves `/etc` -> `/private/etc`
  style aliases before overlap checks. `/private/tmp` stays allowed
  (it is the real temp dir).
- **Linux/Android:** symlinks are never followed for reads, writes,
  directory creation, config, or assets (`O_NOFOLLOW` where
  available, including Android arm64 flag values); case-sensitive
  names that would collide elsewhere are deduped anyway so the
  scaffold stays portable; `/root` added to blocked prefixes.
- **Generated projects (Android/iOS targets):** every generated
  filename passes the strictest common denominator above, and
  JSON/state output paths use forward slashes. One deliberate
  exception: a Unix source filename containing a backslash is
  reported faithfully in scan output (the backslash is a filename
  character there, not a separator); generated targets never contain
  backslashes.

## Residual risks (honest limits)

- **TOCTOU races remain possible** between path validation and file
  creation by a local attacker with write access to the output tree.
  Mitigations in place: no-follow opens, exclusive creation when not
  `--force`, stepwise directory creation, canonical containment
  re-checks. Fully race-free directory-relative operations would
  need `openat2`-style APIs std does not expose portably; on Windows
  there is no `O_NOFOLLOW` equivalent in std, so the overwrite path
  relies on the pre-check plus create/truncate.
- **`--force` overwrites through hardlinks** by design: it truncates
  the target file, so other hardlinks to it see the new content.
  Without `--force`, existing files are never touched.
- **Absolute source/output paths appear in JSON and manifest output**
  (`root`, `output_dir`, `source_root`). That is the documented
  machine-readable contract; do not publish manifests from private
  machines without scrubbing (the committed example was scrubbed).
- **Converter placeholders are not a sandbox:** generated code is a
  scaffold for review, and source expressions are carried as TODO
  comments/placeholders, never executed by rustport.
- **Release workflow still installs one unpinned apt package**
  (`gcc-aarch64-linux-gnu`) on the Linux ARM64 job; pinning an apt
  version would break as the runner image rolls. Actions themselves
  are SHA-pinned.
- `cargo audit` was unavailable in the audit environment (see
  Scope); the zero-dependency lockfile is the control.

## Follow-up Hardening -> v0.1.5

A second security pass before the `v0.2.x` roadmap closed five
additional supply-chain, parser, and filesystem edge cases:

1. **Release pipeline supply-chain & token scoping (`.github/workflows/release.yml`):**
   Pinned `mcp-publisher` to `v1.8.41` with SHA-256 verification
   (`19c312e8ca959461cdcd66dd64439a0cbfba0ba0ad546faf9ab2b69d66955821`),
   split `publish-crate` and `publish-mcp` into separate jobs (with
   `publish-mcp` depending on `publish-crate` and scoped `id-token: write`
   without exposing `CARGO_REGISTRY_TOKEN`), and hardened the `ziglink/cc`
   wrapper to use bash arrays rather than unquoted `$@` word splitting.
2. **Zero-`Vec<char>` streaming JSON parser (`src/json.rs`):**
   Replaced `Vec<char>` allocation (4x memory amplification on ASCII
   inputs) with a `&[u8]` byte-slice cursor (`parse_json`), preserving
   strict duplicate-key, number-grammar, depth (`64`), and node (`100,000`)
   limits.
3. **Atomic `--force` overwrites (`src/safety.rs`, `src/porter/`):**
   Replaced in-place truncation during `--force` overwrites and asset
   copies with `StagedFile` (exclusive temp file in the target directory +
   atomic `rename`), preventing partial/corrupted files on crash or cap
   breach and avoiding overwriting through existing hardlinks.
4. **Strict `--component` identifier validation (`src/safety.rs`, `src/main.rs`, `src/mcp.rs`):**
   Added `validate_component_name` (valid Rust identifier, non-keyword,
   `<= 128` chars) to block code/syntax injection via `--component` in CLI
   and MCP `convert_*` tools (exit `2` on invalid input).
5. **Expanded symlink & traversal tests:**
   Added unit and CLI instrumentation tests covering `validate_component_name`,
   `StagedFile` atomic replacement, and byte-slice JSON edge cases.

## Follow-up Hardening -> v0.2.0-alpha03

A third security pass hardened the expanded `v0.2.0` JSX/HTML/SFC
conversion pipeline against code-injection, sentinel spoofing, and
browser XSS patterns:

1. **Sentinel spoofing & Rust code-injection defense (`src/html_parser.rs`, `src/jsx_convert.rs`, `src/html_convert.rs`):**
   Stripped internal AST sentinel control bytes (`\u{1}`, `\u{2}`, `\u{3}`)
   at HTML/SFC and JSX string-literal parser boundaries so untrusted source
   attributes can never forge `VALUE_EXPR_SENTINEL`, `TEMPLATE_EXPR_SENTINEL`,
   `BOOL_EXPR_SENTINEL`, or `\u{1}bool`/`\u{1}omit` directives. Added
   renderer-side `is_safe_rust_member_path`, `sanitize_rust_ident`, and
   `is_safe_rust_prop_type` validation on `VALUE_EXPR_SENTINEL`,
   `TEMPLATE_EXPR_SENTINEL`, `Node::Expr`, `Node::List`, `ComponentProp`,
   and `dioxus_attr_name` as defense in depth for both CLI and library callers.
2. **Dangerous URL scheme neutralization (`src/html_convert.rs`):**
   Detects `javascript:`, `vbscript:`, and `data:text/html` (ignoring
   case and embedded ASCII whitespace/control characters) on `href`, `src`,
   `action`, `formaction`, and `xlink:href` across Dioxus, Leptos, and Yew,
   neutralizing the emitted attribute value (`"#"` or `""`) and emitting a
   visible `// SECURITY: blocked dangerous URL scheme (...)` comment while
   preserving benign URLs (such as `https://` and `data:image/...`).
3. **Raw HTML sink guardrails (`src/html_convert.rs`, `src/sfc_convert.rs`):**
   Flags `dangerouslySetInnerHTML`, `v-html`, `set:html`, `srcdoc` (beta02), and Svelte `{@html ...}` (beta01 SFC parity) with an
   explicit `// SECURITY: raw HTML sink (...) requires sanitization before porting`
   comment instead of forwarding raw HTML attributes into generated Rust UI.
4. **Identifier sanitization for `$`-prefixed TS props (`src/jsx_convert.rs`, `src/html_convert.rs`):**
   Normalizes `$`-prefixed and non-identifier prop names (e.g. `$active`,
   `$$id`) and Rust keywords into valid Rust identifiers across all three
   markup targets, backed by new security regression tests.
## Follow-up Hardening -> v0.2.1

A fourth security pass audited all `v0.2.1` additions (SFC semantic parity,
CSS/Tailwind wiring, file-based routing) and CI/release workflows:

1. **SFC forged internal token neutralization (`src/sfc_convert.rs`):**
   Neutralizes attacker-supplied `data-rp-*` attributes and `__RP_SFC_*`
   comment markers before Stage A -> Stage B lowering, and caps recursive SFC
   template traversal at `MAX_SFC_DEPTH = 64` (covered by unit, E2E, and
   seeded-LCG mutation tests).
2. **Router hardening (`src/porter/routes.rs`):**
   Ignores framework-private `_`-prefixed directories/files in Next.js and
   Astro, reserves `NotFound` and shifts Yew fallback to `/_not_found` when a
   project defines `/404`, and uses exact segment matching for Dioxus
   catch-all parameters (`is_catch_all_param`).
3. **Stylesheet comment & asset rewrite hardening (`src/porter/mod.rs`):**
   Sanitizes `style.copied_to` and `style.source` with
   `safety::escape_rust_str` in generated `// Stylesheet:` headers, and limits
   `asset_rewrites` to escaped quoted string literals (`"original"` ->
   `"copied_to"`) capped at 512 entries.
4. **HTML attribute & Markdown inline escaping (`src/templates.rs`, `src/porter/plan.rs`):**
   Escapes `'` (`&#39;`) and strips ASCII control characters in
   `escape_html_attr`, and applies `escape_md_inline` / `escape_md_cell`
   across all user-derived paths in `PORTING_PLAN.md`.
5. **Bounded interactive stdin (`src/frameworks.rs`):**
   Caps `prompt_framework()` stdin reads via `Read::take(1024)`.
6. **Workflow & supply-chain hardening (`.github/workflows/ci.yml`, `.github/workflows/release.yml`):**
   Eliminated all `${{ ... }}` expression interpolations inside `run:` shell
   blocks (moved to `env:` variables) and added SHA-1 checksum verification
   (`5107f898313790e449e87eee2183d9a20602dee9`) for the Android NDK r30
   (`30.0.16248370`, API 37) Linux download fallback.
7. **MCP JSON-RPC 2.0 & tool-boundary hardening (`src/mcp.rs`):**
   Enforces JSON-RPC `2.0` object envelopes, validates `id` types and length
   (`<= 256` chars, no control chars, rejecting object/array IDs without
   reflecting them), rejects empty batches (`[]`) with `-32600`, negotiates
   `initialize.protocolVersion` against an explicit allowlist instead of
   echoing untrusted strings, truncates reflected names in error messages,
   rejects whitespace-only paths, validates `SafetyLimits` in MCP `scan`/`port`,
   and advertises `additionalProperties: false` on every tool schema.

## `v0.2.2` Security Audit & Hardening (`alpha03` + `beta02`)

Cumulative audit across `status`, `update`, selective `--only`/`--file`, MCP
`prompts`, and adaptive CLI UI (`src/ui.rs`):

1. **Offline-safe `update` hardening (`src/update.rs`, `src/main.rs`, `commands/update.{md,toml}`):**
   Enforces strict `is_safe_release_url` matching `{repo}/releases/tag/<safe_tag>`,
   rejects draft GitHub releases, strips UTF-8 BOMs, blocks `..` traversal,
   protected system directories, and UNC/NT device paths (`\\...`, `//...`)
   before `fs::symlink_metadata`, refuses interactive TTY hangs on
   `--release-json -`, rejects duplicate `--latest`/`--release-json` flags,
   pins `--proto '=https' --tlsv1.2` in `check_command`, and includes
   prompt-injection guardrails in agent `/update` slash commands.
2. **Terminal escape & control-character sanitization (`src/ui.rs`):**
   Neutralizes C0/DEL/C1 control characters (including `\x1b` ESC, `\r`, `\x07`
   BEL, and `\u{009B}` CSI) via `sanitize_terminal_text` across grouped trees,
   TTY progress labels, and human CLI output while guaranteeing zero ANSI escape
   codes on pipes, `NO_COLOR`, `TERM=dumb`, and `--json`.
3. **Read-only `PORTING_STATE.json` validation (`src/porter/state.rs`):**
   Reads state via `open_file_nofollow` with a 16 MiB cap and rejects control
   characters or oversize entries in `warnings` (`> 1024` bytes) and
   `skipped_with_reason[].reason` (`> 256` bytes).
4. **Selective `--only`/`--file` bounds (`src/porter/mod.rs`, `src/config.rs`):**
   Caps filter lists at `MAX_ONLY_PATTERNS = 64`, reuses `validate_exclude_pattern`
   (blocking absolute paths, drive letters, `..`, and `**` > 4), and evaluates
   matches with the dynamic-programming `glob_match` engine (immune to ReDoS).
5. **MCP `prompts/get` breakout prevention (`src/mcp.rs`):**
   Validates prompt names, allowlisted argument keys, framework IDs, `only`
   globs, and `limit` bounds (`1..=100`), rejects backticks/quotes/control
   characters in `source`/`output`/`only` with `-32602`, and JSON-escapes
   embedded path snippets.

## `v0.2.3` Security Audit & Hardening (`alpha01`–`beta02`)

Cumulative security & adversarial audit across Axum 0.8 backend route
extraction (`src/porter/backend_routes.rs`), Electron -> Tauri v2 IPC stub
extraction (`src/porter/tauri_ipc.rs`), the enhanced interactive CLI wizard
(`src/frameworks.rs`, `src/main.rs`), router dependency sync (`src/templates.rs`),
and Markdown plan escaping (`src/porter/plan.rs`):

1. **Axum 0.8 / `matchit` prefix-param & catch-all trie canonicalization (`src/porter/backend_routes.rs`):**
   Added a segment-trie canonicalizer (`RouteTrieNode`) that unifies conflicting
   parameter names across distinct route skeletons sharing a dynamic prefix
   (e.g., `/users/{id}/posts` and `/users/{user_id}/comments`) and conflicting
   catch-all names under the same parent prefix, preventing `matchit` 0.8
   startup panics. Mid-path wildcards downgrade to single-segment params,
   `any(...)` is always ordered first in chained `MethodRouter`s, tuple arity
   caps at 16 (`Path<Vec<(String, String)>>` fallback), and only head routing
   constructors are imported.
2. **Bounded route/IPC extraction & comment/lexer hardening (`src/porter/backend_routes.rs`, `src/porter/tauri_ipc.rs`):**
   Enforces `MAX_ROUTE_PATH_LEN = 512`, `MAX_ROUTE_PARAMS = 32`,
   `MAX_HANDLER_NAME_LEN = 96`, `MAX_BACKEND_ROUTES = 512`, `MAX_IPC_COMMANDS = 256`,
   `MAX_CHANNEL_LEN = 128`, `MAX_SOURCES_PER_CMD = 8`, per-file (`256 KiB`) and
   cumulative (`4 MiB`) byte caps via `open_file_nofollow` + post-open `fstat`.
   Shares `strip_c_comments_line` across Express, Go, and Electron IPC scanners
   with language-accurate backtick escape handling (`true` for JS/TS template
   literals, `false` for Go raw strings) and guards `__cmd__*` Tauri macro
   collisions. Both extractors are covered by seeded-LCG mutation/fuzz tests.
3. **Interactive wizard stdin & terminal reflection hardening (`src/frameworks.rs`, `src/main.rs`):**
   Strict fail-fast exit `2` on non-TTY stdin and `--json` without `--framework`,
   bounded `1024`-byte line reads rejecting EOF and oversize lines, prompts
   written to `stderr`, and `sanitize_prompt_echo` stripping C0/DEL/C1 control
   characters (including ANSI ESC/OSC/CSI) and Unicode bidi overrides (capped at
   64 chars) before reflecting invalid input in error messages.
4. **Porter byte-budget accounting & `--resume` consistency (`src/porter/mod.rs`, `src/porter/plan.rs`):**
   Debits `tauri_ipc` read bytes from the shared `byte_budget_used` ceiling,
   emits explicit warnings when `--resume` without `--force` creates
   `src/routes.rs` or `src/commands.rs` alongside preserved `Cargo.toml`/`src/main.rs`,
   and strips control/bidi/line-separator characters plus escapes `\`, `|`, and
   backticks in `PORTING_PLAN.md`.

## `v0.2.4` Security Audit & Hardening (`alpha01`–`rc03`)

Cumulative stabilization, update-confirmation safety, Unicode path filtering,
and template-literal lexing hardening built on the `v0.2.3` baseline:

1. **Interactive update confirmation & terminal escape hardening (`src/update.rs`, `src/main.rs`):**
   Separates `ErrorKind::Runtime` (exit `1`) from `ErrorKind::Safety` (exit `2`)
   on update prompt I/O failures vs. EOF/oversize/invalid responses, adds a
   symmetric 3-stream TTY guard (`stdin`/`stdout`/`stderr`), guards
   `--release-json -` against non-TTY hangs, and short-circuits TTY probing
   lazily via `should_prompt_update<F>`. Expands `sanitize_update_echo` to strip
   DCS/APC/PM/SOS sequences (terminated by 7-bit `ESC \` or 8-bit C1 `U+009C`
   ST) and ISO-2022 charset designations (`(`, `)`, `*`, `+`, `-`, `.`, `/`),
   sanitizes both `current` and `latest` version strings before writing the
   prompt, and aligns `format_upgrade_instructions` with MCP `update` (local
   plugin refresh + `rustport --version` verification).
2. **Unicode BiDi, C1, `Cf` & Default Ignorable path neutralization (`src/paths.rs`):**
   Extends `is_hidden_or_bidi` to neutralize C0/C1 controls, soft hyphens, BiDi
   controls, zero-width characters, invisible fillers (`U+115F..=U+1160`,
   `U+17B4..=U+17B5`, `U+2800`, `U+3164`, `U+FFA0`), remaining Unicode `Cf` /
   Default Ignorable format controls (`U+0600..=U+0605`, `U+06DD`, `U+070F`,
   `U+0890..=U+0891`, `U+08E2`, `U+110BD`, `U+110CD`, `U+13430..=U+1343F`,
   `U+1BCA0..=U+1BCA3`, `U+1D173..=U+1D17A`, `U+FFF0..=U+FFF8`), and the full
   Plane 14 tag/variation-selector-supplement block (`U+E0000..=U+E0FFF`).
3. **Multi-line JS/TS template-literal lexing & depth capping (`src/porter/backend_routes.rs`, `src/porter/tauri_ipc.rs`):**
   Tracks multi-line backtick strings across lines while keeping single-line
   interpolated literals (e.g., ``app.get(`/users/${id}`, h)``) intact verbatim,
   truncates unclosed template tails after closing `}` at EOL so embedded fake
   routes cannot leak, and enforces `MAX_TPL_DEPTH = 256` on `tpl_expr_stack` to
   prevent unbounded allocation on adversarial nested `${` inputs.
4. **Expanded mutation fuzzing & fixture corpus (`src/config.rs`, `src/porter/routes.rs`, `src/porter/state.rs`, `src/paths.rs`, `tests/fixture_corpus.rs`):**
   Extends seeded-LCG fuzz coverage to 9 core surfaces (glob/exclude ReDoS,
   `PORTING_STATE.json`, file-based routes, and cross-OS path sanitization) and
   adds `express-api` (Axum 0.8) and `electron-app` (Tauri v2) end-to-end
   fixtures with balanced-syntax guardrails.

## `v0.2.5` Security Audit & Hardening (`alpha01`–`rc03`)

Cumulative multi-pass EGM Goldfish security audit across the new first-run
onboarding and `rustport setup` module (`src/setup.rs`), CLI integration
(`src/main.rs`), and shared terminal sanitizer (`src/update.rs`):

1. **Symlink-safe directory walks & Windows NTFS reparse-point/junction guards (`src/setup.rs`):**
   Replaced raw `fs::create_dir_all` with `validate_config_dir_no_symlink` (read-only
   for `--dry-run`) and `ensure_config_dir_no_symlink` (stepwise `create_dir_all_no_symlink`),
   classifying Unix `ENOTDIR (20)` and Windows `ERROR_DIRECTORY (267)` as safety
   blocks (`ErrorKind::Safety`). Added `is_windows_reparse_point`
   (`FILE_ATTRIBUTE_REPARSE_POINT = 0x0400`) in both `plan_or_create_skill_symlink`
   and `write_or_plan_file` so Windows NTFS directory junctions cannot bypass
   `is_symlink()`.
2. **Atomic pre-validation & non-destructive symlink/copy installation (`src/setup.rs`):**
   Pre-validates all MCP snippet targets (`<config_dir>/<fname>`), dedicated copy
   targets (`<skill_dir>/SKILL.md`), and canonical symlink targets (`.agents/skills/rustport`
   plus every agent symlink destination) before any write occurs so a safety block on
   a later target never leaves partial artifacts. Refuses foreign symlinks, refuses
   replacing existing real directories even under `--force` (never calls `remove_dir_all`),
   falls back cleanly to dedicated copy on Windows `ERROR_PRIVILEGE_NOT_HELD (1314)`,
   and uses atomic `open_staged_write_nofollow` for all snippet/skill/marker writes.
3. **Base directory & environment variable hardening (`src/setup.rs`, `src/main.rs`):**
   Enforces `is_safe_base_dir` (absolute path, `<= 4096` bytes, no control chars,
   no `..`, no UNC or mixed `\/`/`/\` prefixes), gates `APPDATA`/`USERPROFILE`
   behind `cfg!(windows)`, fails closed on unresolved `scope_root`, rejects
   contradictory CLI flags (`--copy`+`--symlink`, `--skip-plugin`+`--copy`/`--symlink`,
   `--mcp` without `--plugin` + `--copy`/`--symlink`) with exit `2`, and suppresses
   interactive prompts automatically on non-TTY, `mcp`, `--json`, `--no-prompt`,
   `CI=true`, and `RUSTPORT_NO_ONBOARD=1`.
4. **Shared terminal echo sanitization & residual TOCTOU disclosure (`src/update.rs`, `src/setup.rs`):**
   Deduplicated `sanitize_terminal_echo` (`pub(crate)`) across update and setup
   prompts with original-casing preservation before stripping ANSI CSI/OSC/DCS/APC/PM/SOS,
   ISO-2022 charset designations, and Unicode BiDi/control characters. Documented
   the constraint-bounded parent-directory path TOCTOU window inherent to pure-`std`
   without `symlinkat`/`openat`.


## `v0.3.0` Security Audit & Hardening (`alpha01`-`rc01`)

Cumulative multi-pass EGM Goldfish security and code-quality audit across all four
`v0.3.0` pillars (`setup --refresh`, safe interactive `update`, `verify` CLI/MCP, and
native GUI layout/widget hints in `src/porter/gui_hints.rs`):

1. **Isolated `std::process::Command` & safe interactive auto-update (`src/update.rs`, `_tools/sync_check.py`):**
   `std::process::Command` is strictly confined to `src/update.rs` with an explicit
   binary allowlist (`"curl"`, `"cargo"`, `cargo_exe`, `new_exe`) and zero shell
   invocations (`sh -c` / `cmd /C`), enforced in CI by `_tools/sync_check.py` Check #5
   using a Rust state-machine lexer (preserving string, raw-string, and char literals,
   handling nested `/* */` block comments, and rejecting grouped `use std::{..., process}`
   imports). `fetch_latest_release_live()` rejects `..`, `?`, `#`, and whitespace/control
   chars in the GitHub Releases API URL and pins `curl -q --proto =https --proto-redir =https --tlsv1.2 -fsSL --max-time 10 --max-filesize 262144`
   with a 256 KiB Rust-side read cap. `execute_safe_auto_upgrade()` verifies Cargo-managed
   installs, prefers `CARGO_HOME/bin/cargo` as a plain regular file before falling back to
   `PATH`, performs Windows `rustport.exe.old` rename + rollback on failure, and invokes
   the newly installed binary by verified absolute path for `setup --refresh` with a
   64 KiB stdout cap. MCP `update`, `--json`, `--no-prompt`, and non-TTY streams stay
   strictly offline and read-only.
2. **Non-destructive `setup --refresh` hardening (`src/setup.rs`, `src/update.rs`):**
   Updates only already-installed `SKILL.md` files (canonical `.agents/skills/rustport/SKILL.md`
   and/or per-agent copies) and existing standalone MCP snippets without creating
   directories for unused harnesses. Accepts symlinks only when `read_link` matches the
   canonical relative store target, adds post-open `fmeta` symlink and Windows NTFS
   reparse-point checks (`is_windows_reparse_point`) in `read_existing_file_bounded`, and
   strips ANSI CSI/OSC/DCS/BiDi terminal escapes from `SetupRefreshReport::to_human()`
   via `sanitize_terminal_text`.
3. **Read-only `verify` loop hardening (`src/verify.rs`, `src/mcp.rs`):**
   Enforces fail-closed symlink verification in `check_no_symlink_components` (only
   `ErrorKind::NotFound` is treated as absent; all other metadata errors fail closed),
   adds post-open `is_reparse_or_symlink(&fmeta)` verification in `read_json_file_nofollow`,
   rejects Windows reserved names / BiDi / traversal paths, and caps directory/file/byte
   scans across `src/` and `src/converted/`.
4. **Native GUI hints extraction hardening (`src/porter/gui_hints.rs`, `src/porter/plan.rs`):**
   Validates every source path via `is_safe_source_rel` (symlink + Windows reparse-point
   component walk), enforces post-open `is_reparse_or_symlink` + size checks in
   `read_source_capped`, debits the shared cumulative `--max-bytes` budget on all reads
   (including non-UTF-8/oversize inputs), escapes generated Rust string literals via
   `safety::escape_rust_str` and Markdown table cells via `escape_md_cell`, and adds
   seeded-LCG mutation fuzz coverage (`mutated_gui_hints_never_panics_seeded_lcg`,
   bringing the crate to 10 fuzz suites).

## `v0.3.1` Security Audit & Hardening (PR #1–#3 & `beta02`–`rc03 & v0.3.1 release`)

Hardening controls introduced for the unified UI & Tailwind lowering pipeline:

1. **Shared `O(n)` scanner caps & identifier/comment hygiene (`src/safety.rs`):**
   Centralizes `MAX_BLOCK_SCAN_BYTES = 64 KiB`, `MAX_NESTING_DEPTH = 64`,
   `MAX_EXTRACTED_ITEMS = 256`, `MAX_SRCSET_CANDIDATES = 32`, and
   `MAX_SRCSET_URL_BYTES = 2048` alongside structured `OpaqueSpan` fallback
   markers, ASCII identifier sanitization (`item` fallback, `r_` prefix on
   leading digits/keywords, deterministic `_2`/`_3` collision suffixes),
   mandatory `escape_debug()` Rust string escaping, C0/DEL/BiDi/zero-width
   stripping, and escaped single-line `//` comment formatting.
2. **HTML Living Standard `srcset` tokenizer (`src/html_convert.rs`):**
   Replaces comma splitting with a bounded state-machine tokenizer that preserves
   comma-bearing CDN URLs, enforces `MAX_SRCSET_CANDIDATES = 32` and
   `MAX_SRCSET_URL_BYTES = 2048` before allocating buffers, and unconditionally
   rejects `javascript:`, `data:`, `vbscript:`, and protocol-relative `//` URLs
   inside `srcset` while keeping existing non-`srcset` raster `data:` handling.
3. **Pure-`std` Tailwind config & `@theme` scanner bounds (`src/tailwind.rs`, `src/templates.rs`, `src/porter/mod.rs`):**
   Detects Tailwind v3/v4 markers and extracts custom tokens from CSS `@theme`
   (`--color-*`, `--spacing-*`) and static string/numeric literal pairs in
   `tailwind.config.*` (`theme.extend.colors`/`theme.extend.spacing`) in linear
   `O(n)` time capped at `MAX_BLOCK_SCAN_BYTES` (64 KiB), `MAX_NESTING_DEPTH`
   (64), and `MAX_EXTRACTED_ITEMS` (256). Dynamic JavaScript expressions or cap
   breaches degrade cleanly to `OpaqueSpan` without evaluating JS or spawning
   external processes (`tailwindcss`, `node`, `npm`); web targets use config-only
   source scanning (`content: ["./src/**/*.rs"]` for v3, `@source "./src/**/*.rs";`
   for v4). Native GUI `LoweringLossCollector` caps emitted per-file comments at
   `12` unique tokens (`+K more`) and manifest samples at `64` unique entries to
   prevent unbounded output amplification.
4. **Native GUI IR, JSX sentinel stripping, bounded hooks & MCP `32 KiB` cap (`src/gui_ir.rs`, `src/gui_emit.rs`, `src/jsx_convert.rs`, `src/mcp.rs`, `src/verify.rs`):**
   Bounds Two-Tier GUI IR traversal at `MAX_GUI_IR_DEPTH`, allowlists inline `style=""` properties, strips internal JSX sentinels (`\u{2}`/`\u{3}`) across `parse_bool_attr`, `find_literal_attr`, `extract_sentinel_ident`, and `extract_static_class_tokens` (recording `style:dynamic` / `dynamic_class` lowering losses rather than leaking sentinels into generated Rust), deduplicates cross-namespace `iced` `Message` variants while guarding `Self`, bounds `hook_todo_count` scans in `status`/`verify` to a 16 MiB cumulative read cap, enforces deterministic UTF-8-safe `32 KiB` MCP output truncation (`output_truncated`, `truncated_files_count`), and keeps `verify` artifact-gated for backward compatibility with `v0.3.0` repositories.
5. **`v0.3.1-rc.2` cumulative EGM hardening (`src/templates.rs`, `src/gui_emit.rs`, `src/porter/mod.rs`, `src/verify.rs`)**: UTF-8 `ch.len_utf8()` escape stepping in `ensure_tailwind_v4_source_directive`, `iced` struct collision guard (`Message`/`Task`/`Element`/`Color`/`Border`/`Padding`/`Background`), `escape_rust_string_literal` BiDi/zero-width stripping in `egui`/`iced` leaves, `finite_f32` float guards, hidden grid child parity + `num_columns.max(1)`, `written_files` deduplication, and `lowering_loss_totals`-backed `verify` counts.
6. **`v0.3.1-rc.3` final RC hardening (`src/safety.rs`, `src/gui_ir.rs`, `src/verify.rs`)**: Crate-wide BiDi/zero-width stripping and `c.is_control()` escaping in `safety::escape_rust_str`, `escape_rust_string_literal` in `gui_ir` input initializers, `'\''` char-literal + multi-byte string-escape fixes in `has_balanced_rust_delimiters`, and cross-platform separator normalization for `GATED_ARTIFACTS`.

## `v0.3.2` Security Audit & Hardening (Hotfix: Setup Detection & Hermes Agent)

Hardening controls introduced and verified via parallel `@egm` Goldfish security and regression audits for the `v0.3.2` setup hotfix (`src/setup.rs`, `src/completions.rs`):

1. **Ancestor-directory symlink & reparse-point validation (`relative_ancestors_no_symlink`, `file_mentions_rustport_readonly`):**
   Before opening any native harness MCP config (`mcp_config.json`, `settings.json`, `.mcp.json`, `config.toml`, `mcp.json`, `opencode.json`, `config.yaml`) or plugin bundle manifest (`plugin.json`, `installed_plugins.json`, `SKILL.md`), every relative directory component beneath `scope_root` is verified via `fs::symlink_metadata` to be a real directory (not a symlink or Windows reparse point/junction), paired with `safety::open_file_nofollow` and a strict `1 MiB` (`MAX_REFRESH_FILE_BYTES`) read cap.
2. **Canonical skill-symlink boundary verification (`inspect_skill_dir_present`):**
   Read-only `setup --list` and `setup` detection verifies that any symlinked skill directory matches `canonical_relative_target(rel_dir)` and resolves to a regular non-symlink `SKILL.md` under `CANONICAL_SKILL_REL_DIR` (`.agents/skills/rustport`), rejecting arbitrary or dangling symlinks.
3. **Structural disabled/comment-aware config inspection (`config_mentions_rustport`):**
   Uses the crate's pure-`std` `json::parse` parser for JSON configs (ignoring `"disabled": true`, `"enabled": false`, `"disabledMcpServers"`, `"denylist"`, and `"blocked"`), plus comment-stripping, section/indentation-aware TOML and YAML scanners that recognize quoted keys and full/Windows `.exe` command paths while rejecting commented-out or disabled entries.
4. **Zero-disk-touch atomicity & canonical overlap deduplication (`run_setup_with_mode`):**
   Computes read-only `already_configured` / `already_installed` skips (including `extra_skill_rel_dirs` and `plugin_bundle_markers`) before pre-validation and directory creation so an all-skipped run touches zero files or directories on disk, and deduplicates shared `.agents/skills/rustport` targets (`Antigravity` + `Generic` in project scope) cleanly across both `--copy` and `--symlink` modes.

## `v0.3.3` Security Audit & Hardening (Interactive GUI, Slint, Monorepo Workspaces & Local Plugin Refresh)

Hardening controls introduced and verified via 3-auditor parallel `@egm` Goldfish security and drift audits across `feat/v0.3.3-alpha01` through `feat/v0.3.3-beta02` (resolving all 7 Majors, 10 Nits, and 5 Linux Clippy lints with 7 new regression tests):

1. **Hybrid local plugin refresh fail-closed gates (`src/setup.rs`, `src/update.rs`, `src/main.rs`):**
   `setup --refresh --update-local-plugins` restricts writes to the allowlisted `LOCAL_PLUGIN_REFRESH_FILES` inside eligible unmanaged global Antigravity bundles, keeping `mcp_config.json` strictly read-only. Enforces canonical root validation, ancestor and bundle-root `symlink_metadata` + Windows `FILE_ATTRIBUTE_REPARSE_POINT` checks (`validate_config_dir_no_symlink`, `check_local_plugin_refresh_gates`), explicit `ErrorKind::Safety` vs. lock/runtime separation (`write_locked` vs. `symlink_or_reparse_point`), and fail-closed blocks on `marketplace_managed`, `remote_sync_managed`, `git_checkout`, `identity_mismatch`, and `malformed_manifest`. Post-upgrade `rustport update` replaced raw stdout substring matching with a structured `--dry-run --json` probe (`has_actionable_external_outdated`) before prompting `[y/N]` on interactive TTYs.
2. **Slint `1.9` single-pass escaping & pure-`std` `verify` auditing (`src/gui_emit.rs`, `src/verify.rs`):**
   `escape_slint_string` neutralizes `\`, `"`, control/BiDi/zero-width characters, and `\{` interpolations (preserving `\\{expr}` and unescaping `\'` cleanly in `slint_initial_value`), while `sanitize_slint_ident` guards Slint reserved keywords, leading digits, and `-`/`_` equivalence collisions. `verify` enforces framework-matched module extensions (`is_safe_module_path(p, is_slint)`), symlink/reparse-point rejection on `ui/**/*.slint`, and a `Vec<u8>` delimiter stack in `audit_slint_source` to catch cross-nested `{ ( ] ) }` corruption without invoking any external Slint binary.
3. **`rustport.toml` v2 & monorepo workspace hardening (`src/config.rs`, `src/scanner.rs`, `src/porter/mod.rs`):**
   Bounds `rustport.toml` parsing to `MAX_CONFIG_BYTES = 64 KiB` and `MAX_CONFIG_LINES = 2000`, rejects duplicate table headers, restricts multiline `exclude` collection to exact key `"exclude"`, and rejects traversal, drive-letter, trailing-space/dot, and Windows reserved-name member segments (`normalize_member_key`, `is_windows_reserved_name`). Workspace discovery (`discover_workspace`) skips `exclude`-matched paths, enforces depth/symlink/reparse-point guards and `MAX_WORKSPACE_MEMBERS = 64` deterministic truncation, rejects adjacent single-quoted YAML scalars in `unquote_yaml_scalar`, and normalizes `-`/`_` case-insensitively in `derive_workspace_crate_slugs` to prevent Cargo crate-name collisions.
4. **Type-checked `DeterministicEffect` & `O(n)` state extraction (`src/gui_ir.rs`):**
   Validates `StateSlot` type compatibility before emitting runnable `SetLiteral` / `ToggleBool` updates in `egui`/`iced` (degrading mismatches safely to `None` + `LoweringLoss` + `// TODO(rustport):`), and uses `HashSet<String>` for `seen_vars`/`shadowed_vars` in `extract_top_level_state_bindings` to eliminate quadratic lookup behavior on large components.

## `v0.3.4` Security Audit & Hardening (Custom Mapping Rules, Slint Callback Wiring & `convert_html` Ergonomics)

Hardening controls introduced for `v0.3.4` across `src/config.rs`, `src/html_convert.rs`, `src/jsx_convert.rs`, `src/sfc_convert.rs`, `src/gui_ir.rs`, `src/gui_emit.rs`, `src/templates.rs`, `src/porter/`, `src/verify.rs`, and `src/mcp.rs`:

1. **Bounded `[mappings.*]` parsing & canonical duplicate rejection (`src/config.rs`):**
   Parses `[mappings.components]`, `[mappings.attributes]`, and `[mappings.gui_tags]` using quote-aware `=` splitting (`"..."` and `'...'`), enforcing a global `MAX_MAPPING_ENTRIES = 256` cap, `128`-character key/value limits, control/BiDi/zero-width character rejection, forbidden HTML document/script targets (`html`, `body`, `head`, `script`, `style`), a closed 26-tag `[mappings.gui_tags]` allowlist, and exit-code-`2` canonical duplicate rejection with line numbers.
2. **Pre-sanitization rewrite ordering & HTML/comment hardening (`src/html_convert.rs`, `src/jsx_convert.rs`, `src/sfc_convert.rs`):**
   Threads `ConversionContext` through `rustport port` while keeping stateless `convert-html`/`convert-jsx`/`convert-sfc` free of `rustport.toml` reads. Rewrites `[mappings.components]` (recomputing `is_component` while preserving URL sanitization on lowercase→PascalCase remaps via `(!is_component || !orig_is_component) && is_url_attr(k)`) and two-tier `[mappings.attributes]` strictly before `is_url_attr`, `dangerous_url_attr_scheme`, and `is_raw_html_sink_attr` so mapped dangerous URLs (e.g., `<UiLink goTo="javascript:alert(1)">`) and raw HTML sinks (`dangerouslySetInnerHTML`) are neutralized identically to literal markup. Replaces byte-slice event checks with UTF-8-safe `is_on_event_attr`, iteratively neutralizes nested `/*`/`*/` and BiDi/C1 characters in `sanitize_comment`/`sanitize_block_comment`, and strips internal sentinels (`strip_internal_sentinels`) at `convert_html_with_options`, `convert_html_with_context`, and `analyze_html_warnings` entry.
3. **Bounded unmapped-component tracking & MCP `32 KiB` parity (`src/porter/mod.rs`, `src/porter/manifest.rs`, `src/mcp.rs`):**
   Caps tracked unrecognized PascalCase tags at `MAX_UNMAPPED_TRACKED = 1_024` (emitting deterministic top-15 `{ tag, count }`), bounds pure-`std` Levenshtein typo hints to distance `<= 2` and length `<= 64`, records `mappings_fingerprint` and `slint_callbacks_fingerprint` for `--resume` drift warnings (guarded by `planned_slint_fp.is_some()` to avoid false positives when newly resumed Slint modules have 0 callbacks, while preserving persisted `slint_callbacks_fingerprint` whenever `ui/app.slint` or `src/main.rs` is skipped), and registers `"unmapped_components"` in `enforce_mcp_output_cap` `priority_arrays`.
4. **Slint `AppWindow` callback cap, ident guard & no-follow `src/main.rs` scanning (`src/templates.rs`, `src/verify.rs`, `src/porter/state.rs`):**
   `plan_slint_app_callbacks` sorts interfaces deterministically by `mod_name`, guards `Window` built-ins, Rust reserved keywords (`is_rust_reserved_ident`), and Slint `-`/`_` identifier collisions (`sanitize_slint_ident`), and caps forwarded callbacks at `MAX_APPWINDOW_CALLBACKS = 256`. `slint_app_file` enforces `is_valid_slint_callback_ident` on both `AppWindow` callback declarations and component bindings to block injection and dangling declarations. `count_slint_callback_todos` reuses `ensure_no_symlink_components`, `open_file_nofollow`, and the shared `MAX_SOURCE_FILE_BYTES = 2 MiB` read cap.
5. **Stateless `convert_html` input bounds & argument allowlist (`src/html_convert.rs`, `src/mcp.rs`):**
   Splits `"convert_html"` from `"convert_jsx"` in `allowed_args_for_tool` so unknown parameters remain hard errors, caps `warnings[]` at `MAX_HTML_WARNINGS = 64` (emitting desktop no-op warnings ahead of `analyze_html_warnings`), bounds MCP-only `known_classes` to `MAX_KNOWN_CLASSES = 1_024` entries of `<= 128` Unicode scalar values (`chars().count()`, rejecting non-strings, oversize entries, control/BiDi characters, and `U+2060` Word Joiner), and routes the MCP `convert_html` JSON envelope through `enforce_mcp_output_cap`.
