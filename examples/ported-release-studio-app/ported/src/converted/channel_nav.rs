use leptos::prelude::*;

#[component]
pub fn ChannelNav() -> impl IntoView {
    let (selected, set_selected) = signal("overview");
    view! {
        // rustport-sfc: <script> skipped (62 chars) - port manually
        <nav class="flex items-center justify-between px-6 py-3 bg-ink text-white border-b border-slate-800">
            <div class="flex items-center gap-3">
                <img src="assets/public/studio-icon.svg" alt="Studio" width="22" height="22" />
                <span class="text-sm font-bold">
                    "Release Studio"
                </span>
            </div>
            <div class="flex items-center gap-2">
                <button class="rounded-md bg-studio px-3 py-1 text-xs font-semibold text-white" on:click=move |_| { /* TODO port handler: selected = 'overview' */ }>
                    "Overview"
                </button>
                <button class="rounded-md bg-slate-800 px-3 py-1 text-xs font-semibold text-slate-200" on:click=move |_| { /* TODO port handler: selected = 'channels' */ }>
                    "Channels"
                </button>
            </div>
        </nav>
    }
}
