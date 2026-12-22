# Changelog

All notable changes to `rustport` are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.2-alpha01] - 2026-12-22

### Fixed

- Port honesty: `port --json` now reports `truncated` and
  `skipped_with_reason` (byte cap, invalid UTF-8, unreadable, not
  requested); no scanned HTML/JSX/CSS/asset file is dropped silently.
  `PORTING_STATE.json` lists only modules actually written as
  `converted_modules`; pre-existing handwritten modules are reported
  separately as `preexisting_modules`, and skipped files appear in
  `pending` with their reason.
- JSX converter: explicitly closed void tags (`<br></br>`) no longer drop
  the wrapper element; regex literals are treated as opaque during
  extraction; line comments inside opening tags, `yield`/`await` JSX,
  SVG camelCase attributes, and `disabled={false}` are handled; the
  nesting depth cap surfaces as a placeholder comment.
- Scanner: stack detection parses package.json dependency keys instead of
  substring search (keywords/scripts no longer false-positive), with
  extension, config-file, `src-tauri/`, and one-level monorepo
  (`apps/*/`, `packages/*/`) fallbacks. Config checks are nofollow +
  is-file; oversized or non-UTF-8 package.json degrades to a bounded
  partial parse.
- Unix filenames containing backslashes are reported faithfully and port
  converts them; shell completions include short flags and
  `--framework`/`--target` value completion in every shell.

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
