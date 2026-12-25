# Rustport Framework Examples

Committed `source/` and `ported/` scaffolds covering all **8 supported Rust target frameworks** in `rustport`, plus two medium-scale multi-target real-world applications (`ported-ops-workbench-app/` and `ported-release-studio-app/`). Across the two medium-scale apps, React + Tailwind v4 covers Dioxus, egui, and iced, while Vue 3 + Tailwind v3 + Express + Electron covers Leptos, Yew, egui, Axum, and Tauri. Each single-framework directory includes a before/after preview image (`preview.png` for UI frameworks, `preview.svg` architecture diagrams for non-UI backend/IPC targets).

| Framework | Example Directory | Source Input | Preview |
| --- | --- | --- | --- |
| **Dioxus + egui + iced** (Multi-Target) | [`ported-ops-workbench-app/`](ported-ops-workbench-app/) | Medium-scale React 19 + TS + Tailwind v4 Ops Workbench (16 files) | Multi-target (`ported/`, `ported-egui/`, `ported-iced/`) |
| **Leptos + Axum + Tauri** (Full-Stack Multi-Target) | [`ported-release-studio-app/`](ported-release-studio-app/) | Medium-scale Vue 3 + Tailwind v3 + Express + Electron Studio (15 files) | Multi-target (`ported/`, `ported-axum/`, `ported-tauri/`) |
| **Dioxus** (`dioxus`) | [`ported-react-app/`](ported-react-app/) | React 19 TSX + CSS + SVG | ![Dioxus preview](ported-react-app/preview.png) |
| **Leptos** (`leptos`) | [`ported-sveltekit-tailwind-app/`](ported-sveltekit-tailwind-app/) | SvelteKit + Tailwind v4 + Routes | ![Leptos preview](ported-sveltekit-tailwind-app/preview.png) |
| **Yew** (`yew`) | [`ported-yew-app/`](ported-yew-app/) | React 19 TSX + CSS | ![Yew preview](ported-yew-app/preview.png) |
| **egui** (`egui`) | [`ported-egui-app/`](ported-egui-app/) | Electron HTML | ![egui preview](ported-egui-app/preview.png) |
| **iced** (`iced`) | [`ported-iced-app/`](ported-iced-app/) | Electron HTML | ![iced preview](ported-iced-app/preview.png) |
| **Slint** (`slint`) | [`ported-slint-app/`](ported-slint-app/) | Electron HTML | ![Slint preview](ported-slint-app/preview.png) |
| **Tauri v2** (`tauri`) | [`ported-tauri-ipc-app/`](ported-tauri-ipc-app/) | Electron `ipcMain`/`ipcRenderer` | ![Tauri IPC preview](ported-tauri-ipc-app/preview.svg) |
| **Axum 0.8** (`axum`) | [`ported-axum-api-app/`](ported-axum-api-app/) | Express HTTP API | ![Axum API preview](ported-axum-api-app/preview.svg) |

> `examples/**` is excluded from the crates.io package (`Cargo.toml` `exclude`) to keep the published crate compact.
