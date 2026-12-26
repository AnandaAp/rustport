use dioxus::prelude::*;

#[component]
pub fn Settings() -> Element {
    let mut webhook_url = use_signal(|| "https://hooks.ops.internal/incidents");
    // setter set_webhook_url: assign via webhook_url.set(value)
    let mut slack_channel = use_signal(|| "#sre-alerts");
    // setter set_slack_channel: assign via slack_channel.set(value)
    let mut pager_escalation = use_signal(|| true);
    // setter set_pager_escalation: assign via pager_escalation.set(value)
    let mut saved_notice = use_signal(|| false);
    // setter set_saved_notice: assign via saved_notice.set(value)
    rsx! {
        main {
            class: "flex flex-col gap-6 p-6 bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100",
            header {
                class: "flex flex-col gap-1",
                h1 {
                    class: "text-2xl font-bold text-slate-900 dark:text-white",
                    "Alert Routing & Escalation Settings"
                }
                p {
                    class: "text-sm text-slate-600 dark:text-slate-400",
                    "Configure outbound incident webhooks, chat channels, and on-call paging."
                }
            }
            section {
                class: "flex flex-col gap-4 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6",
                div {
                    class: "flex flex-col gap-2",
                    label {
                        class: "text-xs font-semibold uppercase text-slate-500",
                        "Webhook Endpoint"
                    }
                    input {
                        r#type: "text",
                        value: "{webhook_url}",
                        class: "rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-2 text-sm bg-white dark:bg-slate-950",
                        onchange: move |_| { /* TODO port handler: (e) => setWebhookUrl(e.target.value) */ },
                    }
                }
                div {
                    class: "flex flex-col gap-2",
                    label {
                        class: "text-xs font-semibold uppercase text-slate-500",
                        "Primary Slack Channel"
                    }
                    input {
                        r#type: "text",
                        value: "{slack_channel}",
                        class: "rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-2 text-sm bg-white dark:bg-slate-950",
                        onchange: move |_| { /* TODO port handler: (e) => setSlackChannel(e.target.value) */ },
                    }
                }
                label {
                    class: "flex items-center gap-2 text-sm font-medium",
                    input {
                        r#type: "checkbox",
                        checked: pager_escalation,
                        onchange: move |_| { /* TODO port handler: () => setPagerEscalation(!pagerEscalation) */ },
                    }
                    span {
                        "Auto-page secondary on-call after 10 minutes unacknowledged"
                    }
                }
                div {
                    class: "flex items-center gap-3 pt-2",
                    button {
                        class: "rounded-lg bg-brand px-4 py-2 text-sm font-semibold text-white hover:bg-blue-700",
                        onclick: move |_| { /* TODO port handler: () => setSavedNotice(true) */ },
                        "Save Configuration"
                    }
                    button {
                        class: "rounded-lg bg-slate-200 dark:bg-slate-800 px-4 py-2 text-sm font-semibold",
                        onclick: move |_| { /* TODO port handler: () => setSavedNotice(false) */ },
                        "Reset"
                    }
                }
                if saved_notice {
                    p {
                        class: "text-xs font-semibold text-accent",
                        "Alert routing configuration saved."
                    }
                }
            }
        }
    }
}
