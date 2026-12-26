// Stylesheet: assets/src/app.css (copied from src/app.css)
use leptos::prelude::*;

#[component]
pub fn Page() -> impl IntoView {
    let (email, set_email) = signal("");
    let (password, set_password) = signal("");
    let (remember, set_remember) = signal(true);
    let (error_msg, set_error_msg) = signal("");
    let (providers, set_providers) = signal(vec!["GitHub", "Google", "SAML SSO"]);
    view! {
        // rustport-sfc: <script> skipped (270 chars) - port manually
        <main class="min-h-screen bg-slate-950 flex items-center justify-center p-6">
            <section class="w-full max-w-md rounded-2xl bg-slate-900 p-8 border border-slate-800">
                <header class="flex items-center gap-3 mb-6">
                    <img src="/shield.svg" alt="Shield" width="28" height="28" />
                    <h1 class="text-xl font-bold text-white">
                        "Sign in to Pulse"
                    </h1>
                </header>
                <Show when=move || error_msg.get()>
                    <div role="alert" class="mb-4 rounded-lg bg-red-950 p-3 text-sm text-red-200">
                        { error_msg }
                    </div>
                </Show>
                <form on:submit=move |_| { /* TODO port handler: submitLogin */ } class="flex flex-col gap-4">
                    <label class="text-sm text-slate-300">
                        "Email"
                        <input type="email" value=move || email.clone() placeholder="you@pulse.io" class="w-full rounded-lg bg-slate-800 px-3 py-2 text-white" />
                    </label>
                    <label class="text-sm text-slate-300">
                        "Password"
                        <input type="password" value=move || password.clone() placeholder="Password" class="w-full rounded-lg bg-slate-800 px-3 py-2 text-white" />
                    </label>
                    <label class="flex items-center gap-2 text-sm text-slate-300">
                        <input type="checkbox" checked=move || remember />
                        "Remember this device"
                    </label>
                    <button type="submit" class="rounded-lg bg-orange-500 py-2.5 font-semibold text-white">
                        "Sign in"
                    </button>
                </form>
                <div class="mt-6 flex flex-col gap-2">
                    // TODO: add a stable key for this list
                    <For
                        each=move || providers.get()
                        key=|provider| provider.clone()
                        children=move |provider| view! {
                            <button type="button" on:click=move |_| { /* TODO port handler: submitLogin */ } class="rounded-lg bg-slate-800 py-2 text-sm text-slate-200">
                                { provider }
                            </button>
                        }
                    />
                </div>
                <footer class="mt-4 text-xs text-slate-400">
                    <a href="/reset-password">
                        "Forgot your password?"
                    </a>
                </footer>
            </section>
        </main>
    }
}
