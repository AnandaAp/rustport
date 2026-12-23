// Stylesheet: assets/src/app.css (copied from src/app.css)
// Stylesheet: assets/src/routes/card.module.css (copied from src/routes/card.module.css)
use leptos::prelude::*;

#[component]
pub fn Page(#[prop(optional)] order_id: String) -> impl IntoView {
    view! {
        // rustport-sfc: <script> skipped (43 chars) - port manually
        <article class="dashboard-shell">
            <h2>
                "Order Detail"
            </h2>
            <p>
                "Tracking order"
                { order_id }
            </p>
        </article>
    }
}
