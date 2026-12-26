use dioxus::prelude::*;

#[component]
pub fn AuthBadge(label: String, verified: bool) -> Element {
    rsx! {
        span {
            class: "inline-flex items-center gap-1 rounded-full bg-emerald-950 px-3 py-1 text-xs text-emerald-300",
            strong {
                "{label}"
            }
            if verified {
                em {
                    "TLS 1.3 Verified"
                }
            }
        }
    }
}
