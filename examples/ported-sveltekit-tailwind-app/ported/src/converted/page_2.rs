// Stylesheet: assets/src/app.css (copied from src/app.css)
// Stylesheet: assets/src/routes/card.module.css (copied from src/routes/card.module.css)
use leptos::prelude::*;

#[component]
pub fn Page2() -> impl IntoView {
    let (active_orders, set_active_orders) = signal(4);
    // TODO port Svelte $derived urgent_orders (leptos Memo::new): activeOrders * 2
    // TODO port Svelte $state initializer for items: ["ORD-101", "ORD-102", "ORD-103"]
    let (items, set_items) = signal(());
    view! {
        // rustport-sfc: <script> skipped (143 chars) - port manually
        <main class=move || if active_orders > 0 { "dashboard-shell active" } else { "dashboard-shell" }>
            <header>
                <img src="assets/public/badge.svg" alt="Ops Dashboard" />
                <h1>
                    "Operations Overview ("
                    { active_orders }
                    "active /"
                    { urgent_orders }
                    "queued)"
                </h1>
            </header>
            <Show when=move || active_orders > 0 fallback=|| view! {
                    <p>
                        "No pending orders"
                    </p>
                }>
                <p>
                    "Queue healthy"
                </p>
            </Show>
            <ul>
                // TODO: add a stable key for this list
                <For
                    each=move || items.clone()
                    key=|order| order.clone()
                    children=move |order| view! {
                        <li>
                            { order }
                        </li>
                    }
                />
            </ul>
            <button on:click=move |_| { /* TODO port handler: refreshQueue */ }>
                "Refresh Queue"
            </button>
        </main>
    }
}
