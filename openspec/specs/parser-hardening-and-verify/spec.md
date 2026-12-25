# parser-hardening-and-verify Specification

## Purpose

Define the behavioral contract for HTML Living Standard `srcset` tokenization, bounded `O(n)` parser denial-of-service and code-injection guardrails, and backward-compatible artifact-gated `rustport verify` auditing.

## Requirements

### Requirement: HTML Living Standard srcset Tokenization and Filtering

The system MUST parse HTML `srcset` attributes using an HTML Living Standard state-machine tokenizer that preserves commas inside URLs, enforces a `32`-candidate cap and `2048`-byte URL cap, and allows only `http`, `https`, and relative paths (rejecting `javascript:`, `data:`, and `vbscript:` unconditionally).

#### Scenario: srcset URL containing embedded comma parses intact
- **WHEN** an `<img>` element contains `srcset="https://cdn.example.com/w_400,q_80/hero.jpg 1x, https://cdn.example.com/w_800,q_80/hero.jpg 2x"`
- **THEN** the tokenizer extracts both complete URLs with their descriptors instead of splitting inside the URL commas

#### Scenario: srcset exceeding caps or using disallowed scheme is filtered
- **WHEN** a `srcset` attribute contains `javascript:alert(1) 1x`, `data:image/svg+xml,... 1x`, or more than `32` candidates
- **THEN** the tokenizer rejects disallowed schemes and stops cleanly at the `32`-candidate cap without panicking or unbounded allocation

### Requirement: Single-Pass O(n) Bounded Scanning with OpaqueSpan Fallback

All source scanners for `<style>`, `<script>`, inline `style=""`, `on*` handlers, Tailwind configs, and React hooks MUST execute in `O(n)` single-pass time with hard caps (`64 KiB` per block, `64` nesting depth, `256` extracted items), emitting an `OpaqueSpan` record when any cap is exceeded.

#### Scenario: Oversized or deeply nested style block emits OpaqueSpan
- **WHEN** an HTML file contains a `<style>` block exceeding the `64 KiB` byte cap or `64`-level nesting depth limit
- **THEN** the scanner halts scanning that block in linear time, emits an `OpaqueSpan` diagnostic, and continues processing remaining elements

#### Scenario: Normal-sized inline script summary completes within bounds
- **WHEN** an HTML file contains a small `<script>` block declaring event handler functions
- **THEN** the scanner extracts a bounded summary of declared handler names in a single linear pass

### Requirement: Output Identifier Allowlisting and Comment Injection Prevention

Generated Rust identifiers MUST be restricted to ASCII `[A-Za-z0-9_]` with `item` fallback for empty input, `r_` prefixing for leading digits or reserved keywords (`self`, `Self`, `super`, `crate`, `_`), and deterministic per-scope collision suffixes (`_2`, `_3`); emitted string literals MUST be Rust-escaped; control, BiDi, and zero-width characters MUST be stripped; and unparsed source excerpts MUST be emitted only inside escaped single-line `//` comments (never `/* ... */`).

#### Scenario: Malicious comment-closing, quote-breakout, and BiDi characters are sanitized
- **WHEN** untrusted HTML or CSS input contains `*/ unsafe { panic!(); } /*`, `"`, `\`, newlines, or Unicode RLO (`U+202E`) characters
- **THEN** the emitter escapes string literals, strips control and BiDi characters, and outputs unparsed excerpts only on escaped single-line `//` comment lines

#### Scenario: Colliding or symbol-laden handler names are normalized safely
- **WHEN** HTML attributes specify `onclick="123-do!@#Thing()"` and `onclick="foo-bar()"` alongside `onclick="foo_bar()"`
- **THEN** the system normalizes identifiers to `[A-Za-z0-9_]` with valid prefixes and appends deterministic suffixes (`_2`) to avoid duplicate Rust identifiers

### Requirement: Artifact-Gated Verify Coverage for v0.3.0 Compatibility

`rustport verify` MUST audit generated `src/routes.rs`, `src/commands.rs`, and `src/ui_hints.rs` only when each artifact is present on disk or registered in `PORTING_MANIFEST.json`, ensuring existing `v0.3.0` repositories without those files pass verification on upgrade.

#### Scenario: Verify audits present routes and commands artifacts
- **WHEN** a ported repository contains `src/routes.rs` and `src/commands.rs`
- **THEN** `rustport verify` audits both files for brace/syntax balance and unresolved `TODO(rustport)` placeholders and reports their status

#### Scenario: Verify passes on v0.3.0 repository without ui_hints.rs
- **WHEN** an existing `v0.3.0` repository without `src/ui_hints.rs` runs `rustport verify` after upgrading to `v0.3.1`
- **THEN** `rustport verify` skips the absent artifact without emitting a false-positive failure
