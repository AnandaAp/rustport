// Stylesheet: assets/src/style.css (copied from src/style.css)
use yew::prelude::*;

#[function_component(App)]
pub fn app() -> Html {
    let saved = use_state(|| false);
    // setter set_saved: assign via saved.set(value)
    html! {
        <section class="notes">
            <h1>
                { "Quick Notes" }
            </h1>
            <p>
                { "Keep drafts synced in pure Rust WASM." }
            </p>
            <button onclick={Callback::from(move |_| { /* TODO port handler: () => setSaved(true) */ })}>
                { if saved {
                    html! {
                        <>
                            { "Saved" }
                        </>
                    }
                } else {
                    html! {
                        <>
                            { "Save Note" }
                        </>
                    }
                } }
            </button>
        </section>
    }
}
