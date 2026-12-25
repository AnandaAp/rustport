use dioxus::prelude::*;

#[component]
pub fn Sidebar() -> Element {
    // TODO(rustport): hook useContext [OpsContext] (dioxus use_context)
    let mut active_nav = use_signal(|| "dashboard");
    // setter set_active_nav: assign via active_nav.set(value)
    rsx! {
        aside {
            class: "hidden md:flex flex-col w-64 bg-surface text-slate-100 dark:bg-slate-950 p-4 gap-4 border-r border-slate-800",
            div {
                class: "flex items-center gap-3 pb-3 border-b border-slate-800",
                img {
                    src: "assets/public/brand-mark.svg",
                    alt: "Ops Workbench",
                    width: "24",
                    height: "24",
                }
                h2 {
                    class: "text-base font-bold text-white",
                    "Ops Workbench"
                }
            }
            nav {
                class: "flex flex-col gap-2",
                button {
                    class: "rounded-lg px-3 py-2 text-left text-sm font-medium bg-brand text-white hover:bg-blue-700",
                    onclick: move |_| { /* TODO port handler: () => setActiveNav("dashboard") */ },
                    "Incident Dashboard"
                }
                button {
                    class: "rounded-lg px-3 py-2 text-left text-sm font-medium text-slate-300 hover:bg-slate-800",
                    onclick: move |_| { /* TODO port handler: () => setActiveNav("deployments") */ },
                    "Deployment Queue"
                }
                button {
                    class: "rounded-lg px-3 py-2 text-left text-sm font-medium text-slate-300 hover:bg-slate-800",
                    onclick: move |_| { /* TODO port handler: () => setActiveNav("settings") */ },
                    "Alert Settings"
                }
            }
            div {
                class: "mt-auto rounded-lg bg-slate-800 p-3 text-xs text-slate-300",
                p {
                    class: "font-semibold text-white",
                    "Active Cluster"
                }
                p {
                    class: "text-accent",
                    "{ops.region}"
                    "— Healthy"
                }
                p {
                    class: "text-slate-400",
                    "Section:"
                    "{active_nav}"
                }
            }
        }
    }
}
