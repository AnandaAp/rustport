// Stylesheet: assets/src/app.css (copied from src/app.css)
use leptos::prelude::*;

#[component]
pub fn Page2() -> impl IntoView {
    let (email, set_email) = signal("");
    let (sent, set_sent) = signal(false);
    view! {
        // rustport-sfc: <script> skipped (55 chars) - port manually
        <main class="min-h-screen bg-slate-950 flex items-center justify-center p-6">
            <section class="w-full max-w-md rounded-2xl bg-slate-900 p-8 border border-slate-800">
                <h1 class="text-xl font-bold text-white">
                    "Reset password"
                </h1>
                <Show when=move || sent.get()>
                    <p class="mt-3 text-sm text-emerald-300">
                        "Check your inbox for a recovery link."
                    </p>
                </Show>
                <form class="mt-4 flex flex-col gap-3">
                    <input type="email" value=move || email.clone() placeholder="you@pulse.io" />
                    <button type="submit" class="rounded-lg bg-orange-500 py-2 text-white">
                        "Send reset link"
                    </button>
                </form>
            </section>
        </main>
    }
}
