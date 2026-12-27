# custom-mapping-rules Specification

## Purpose

Define bounded, allowlist-validated custom component, attribute, and native GUI semantic tag mappings configured via `rustport.toml` v2, applied strictly before security sanitization during `rustport port`, together with self-bootstrapping unmapped-component discovery, zero-hit typo hints, additive manifest summary fields, and MCP output bounds.

## Requirements

### Requirement: Web Component Tag Mapping
The system MUST apply `[mappings.components]` rules during `rustport port` for web targets (`dioxus`, `leptos`, `yew`) to rewrite matching source component tags to their configured target tags, while keeping stateless `convert-*` CLI and MCP commands free of `rustport.toml` mapping loading.

#### Scenario: Custom design-system component tag is rewritten on web targets
- **WHEN** `rustport.toml` defines `[mappings.components]` with `UiButton = "button"` and `rustport port --framework dioxus` converts JSX containing `<UiButton>Save</UiButton>`
- **THEN** the emitted Dioxus markup renders a `button` element with child text `Save` instead of an unmapped `UiButton` tag

#### Scenario: Stateless convert-jsx does not load rustport.toml mappings
- **WHEN** a directory contains a `rustport.toml` with `[mappings.components]` and the user runs `rustport convert-jsx`
- **THEN** `convert-jsx` ignores `[mappings.components]` and emits standard stateless conversion output

### Requirement: Global and Component-Scoped Attribute Mapping
The system MUST evaluate `[mappings.attributes]` during `rustport port` for web targets using exact two-tier lookup: an exact `"Component.attr"` rule MUST take precedence over a global `"attr"` rule, mapping a non-empty value to rename the attribute and mapping `""` to drop the attribute.

#### Scenario: Component-scoped attribute rule overrides global attribute rule
- **WHEN** `[mappings.attributes]` defines `variant = "data-variant"` and `"UiButton.variant" = "data-btn-variant"` and `rustport port` converts `<UiButton variant="primary" />` and `<UiBadge variant="info" />`
- **THEN** `<UiButton>` emits `data-btn-variant="primary"` while `<UiBadge>` emits `data-variant="info"`

#### Scenario: Attribute mapped to empty string is dropped
- **WHEN** `[mappings.attributes]` defines `"UiButton.testId" = ""` and `rustport port` converts `<UiButton testId="save-btn" />`
- **THEN** the emitted markup omits the `testId` attribute

### Requirement: Closed Semantic Tag Aliasing for Native GUI Targets
The system MUST apply `[mappings.gui_tags]` during native GUI lowering (`egui`, `iced`, `slint`) as a single-hop, ASCII-case-insensitive, non-transitive alias into the closed 26-tag visual/container allowlist (`h1`..`h6`, `p`, `span`, `label`, `a`, `button`, `input`, `textarea`, `img`, `svg`, `div`, `section`, `main`, `header`, `footer`, `nav`, `article`, `aside`, `ul`, `ol`, `li`), keeping `LeafKind` closed.

#### Scenario: Custom component aliases to a native button widget
- **WHEN** `[mappings.gui_tags]` defines `UiButton = "button"` and `rustport port --framework egui` lowers `<UiButton>Submit</UiButton>`
- **THEN** the lowered GUI tree produces a native `Button` leaf widget rather than falling through to a generic container

#### Scenario: Chained gui_tags aliases do not resolve transitively
- **WHEN** `[mappings.gui_tags]` defines `PrimaryBtn = "UiButton"`
- **THEN** config validation rejects the rule with exit code `2` because `"UiButton"` is not in the closed semantic tag allowlist

### Requirement: Pre-Sanitization Security Ordering
The system MUST execute all `[mappings.components]` and `[mappings.attributes]` rewrites strictly before URL-scheme checks and raw-HTML sink checks, and MUST recompute `is_component` from the rewritten tag name so every remapped tag or attribute passes through the same safety filters as literal markup.

#### Scenario: Component renamed to anchor with attribute remapped to href is sanitized
- **WHEN** `[mappings.components]` maps `UiLink = "a"`, `[mappings.attributes]` maps `goTo = "href"`, and source markup contains `<UiLink goTo="javascript:alert(1)">Click</UiLink>`
- **THEN** `is_component` is recomputed from `a`, `goTo` is rewritten to `href` before URL sanitization, and the `javascript:` scheme is neutralized identically to a literal `<a href="javascript:...">`

#### Scenario: Attribute remapped to raw HTML sink is blocked by sink sanitization
- **WHEN** `[mappings.attributes]` maps `rawBody = "dangerouslySetInnerHTML"` and source markup contains `<div rawBody={payload} />`
- **THEN** the system rewrites `rawBody` before sink checks and applies the same raw-HTML sink neutralization as a literal `dangerouslySetInnerHTML` attribute

### Requirement: Self-Bootstrapping Unmapped Component Discovery and Typo Hints
During `rustport port` and `rustport port --dry-run` (without adding AST parsing to default `rustport scan`), the system MUST record unrecognized PascalCase component tags (up to `MAX_UNMAPPED_TRACKED = 1_024` distinct tags in memory) to report the top-15 `unmapped_components` (`{ tag, count }`) and MUST emit a non-fatal warning for every configured rule with zero hits, appending a bounded Levenshtein (`<= 2`, `len <= 64`) near-miss suggestion when a close observed unmapped tag exists.

#### Scenario: Dry-run port reports top-15 unmapped PascalCase components
- **WHEN** `rustport port --dry-run` runs on a project containing 20 distinct unrecognized PascalCase tags
- **THEN** the output reports the top 15 entries sorted deterministically by descending count then tag name as `{ tag, count }` objects without running AST parsing inside `rustport scan`

#### Scenario: Zero-hit mapping rule emits warning with Levenshtein typo hint
- **WHEN** `[mappings.components]` defines `UiButon = "button"` and the project contains `<UiButton>` with zero occurrences of `<UiButon>`
- **THEN** `rustport port` succeeds and emits a non-fatal warning naming `components.UiButon` with a near-miss suggestion for `UiButton`

### Requirement: Additive Manifest Summary, Resume Drift Warnings, and MCP Bounds
The system MUST record compact aggregate `custom_mappings_applied` rewrite counts (`components`, `attributes`, `gui_tags`, `total`), top-15 `unmapped_components`, and a deterministic `mappings_fingerprint` in `PORTING_MANIFEST.json` under additive `schema_version: 1`, emit a `--resume` warning on fingerprint mismatch, and register top-level `unmapped_components` in MCP `priority_arrays` under the `32 KiB` cap.

#### Scenario: Resume warns when mapping rules changed since prior run
- **WHEN** a user edits `[mappings.components]` in `rustport.toml` and re-runs `rustport port --resume`
- **THEN** `rustport` detects the `mappings_fingerprint` mismatch against `PORTING_MANIFEST.json` and emits a non-fatal drift warning

#### Scenario: MCP port output stays within 32 KiB with top-level priority array truncation
- **WHEN** the MCP `port` tool returns results containing `custom_mappings_applied` and `unmapped_components` alongside large file lists
- **THEN** the serialized MCP response stays `<= 32 KiB` and truncates top-level `unmapped_components` deterministically while preserving aggregate rewrite counts
