use leptos::prelude::*;

#[component]
pub fn Index() -> impl IntoView {
    let (active_channel, set_active_channel) = signal("beta");
    let (show_drafts, set_show_drafts) = signal(true);
    // TODO port Vue ref initializer for releases: ["v0.3.1-beta03", "v0.3.1-beta02", "v0.3.0"]
    let (releases, set_releases) = signal(());
    view! {
        // rustport-sfc: <script> skipped (162 chars) - port manually
        <main class="flex flex-col gap-6 p-6 bg-slate-50 dark:bg-slate-950 text-ink dark:text-slate-100">
            <header class="flex items-center justify-between gap-4">
                <div class="flex items-center gap-3">
                    <img src="assets/public/studio-icon.svg" alt="Release Studio" width="28" height="28" />
                    <h1 class="text-2xl font-bold text-ink dark:text-white">
                        "Release Studio"
                    </h1>
                </div>
                <div class="flex items-center gap-2">
                    <button class="rounded-lg bg-studio px-4 py-2 text-sm font-semibold text-white hover:bg-indigo-700" on:click=move |_| { /* TODO port handler: activeChannel = 'stable' */ }>
                        "Promote Stable"
                    </button>
                    <button class="rounded-lg bg-slate-200 dark:bg-slate-800 px-4 py-2 text-sm font-semibold" on:click=move |_| { /* TODO port handler: showDrafts = !showDrafts */ }>
                        "Toggle Drafts"
                    </button>
                </div>
            </header>
            <section class="grid grid-cols-1 md:grid-cols-3 gap-4">
                <article class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-lg">
                    <span class="text-xs font-semibold text-slate-500">
                        "Active Channel"
                    </span>
                    <strong class="text-xl font-bold text-studio">
                        { active_channel }
                    </strong>
                </article>
                <article class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-lg">
                    <span class="text-xs font-semibold text-slate-500">
                        "Signed Artifacts"
                    </span>
                    <strong class="text-xl font-bold text-mint">
                        "18 / 18"
                    </strong>
                </article>
                <article class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-lg">
                    <span class="text-xs font-semibold text-slate-500">
                        "Pending Approvals"
                    </span>
                    <strong class="text-xl font-bold text-amberalert">
                        "1"
                    </strong>
                </article>
            </section>
            <section class="flex flex-col gap-3 overflow-y-auto rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
                <h2 class="text-base font-semibold">
                    "Release Candidates"
                </h2>
                <Show when=move || show_drafts fallback=|| view! {
                        <p class="text-xs text-slate-500">
                            "Draft builds hidden."
                        </p>
                    }>
                    <p class="text-xs text-mint">
                        "Showing draft and pre-release builds."
                    </p>
                </Show>
                <ul class="flex flex-col gap-2">
                    <For
                        each=move || releases.clone()
                        key=|rel| rel.clone()
                        children=move |rel| view! {
                            <li class="rounded-lg bg-slate-100 dark:bg-slate-800 p-3 text-sm font-medium">
                                { rel }
                            </li>
                        }
                    />
                </ul>
            </section>
        </main>
    }
}
