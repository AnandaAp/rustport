use dioxus::prelude::*;

#[component]
pub fn MetricCard(label: String, value: String, delta: String) -> Element {
    rsx! {
        article {
            class: "rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 shadow-md backdrop-blur-sm flex flex-col gap-2",
            span {
                class: "text-xs font-semibold uppercase text-slate-500 dark:text-slate-400",
                "{label}"
            }
            strong {
                class: "text-2xl font-bold text-slate-900 dark:text-white",
                "{value}"
            }
            span {
                class: "text-xs font-medium text-accent",
                "{delta}"
            }
        }
    }
}
