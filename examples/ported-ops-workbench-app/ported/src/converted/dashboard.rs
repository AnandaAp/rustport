use dioxus::prelude::*;

#[component]
pub fn Dashboard() -> Element {
    // TODO(rustport): hook useContext [OpsContext] (dioxus use_context)
    let mut search_query = use_signal(|| "");
    // setter set_search_query: assign via search_query.set(value)
    let mut severity_filter = use_signal(|| "all");
    // setter set_severity_filter: assign via severity_filter.set(value)
    let mut only_unacked = use_signal(|| true);
    // setter set_only_unacked: assign via only_unacked.set(value)
    // TODO port useState initializer for active_tags: ["edge", "db"]
    let mut active_tags = use_signal(|| ());
    // setter set_active_tags: assign via active_tags.set(value)
    // TODO(rustport): hook useMemo [[ops.region, severityFilter]] (dioxus use_memo): () => { return `${ops.region} (${severityFilter})`; }, [ops.region, severityFilter]
    // TODO(rustport): hook useCallback [[]] (dioxus use_callback): () => { setSearchQuery(""); setSeverityFilter("all"); setOnlyUnacked(false); }, []
    // TODO(rustport): cleanup detected in useEffect (port teardown manually)
    // useEffect deps: [] (run once on mount) (dioxus tracks signals read inside)
    use_effect(move || { /* TODO port useEffect body: console.log("connect incident stream"); return () => { console.log("disconnect incident stream"); }; */ });
    // useEffect deps: [ops.region, severityFilter] (dioxus tracks signals read inside)
    use_effect(move || { /* TODO port useEffect body: console.log("sync incidents", ops.region, severityFilter); */ });
    // TODO(rustport): hook useEffect [opaque-deps: [activeTags.join(",")]] (dioxus tracks signals read inside)
    use_effect(move || { /* TODO port useEffect body: console.log("sync tag subscriptions", activeTags); */ });
    rsx! {
        main {
            class: "flex flex-col gap-6 p-6 bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100",
            header {
                class: "flex items-center justify-between gap-4",
                div {
                    class: "flex flex-col gap-1",
                    h1 {
                        class: "text-2xl font-bold text-slate-900 dark:text-white",
                        "Incident Command Dashboard"
                    }
                    p {
                        class: "text-sm text-slate-600 dark:text-slate-400",
                        "Active scope:"
                        "{summary_label}"
                    }
                }
                button {
                    class: "rounded-lg bg-brand px-4 py-2 text-sm font-semibold text-white hover:bg-blue-700",
                    onclick: move |_| { /* TODO port handler: handleResetFilters */ },
                    "Reset Filters"
                }
            }
            section {
                class: "grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4",
                div {
                    class: "rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-md",
                    span {
                        class: "text-xs font-semibold uppercase text-slate-500",
                        "Open SEV-1"
                    }
                    strong {
                        class: "text-2xl font-bold text-danger",
                        "2"
                    }
                }
                div {
                    class: "rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-md",
                    span {
                        class: "text-xs font-semibold uppercase text-slate-500",
                        "MTTR (24h)"
                    }
                    strong {
                        class: "text-2xl font-bold text-slate-900 dark:text-white",
                        "14m"
                    }
                }
                div {
                    class: "rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-md",
                    span {
                        class: "text-xs font-semibold uppercase text-slate-500",
                        "Error Budget"
                    }
                    strong {
                        class: "text-2xl font-bold text-accent",
                        "99.94%"
                    }
                }
                div {
                    class: "rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-md",
                    span {
                        class: "text-xs font-semibold uppercase text-slate-500",
                        "Active Responders"
                    }
                    strong {
                        class: "text-2xl font-bold text-slate-900 dark:text-white",
                        "7"
                    }
                }
            }
            section {
                class: "flex flex-wrap items-center gap-3 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4",
                input {
                    r#type: "text",
                    value: "{search_query}",
                    placeholder: "Filter by service, incident ID, or owner...",
                    class: "flex-1 rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-2 text-sm bg-white dark:bg-slate-950",
                    onchange: move |_| { /* TODO port handler: (e) => setSearchQuery(e.target.value) */ },
                }
                button {
                    class: "rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-2 text-xs font-semibold",
                    onclick: move |_| { /* TODO port handler: () => setSeverityFilter("sev1") */ },
                    "SEV-1 Only"
                }
                button {
                    class: "rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-2 text-xs font-semibold",
                    onclick: move |_| { /* TODO port handler: () => setSeverityFilter("all") */ },
                    "All Severities"
                }
                label {
                    class: "flex items-center gap-2 text-xs font-medium",
                    input {
                        r#type: "checkbox",
                        checked: only_unacked,
                        onchange: move |_| { /* TODO port handler: () => setOnlyUnacked(!onlyUnacked) */ },
                    }
                    span {
                        "Unacknowledged only"
                    }
                }
            }
            section {
                class: "flex flex-col gap-3 overflow-y-auto max-h-96 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4",
                h2 {
                    class: "text-base font-semibold text-slate-900 dark:text-white",
                    "Live Incident Queue"
                }
                div {
                    class: "flex items-center justify-between rounded-lg bg-slate-100 dark:bg-slate-800 p-3",
                    span {
                        class: "text-sm font-medium",
                        "INC-4092 — Primary DB connection saturation"
                    }
                    button {
                        class: "rounded-md bg-brand px-3 py-1 text-xs font-semibold text-white",
                        onclick: move |_| { /* TODO port handler: () => setActiveTags(["edge", "db", "urgent"]) */ },
                        "Tag Urgent"
                    }
                }
                div {
                    class: "flex items-center justify-between rounded-lg bg-slate-100 dark:bg-slate-800 p-3",
                    span {
                        class: "text-sm font-medium",
                        "INC-4088 — Edge TLS handshake spike (ap-southeast-1)"
                    }
                    button {
                        class: "rounded-md bg-slate-300 dark:bg-slate-700 px-3 py-1 text-xs font-semibold disabled:opacity-50",
                        disabled: true,
                        "Auto-Mitigated"
                    }
                }
            }
        }
    }
}
