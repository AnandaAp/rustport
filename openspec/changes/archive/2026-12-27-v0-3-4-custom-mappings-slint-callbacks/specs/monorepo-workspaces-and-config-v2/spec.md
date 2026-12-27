# Spec Delta

## ADDED Requirements

### Requirement: Custom Mapping Tables in rustport.toml v2
The system MUST parse `[mappings.components]`, `[mappings.attributes]`, and `[mappings.gui_tags]` by splitting on the first unquoted `=` and decoding quoted LHS keys via `parse_string()`, enforce `MAX_MAPPING_ENTRIES = 256` and `128`-char limits, reject control/BiDi chars, invalid syntax, forbidden tags, or canonicalized duplicates with exit code `2`, and warn when non-empty `[mappings.*]` tables are used with `config_version < 2`.

#### Scenario: Quoted special-character keys parse inside mappings.attributes
- **WHEN** `rustport.toml` sets `config_version = 2` and defines `[mappings.attributes]` with `"xlink:href" = "href"`, `'v-bind:class' = "class"`, and `"UiButton.variant" = "data-variant"`
- **THEN** config loading succeeds with zero new warnings and stores each rule under its exact lookup tier

#### Scenario: Exceeding global MAX_MAPPING_ENTRIES cap fails with exit code 2
- **WHEN** a `rustport.toml` file defines more than `256` total entries combined across `[mappings.components]`, `[mappings.attributes]`, and `[mappings.gui_tags]`
- **THEN** config loading fails with exit code `2` naming the `256` cap and offending line number before any files are written

#### Scenario: Forbidden tags, control/BiDi escapes, and invalid Component.attr shapes fail with exit code 2
- **WHEN** `[mappings.gui_tags]` maps from `script` or `html`, a quoted key decodes to a control or BiDi character, or `[mappings.attributes]` uses `"A.B.c"` or `"UiButton."`
- **THEN** config loading rejects the rule with exit code `2` and reports the offending line number

#### Scenario: Canonicalized duplicate mapping key fails fast with line number
- **WHEN** `[mappings.gui_tags]` defines both `UiButton = "button"` and `uibutton = "span"`, or `[mappings.attributes]` defines both `"UiButton.rawBody"` and `"UiButton.rawbody"`
- **THEN** config loading rejects the shadowed duplicate with exit code `2` reporting the offending line number

#### Scenario: Using mappings with config_version < 2 emits non-fatal warning
- **WHEN** a `rustport.toml` file defines non-empty `[mappings.components]` entries without setting `config_version = 2`
- **THEN** config loading succeeds and emits a non-fatal `stderr` warning recommending `config_version = 2`, while valid v1 files without `[mappings.*]` emit no new warnings
