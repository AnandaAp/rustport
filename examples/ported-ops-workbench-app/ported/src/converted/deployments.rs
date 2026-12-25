use dioxus::prelude::*;

#[component]
pub fn Deployments() -> Element {
    let mut env_filter = use_signal(|| "production");
    // setter set_env_filter: assign via env_filter.set(value)
    let mut dry_run = use_signal(|| true);
    // setter set_dry_run: assign via dry_run.set(value)
    let mut rollback_active = use_signal(|| false);
    // setter set_rollback_active: assign via rollback_active.set(value)
    // TODO(rustport): hook useMemo [[envFilter]] (dioxus use_memo): () => { return `Environment: ${envFilter}`; }, [envFilter]
    // TODO(rustport): hook useCallback [[]] (dioxus use_callback): () => { setRollbackActive(true); }, []
    // useEffect deps: [envFilter] (dioxus tracks signals read inside)
    use_effect(move || { /* TODO port useEffect body: console.log("poll deployments for", envFilter); */ });
    rsx! {
        main {
            class: "flex flex-col gap-6 p-6 bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100",
            header {
                class: "flex items-center justify-between gap-4",
                div {
                    class: "flex flex-col gap-1",
                    h1 {
                        class: "text-2xl font-bold text-slate-900 dark:text-white",
                        "Deployment Pipeline"
                    }
                    p {
                        class: "text-sm text-slate-600 dark:text-slate-400",
                        "{env_heading}"
                    }
                }
                div {
                    class: "flex items-center gap-2",
                    button {
                        class: "rounded-lg bg-brand px-4 py-2 text-sm font-semibold text-white hover:bg-blue-700",
                        onclick: move |_| { /* TODO port handler: () => setEnvFilter("production") */ },
                        "Production"
                    }
                    button {
                        class: "rounded-lg bg-slate-200 dark:bg-slate-800 px-4 py-2 text-sm font-semibold",
                        onclick: move |_| { /* TODO port handler: () => setEnvFilter("staging") */ },
                        "Staging"
                    }
                    button {
                        class: "rounded-lg bg-slate-200 dark:bg-slate-800 px-4 py-2 text-sm font-semibold",
                        onclick: move |_| { /* TODO port handler: () => setEnvFilter("canary") */ },
                        "Canary"
                    }
                }
            }
            section {
                class: "flex items-center justify-between rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4",
                label {
                    class: "flex items-center gap-2 text-sm font-medium",
                    input {
                        r#type: "checkbox",
                        checked: dry_run,
                        onchange: move |_| { /* TODO port handler: () => setDryRun(!dryRun) */ },
                    }
                    span {
                        "Run pre-flight canary verification (dry-run)"
                    }
                }
                div {
                    class: "flex items-center gap-2",
                    button {
                        class: "rounded-md bg-danger px-3 py-2 text-xs font-semibold text-white disabled:opacity-50",
                        onclick: move |_| { /* TODO port handler: handleRollback */ },
                        "Trigger Emergency Rollback"
                    }
                    button {
                        class: "rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-2 text-xs font-semibold disabled:opacity-50",
                        disabled: true,
                        "Freeze Window Active"
                    }
                }
            }
            section {
                class: "flex flex-col gap-3 overflow-y-auto max-h-80 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4",
                h2 {
                    class: "text-base font-semibold",
                    "Recent Releases"
                }
                div {
                    class: "flex items-center justify-between rounded-lg bg-slate-100 dark:bg-slate-800 p-3",
                    span {
                        class: "text-sm font-medium",
                        "rel-2026.12.25-01 — api-gateway (healthy)"
                    }
                    span {
                        class: "text-xs font-semibold text-accent",
                        "100% traffic"
                    }
                }
                div {
                    class: "flex items-center justify-between rounded-lg bg-slate-100 dark:bg-slate-800 p-3",
                    span {
                        class: "text-sm font-medium",
                        "rel-2026.12.25-02 — billing-worker (rolling)"
                    }
                    span {
                        class: "text-xs font-semibold text-brand",
                        "25% canary"
                    }
                }
            }
            if rollback_active {
                aside {
                    class: "rounded-xl border border-red-300 bg-red-50 dark:bg-red-950 p-4 text-sm text-danger",
                    "Rollback queued for"
                    "{env_filter}"
                    ". Monitoring replica drain status."
                }
            }
        }
    }
}
