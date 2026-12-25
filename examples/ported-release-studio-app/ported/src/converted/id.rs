use leptos::prelude::*;

#[component]
pub fn Id() -> impl IntoView {
    let (verified, set_verified) = signal(false);
    let (freeze_window, set_freeze_window) = signal(true);
    view! {
        // rustport-sfc: <script> skipped (90 chars) - port manually
        <main class="flex flex-col gap-6 p-6 bg-slate-50 dark:bg-slate-950 text-ink dark:text-slate-100">
            <header class="flex items-center justify-between gap-4">
                <div class="flex flex-col gap-1">
                    <h1 class="text-2xl font-bold">
                        "Release Artifact Inspection"
                    </h1>
                    <p class="text-sm text-slate-600 dark:text-slate-400">
                        "Inspect SHA-256 checksums, SBOM attestations, and desktop signatures."
                    </p>
                </div>
                <div class="flex items-center gap-2">
                    <button class="rounded-lg bg-mint px-4 py-2 text-sm font-semibold text-white disabled:opacity-50" on:click=move |_| { /* TODO port handler: verified = true */ }>
                        "Verify Signatures"
                    </button>
                    <button class="rounded-lg bg-slate-200 dark:bg-slate-800 px-4 py-2 text-sm font-semibold disabled:opacity-50" disabled>
                        "Publish (Freeze Window)"
                    </button>
                </div>
            </header>
            <section class="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 flex flex-col gap-2">
                <Show when=move || verified.get() fallback=|| view! {
                        <span class="text-sm text-amberalert">
                            "Verification pending operator sign-off."
                        </span>
                    }>
                    <span class="text-sm font-semibold text-mint">
                        "All bundle signatures verified."
                    </span>
                </Show>
                <Show when=move || freeze_window.get()>
                    <span class="text-xs text-slate-500">
                        "Production freeze active until 08:00 UTC."
                    </span>
                </Show>
            </section>
        </main>
    }
}
