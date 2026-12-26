# Porting Plan: source -> Slint

- **Source (read-only):** `examples/ported-slint-app/source`
- **Detected stack:** Electron (Desktop)
- **Target framework:** **Slint** (`slint`) -> Desktop + Embedded + Web WASM
- **Targets:** desktop, embedded, web-wasm

## Plus
- Very lightweight footprint for desktop and embedded devices
- Clear separation between UI markup (.slint) and Rust logic
- Live preview and strong tooling support

## Minus
- Requires learning the .slint DSL
- Does not convert HTML/CSS directly
- Commercial licensing terms should be reviewed (GPL / Royalty-free)

## Converted HTML/JSX/SFC Modules
- `src/converted/index.rs`

## Native GUI Layout & Widget Mapping Hints
Detected HTML/JSX/SFC, Qt, and Tkinter/Tk layout & widget patterns mapped to **Slint** (starter reference table generated at `src/ui_hints.rs`):

| Category | Source Pattern | Source Kind | Target Mapping | Notes | Count | Source Files |
| --- | --- | --- | --- | --- | --- | --- |
| widget | `<label>/<h1-h6>/<p>/<span>` | HTML/JSX/SFC | `Text { text: "Text"; }` | Static or dynamic text display | 2 | `index.html` |
| widget | `<button>` | HTML/JSX/SFC | `Button { text: "Label"; clicked => { ... } }` | Clickable action trigger | 1 | `index.html` |

## Source Files Pending Manual / Agent-Assisted Porting
- _(no code files detected)_

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
