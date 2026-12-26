use dioxus::prelude::*;

#[component]
pub fn App() -> Element {
    let mut view = use_signal(|| "dashboard");
    // setter set_view: assign via view.set(value)
    rsx! {
        OpsProvider {
            div {
                class: "flex min-h-screen bg-slate-50 dark:bg-slate-950",
                Sidebar {
                }
                div {
                    class: "flex-1 flex flex-col",
                    nav {
                        class: "flex items-center gap-2 px-6 py-3 border-b border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900",
                        button {
                            class: "rounded-md bg-brand px-3 py-1 text-xs font-semibold text-white",
                            onclick: move |_| { /* TODO port handler: () => setView("dashboard") */ },
                            "Dashboard"
                        }
                        button {
                            class: "rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-1 text-xs font-semibold",
                            onclick: move |_| { /* TODO port handler: () => setView("deployments") */ },
                            "Deployments"
                        }
                        button {
                            class: "rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-1 text-xs font-semibold",
                            onclick: move |_| { /* TODO port handler: () => setView("settings") */ },
                            "Settings"
                        }
                    }
                    if view == "dashboard" {
                        Dashboard {
                        }
                    }
                    if view == "deployments" {
                        Deployments {
                        }
                    }
                    if view == "settings" {
                        Settings {
                        }
                    }
                }
            }
        }
    }
}
