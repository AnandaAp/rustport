use dioxus::prelude::*;

#[component]
pub fn IncidentRow(id: String, title: String, severity: String, locked: bool) -> Element {
    let mut selected = use_signal(|| false);
    // setter set_selected: assign via selected.set(value)
    let mut acknowledged = use_signal(|| false);
    // setter set_acknowledged: assign via acknowledged.set(value)
    rsx! {
        div {
            class: "flex items-center justify-between gap-4 rounded-lg border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4",
            div {
                class: "flex items-center gap-3",
                input {
                    r#type: "checkbox",
                    checked: selected,
                    onchange: move |_| { /* TODO port handler: () => setSelected(!selected) */ },
                }
                div {
                    class: "flex flex-col gap-1",
                    span {
                        class: "text-sm font-semibold text-slate-900 dark:text-slate-100",
                        "{id}"
                        ":"
                        "{title}"
                    }
                    span {
                        class: "text-xs font-medium text-danger",
                        "Severity:"
                        "{severity}"
                    }
                }
            }
            div {
                class: "flex items-center gap-2",
                button {
                    class: "rounded-md bg-brand px-3 py-1 text-xs font-semibold text-white hover:bg-blue-700 disabled:opacity-50",
                    onclick: move |_| { /* TODO port handler: () => setAcknowledged(true) */ },
                    "Acknowledge"
                }
                button {
                    class: "rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-1 text-xs font-semibold text-slate-700 dark:text-slate-300 disabled:opacity-50",
                    disabled: true,
                    onclick: move |_| { /* TODO port handler: () => setAcknowledged(false) */ },
                    "Escalate (Locked)"
                }
            }
        }
    }
}
