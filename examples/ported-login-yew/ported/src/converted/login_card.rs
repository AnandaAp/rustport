use yew::prelude::*;

#[function_component(LoginCard)]
pub fn login_card() -> Html {
    let email = use_state(|| "");
    let password = use_state(|| "");
    let remember_me = use_state(|| true);
    let show_error = use_state(|| false);
    let sso_options = use_state(|| vec!["GitHub Enterprise", "Okta SSO", "Hardware Key"]);
    html! {
        // rustport-sfc: <script> skipped (272 chars) - port manually
        <section class="w-full max-w-md rounded-2xl bg-slate-900 p-8 border border-slate-800">
            <header class="flex items-center gap-3 mb-6">
                <img src="assets/public/lock.svg" alt="Vault Lock" width="28" height="28" />
                <h1 class="text-xl font-bold text-white">
                    { "Sign in to Harbor" }
                </h1>
            </header>
            { if show_error {
                html! {
                    <>
                        <div role="alert" class="mb-4 rounded-lg bg-red-950 p-3 text-sm text-red-200">
                            { "Invalid email or password." }
                        </div>
                    </>
                }
            } else {
                html! {}
            } }
            <form onsubmit={Callback::from(move |_| { /* TODO port handler: onSubmit */ })} class="flex flex-col gap-4">
                <label class="text-sm text-slate-300">
                    { "Work email" }
                    <input type="email" placeholder="dev@harbor.io" class="w-full rounded-lg bg-slate-800 px-3 py-2 text-white" />
                </label>
                <label class="text-sm text-slate-300">
                    { "Password" }
                    <input type="password" placeholder="Enter password" class="w-full rounded-lg bg-slate-800 px-3 py-2 text-white" />
                </label>
                <label class="flex items-center gap-2 text-sm text-slate-300">
                    <input type="checkbox" />
                    { "Trust this browser for 14 days" }
                </label>
                <button type="submit" class="rounded-lg bg-emerald-600 py-2.5 font-semibold text-white">
                    { "Sign in" }
                </button>
            </form>
            <ul class="mt-6 flex flex-col gap-2">
                { for sso_options.iter().map(|item| html! {
                    <li class="rounded-lg bg-slate-800 px-3 py-2 text-sm text-slate-200">
                        { item }
                    </li>
                }) }
            </ul>
        </section>
    }
}
