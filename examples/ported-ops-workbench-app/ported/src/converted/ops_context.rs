use dioxus::prelude::*;

#[component]
pub fn OpsContext(children: Element) -> Element {
    let mut region = use_signal(|| "ap-southeast-1");
    // setter set_region: assign via region.set(value)
    let mut dark_mode = use_signal(|| false);
    // setter set_dark_mode: assign via dark_mode.set(value)
    rsx! {
        section {
            class: "min-h-screen bg-slate-50 text-slate-900 dark:bg-slate-950 dark:text-slate-100",
            div {
                class: "flex items-center justify-between px-4 py-2 border-b border-slate-200 dark:border-slate-800",
                span {
                    class: "text-xs font-semibold uppercase text-slate-500",
                    "Region:"
                    "{region}"
                }
                button {
                    class: "rounded-md bg-brand px-3 py-1 text-xs font-semibold text-white",
                    onclick: move |_| { /* TODO port handler: () => setDarkMode(!darkMode) */ },
                    "Toggle Theme"
                }
            }
            {children}
        }
    }
}
