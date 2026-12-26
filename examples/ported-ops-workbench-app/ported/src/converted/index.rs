use dioxus::prelude::*;

#[component]
pub fn Index() -> Element {
    rsx! {
        // document title (port to document head): Ops Workbench — Incident &amp; Deployment Console
        header {
            class: "boot-shell border-b border-slate-200 dark:border-slate-800",
            style: "background: #0f172a; color: #f8fafc;",
            div {
                class: "flex items-center gap-3",
                img {
                    src: "assets/public/brand-mark.svg",
                    srcset: "/brand-mark.svg 1x, /brand-mark.svg 2x",
                    alt: "Ops Workbench Logo",
                    width: "28",
                    height: "28",
                }
                span {
                    class: "text-lg font-bold",
                    "Ops Workbench"
                }
            }
            span {
                class: "rounded-full bg-emerald-600 px-3 py-1 text-xs font-semibold text-white",
                "All Regions Nominal"
            }
        }
        div {
            id: "root",
        }
        script {
            r#type: "module",
            src: "/src/main.tsx",
            // inline <script> skipped (0 chars) — port manually
        }
    }
}
