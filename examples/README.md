# Rustport Framework Examples

Committed `source/` and `ported/` scaffolds covering all **8 supported Rust target frameworks** in `rustport` across three complexity tiers:

1. **Login Portal Suite (Low–Medium Complexity, 8 examples)** — realistic multi-file sign-in / auth flows covering every target framework (`Dioxus`, `Leptos`, `Yew`, `egui`, `iced`, `Slint`, `Tauri v2`, `Axum 0.8`) and every major source stack (`React 19 + Next.js`, `SvelteKit`, `Vue 3 SFC + Astro`, `HTML + Tailwind v4`, `React TSX`, `Qt QML`, `Electron IPC`, `Express + FastAPI + Go net/http`), each with a before/after `preview.png`.
2. **Starter Single-Framework Examples (8 examples)** — compact single-target reference apps (`preview.png` / `preview.svg`).
3. **Medium-Scale Multi-Target Apps (2 apps, 6 target runs)** — `ported-ops-workbench-app/` (React 19 + Tailwind v4 → Dioxus, egui, iced) and `ported-release-studio-app/` (Vue 3 + Express + Electron → Leptos, Axum, Tauri).

See [docs/BENCHMARKS.md](../docs/BENCHMARKS.md) for full end-to-end `scan -> port -> verify` wall-clock benchmarks across all **22 port runs** (**100% `verify` PASS**).

## Login Portal Suite (Low–Medium Complexity)

| Target Framework | Example Directory | Source Stack | Port Latency | Preview |
| --- | --- | --- | ---: | --- |
| **Dioxus 0.6** (`dioxus`) | [`ported-login-dioxus/`](ported-login-dioxus/) | React 19 + Next.js App Router + Tailwind v4 | 2.81 ms | ![Dioxus login preview](ported-login-dioxus/preview.png) |
| **Leptos 0.7** (`leptos`) | [`ported-login-leptos/`](ported-login-leptos/) | SvelteKit + Svelte 5 Runes + Tailwind v4 | 2.02 ms | ![Leptos login preview](ported-login-leptos/preview.png) |
| **Yew 0.21** (`yew`) | [`ported-login-yew/`](ported-login-yew/) | Vue 3 SFC + Astro + Tailwind v3 | 2.02 ms | ![Yew login preview](ported-login-yew/preview.png) |
| **egui** (`egui`) | [`ported-login-egui/`](ported-login-egui/) | HTML + Tailwind v4 + CSS | 1.72 ms | ![egui login preview](ported-login-egui/preview.png) |
| **iced 0.13** (`iced`) | [`ported-login-iced/`](ported-login-iced/) | React TSX + Tailwind v4 | 1.68 ms | ![iced login preview](ported-login-iced/preview.png) |
| **Slint 1.9** (`slint`) | [`ported-login-slint/`](ported-login-slint/) | Qt QML + HTML Kiosk UI | 1.24 ms | ![Slint login preview](ported-login-slint/preview.png) |
| **Tauri v2** (`tauri`) | [`ported-login-tauri/`](ported-login-tauri/) | Electron IPC + HTML/CSS Login UI | 1.29 ms | ![Tauri login preview](ported-login-tauri/preview.png) |
| **Axum 0.8** (`axum`) | [`ported-login-axum/`](ported-login-axum/) | Express + FastAPI + Go `net/http` | 1.29 ms | ![Axum login preview](ported-login-axum/preview.png) |

## Starter & Medium-Scale Examples

| Framework | Example Directory | Source Input | Preview |
| --- | --- | --- | --- |
| **Dioxus + egui + iced** (Multi-Target) | [`ported-ops-workbench-app/`](ported-ops-workbench-app/) | Medium-scale React 19 + TS + Tailwind v4 Ops Workbench (17 files) | Multi-target (`ported/`, `ported-egui/`, `ported-iced/`) |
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
