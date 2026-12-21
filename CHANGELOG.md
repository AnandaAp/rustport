# Changelog

All notable changes to `rustport` are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.1] - 2026-12-22

Stable release promoting `0.1.1-alpha01` and `0.1.1-alpha02`:

### Fixed

- Sorted `fs::read_dir` entries in `scanner::walk_dir` for deterministic
  `max_files`/`max_bytes` truncation across Linux, macOS, and Windows.
- Consolidated `macos-x86_64`, `macos-aarch64`, and `ios-aarch64` release
  builds onto a single `macos-latest` runner job (`build-apple`) to prevent
  runner queue starvation.

## [0.1.1-alpha02] - 2026-12-22

### Added

- JSX/TSX conversion: `convert-jsx` subcommand and automatic `.jsx`/`.tsx`
  conversion during `port` (including `--files-only`). Fragments, component
  tags, `className`/`htmlFor` mapping, and expression placeholders are
  supported; JavaScript logic is never evaluated.
- `completions <bash|zsh|fish|powershell>` static shell completion scripts.
- `doctor [--json]` self-check for version, framework catalog, and safety
  guardrails.
- `PORTING_STATE.json` resume state written next to `PORTING_MANIFEST.json`.
- Stack detection for Angular, Astro, Nuxt, and SvelteKit.
- Per-archive `.sha256` checksum sidecars in release builds, crates.io
  package metadata, and this changelog.

### Fixed

- Removed legacy `render_human` helpers that could panic on broken pipe.
- Cumulative byte cap across converted HTML/JSX sources during `port`.
- Bounded `convert-html`/`convert-jsx` input size (8 MiB, exit code 2).

## [0.1.1-alpha01] - 2026-12-21

### Added

- `--files-only` port mode for standalone `.rs` output.
- Modular crate layout (`lib.rs`, `templates.rs`, `html_parser.rs`, and
  focused core modules) with agent plugin manifests and `SKILL.md`.
- Positioning docs, `AGENTS.md` operating guide, `CONTEXT.md` system map,
  and recorded test evidence.

### Fixed

- Symlinked-parent output bypass into `--source` or system directories,
  including macOS canonicalized `/private/etc`, `/private/var`, `/System`.
- Exit-code contract: safety blocks exit 2, runtime/IO errors exit 1.
- Broken-pipe panic in human output; missing flag values no longer fall
  back to stdin; unknown `frameworks` flags are rejected.
- Scanner skips unreadable subdirectories and bounds empty-directory walks.

## [0.1.0] - 2026-12-21

### Added

- Initial release: agent-safe, zero-dependency pure Rust CLI with `scan`,
  `frameworks`, `convert-html`, and `port` commands.
- Scaffolding for Dioxus, Leptos, Yew, egui, iced, Slint, Tauri v2, and Axum
  with dry-run, no silent overwrites, symlink protection, and JSON output.
- Multi-platform release archives (Linux, Windows, macOS, Android, iOS)
  with combined `SHA256SUMS.txt` checksums.
