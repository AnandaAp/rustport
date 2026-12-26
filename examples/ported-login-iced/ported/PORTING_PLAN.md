# Porting Plan: source -> iced

- **Source (read-only):** `\\?\examples\ported-login-iced\source`
- **Detected stack:** React (Web)
- **Target framework:** **iced** (`iced`) -> Desktop + Web WASM (Retained / Elm-like)
- **Targets:** desktop, web-wasm

## Plus
- Clean, predictable Elm-style unidirectional state architecture
- Smooth native GPU rendering with low memory usage
- Battle-tested in large projects (e.g. COSMIC Desktop)

## Minus
- Smaller widget ecosystem than web or Qt
- Requires UI redesign when porting from HTML/CSS
- API still sees breaking changes across releases

## Converted HTML/JSX/SFC Modules
- `src/converted/session_banner.rs`
- `src/converted/vault_login.rs`

## Skipped With Reason
- `src/vault.css` (copy_assets_not_requested)

## Native GUI Layout & Widget Mapping Hints
Detected HTML/JSX/SFC, Qt, and Tkinter/Tk layout & widget patterns mapped to **iced** (starter reference table generated at `src/ui_hints.rs`):

| Category | Source Pattern | Source Kind | Target Mapping | Notes | Count | Source Files |
| --- | --- | --- | --- | --- | --- | --- |
| layout | `<form>` | HTML/JSX/SFC | `column![row![...], row![...]]` | 2D aligned rows and columns | 1 | `src/VaultLogin.tsx` |
| layout | `<nav>/<header>/<aside>` | HTML/JSX/SFC | `container(row![...]) / container(column![...])` | Persistent chrome around main content | 1 | `src/SessionBanner.tsx` |
| layout | `CSS grid / grid-cols-*` | HTML/JSX/SFC | `column![row![...], row![...]]` | 2D aligned rows and columns | 1 | `src/VaultLogin.tsx` |
| layout | `flex-col / column` | HTML/JSX/SFC | `column![...].spacing(8)` | Top-to-bottom container layout | 1 | `src/VaultLogin.tsx` |
| widget | `<label>/<h1-h6>/<p>/<span>` | HTML/JSX/SFC | `text("Text")` | Static or dynamic text display | 5 | `src/VaultLogin.tsx` |
| widget | `<button>` | HTML/JSX/SFC | `button("Label").on_press(Message::Clicked)` | Clickable action trigger | 2 | `src/VaultLogin.tsx` |
| widget | `<input>` | HTML/JSX/SFC | `text_input("Placeholder", &state.text).on_input(Message::Changed)` | Editable single-line string field | 2 | `src/VaultLogin.tsx` |
| widget | `<input type="checkbox">` | HTML/JSX/SFC | `checkbox("Label", state.checked).on_toggle(Message::Toggled)` | Boolean toggle control | 1 | `src/VaultLogin.tsx` |

## Source Files Pending Manual / Agent-Assisted Porting
- [ ] `src/SessionBanner.tsx`
- [ ] `src/VaultLogin.tsx`

## Next Steps
1. Review `PORTING_MANIFEST.json` and prioritize core business logic modules.
2. Port state, routing, and API calls into Rust.
3. Reuse CSS/assets from `assets/` if copied with `--copy-assets`.
4. Run `cargo check` and verify feature parity against the original app.
