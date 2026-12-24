// Stylesheet: assets/src/app.css (copied from src/app.css)
// Stylesheet: assets/src/routes/card.module.css (copied from src/routes/card.module.css)
use leptos::prelude::*;

#[component]
pub fn Page3() -> impl IntoView {
    let (alerts_enabled, set_alerts_enabled) = signal(true);
    view! {
        // rustport-sfc: <script> skipped (39 chars) - port manually
        <section class="dashboard-shell">
            <h2>
                "Workspace Settings"
            </h2>
            <Show when=move || alerts_enabled>
                <p>
                    "Webhook alerts enabled"
                </p>
            </Show>
            <button on:click=move |_| { /* TODO port handler: toggleAlerts */ }>
                "Toggle Alerts"
            </button>
        </section>
    }
}
