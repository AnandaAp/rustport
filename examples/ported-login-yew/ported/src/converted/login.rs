use yew::prelude::*;

#[function_component(Login)]
pub fn login() -> Html {
    html! {
        // rustport-sfc: astro frontmatter skipped (66 chars) - port manually
        <main class="min-h-screen bg-slate-950 flex items-center justify-center p-6">
            <section class="w-full max-w-lg rounded-2xl bg-slate-900 p-6 border border-slate-800">
                <h1 class="text-2xl font-bold text-white">
                    // rustport-expr: title
                </h1>
                <p class="text-sm text-slate-400">
                    { "Workspace environment:" }
                    // rustport-expr: environment
                </p>
                <a href="/status" class="mt-4 inline-block text-xs text-emerald-400">
                    { "System status" }
                </a>
            </section>
        </main>
    }
}
