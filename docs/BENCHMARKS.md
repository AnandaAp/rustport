# Porting Benchmarks (`rustport` v0.3.2)

![rustport Porting Pipeline Benchmarks](benchmarks-chart.png)

End-to-end wall-clock benchmarks of the release binary (`cargo build --release --locked`) across all **18 committed examples** (**22 total port runs**, covering all 8 supported Rust target frameworks and all major source stacks).

## Methodology

- **Binary**: `target/release/rustport` (v0.3.2 baseline — single-crate core pipeline unchanged in `v0.3.3`, numbers not re-measured in `v0.3.4-rc.2`; pure-`std`, zero external runtime dependencies).
- **Environment**: `Linux x86_64`, temporary local disk output per iteration.
- **Measurement**: 1 warmup run + **5 timed runs** per example; values report the **median wall-clock time in milliseconds** for three full CLI process invocations (`rustport scan --json`, `rustport port --json`, `rustport verify --json`).
- **Summary**: **22 / 22 runs verified `passed: true`** (`0` missing/orphaned/drift/symlink violations). `port` takes **1.15 ms – 4.94 ms**; full `scan → port → verify` takes **2.91 ms – 7.22 ms**.

## Login Portal Examples (Low–Medium Complexity, All 8 Target Frameworks)

| Example | Target | Source Stack | Source (Files / LOC) | Ported (Files / LOC) | `scan` (ms) | `port` (ms) | `verify` (ms) | Total (ms) | Verify |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| [`ported-login-dioxus`](../examples/ported-login-dioxus/) | `dioxus` | React 19 + Next.js + Tailwind v4 | 6 / 186 | 13 / 369 | 0.92 | 2.81 | 1.12 | **4.85** | PASS |
| [`ported-login-leptos`](../examples/ported-login-leptos/) | `leptos` | SvelteKit + Runes + Tailwind v4 | 5 / 92 | 12 / 260 | 1.00 | 2.02 | 1.09 | **4.11** | PASS |
| [`ported-login-yew`](../examples/ported-login-yew/) | `yew` | Vue 3 SFC + Astro + Tailwind v3 | 6 / 87 | 14 / 241 | 0.99 | 2.02 | 1.10 | **4.11** | PASS |
| [`ported-login-egui`](../examples/ported-login-egui/) | `egui` | HTML + Tailwind v4 + CSS | 4 / 57 | 9 / 313 | 0.90 | 1.72 | 1.04 | **3.66** | PASS |
| [`ported-login-iced`](../examples/ported-login-iced/) | `iced` | React TSX + Tailwind v4 | 4 / 72 | 9 / 297 | 0.87 | 1.68 | 1.15 | **3.70** | PASS |
| [`ported-login-slint`](../examples/ported-login-slint/) | `slint` | Qt QML + HTML Kiosk | 3 / 77 | 6 / 204 | 0.86 | 1.24 | 0.94 | **3.04** | PASS |
| [`ported-login-tauri`](../examples/ported-login-tauri/) | `tauri` | Electron IPC + Login UI | 5 / 58 | 6 / 163 | 0.90 | 1.29 | 0.92 | **3.11** | PASS |
| [`ported-login-axum`](../examples/ported-login-axum/) | `axum` | Express + FastAPI + Go net/http | 4 / 59 | 6 / 169 | 0.87 | 1.29 | 0.97 | **3.13** | PASS |

## Starter Single-Framework Examples

| Example | Target | Source Stack | Source (Files / LOC) | Ported (Files / LOC) | `scan` (ms) | `port` (ms) | `verify` (ms) | Total (ms) | Verify |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| [`ported-react-app`](../examples/ported-react-app/) | `dioxus` | React 19 TSX + CSS + SVG | 5 / 27 | 10 / 141 | 0.86 | 1.58 | 1.01 | **3.45** | PASS |
| [`ported-sveltekit-tailwind-app`](../examples/ported-sveltekit-tailwind-app/) | `leptos` | SvelteKit + Tailwind v4 | 7 / 56 | 14 / 273 | 0.93 | 1.94 | 1.11 | **3.98** | PASS |
| [`ported-yew-app`](../examples/ported-yew-app/) | `yew` | React 19 TSX + CSS | 4 / 25 | 10 / 149 | 0.87 | 1.51 | 1.01 | **3.39** | PASS |
| [`ported-egui-app`](../examples/ported-egui-app/) | `egui` | Electron HTML | 2 / 16 | 8 / 163 | 0.89 | 1.29 | 0.95 | **3.13** | PASS |
| [`ported-iced-app`](../examples/ported-iced-app/) | `iced` | Electron HTML | 2 / 16 | 8 / 178 | 0.84 | 1.30 | 1.03 | **3.17** | PASS |
| [`ported-slint-app`](../examples/ported-slint-app/) | `slint` | Electron HTML | 2 / 16 | 6 / 131 | 0.87 | 1.15 | 0.89 | **2.91** | PASS |
| [`ported-tauri-ipc-app`](../examples/ported-tauri-ipc-app/) | `tauri` | Electron IPC | 3 / 19 | 6 / 129 | 0.97 | 1.18 | 0.92 | **3.07** | PASS |
| [`ported-axum-api-app`](../examples/ported-axum-api-app/) | `axum` | Express HTTP API | 2 / 13 | 6 / 126 | 0.89 | 1.25 | 0.92 | **3.06** | PASS |

## Medium-Scale Multi-Target Real-World Apps

| Example | Target | Source Stack | Source (Files / LOC) | Ported (Files / LOC) | `scan` (ms) | `port` (ms) | `verify` (ms) | Total (ms) | Verify |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| [`ported-ops-workbench-app`](../examples/ported-ops-workbench-app/) | `dioxus` | React 19 + TS + Tailwind v4 (16f) | 17 / 647 | 21 / 784 | 0.98 | 4.94 | 1.30 | **7.22** | PASS |
| [`ported-ops-workbench-app`](../examples/ported-ops-workbench-app/) | `egui` | React 19 + TS + Tailwind v4 (16f) | 17 / 647 | 17 / 824 | 0.98 | 3.44 | 1.40 | **5.82** | PASS |
| [`ported-ops-workbench-app`](../examples/ported-ops-workbench-app/) | `iced` | React 19 + TS + Tailwind v4 (16f) | 17 / 647 | 17 / 721 | 0.94 | 3.65 | 1.29 | **5.88** | PASS |
| [`ported-release-studio-app`](../examples/ported-release-studio-app/) | `leptos` | Vue 3 + Express + Electron (15f) | 15 / 297 | 16 / 352 | 0.94 | 2.37 | 1.13 | **4.44** | PASS |
| [`ported-release-studio-app`](../examples/ported-release-studio-app/) | `axum` | Vue 3 + Express + Electron (15f) | 15 / 297 | 6 / 186 | 0.99 | 1.41 | 0.96 | **3.36** | PASS |
| [`ported-release-studio-app`](../examples/ported-release-studio-app/) | `tauri` | Vue 3 + Express + Electron (15f) | 15 / 297 | 6 / 158 | 1.00 | 1.42 | 1.13 | **3.55** | PASS |

## Reproducing Locally

```bash
cargo build --release --locked
# Example: time a single Login Portal port + verify run
./target/release/rustport scan --source examples/ported-login-dioxus/source --no-config --json
./target/release/rustport port --source examples/ported-login-dioxus/source --output /tmp/login-dioxus --framework dioxus --copy-assets --no-config --json
./target/release/rustport verify --output /tmp/login-dioxus --json
```
