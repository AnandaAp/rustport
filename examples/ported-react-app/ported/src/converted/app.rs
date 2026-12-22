// Stylesheet: assets/src/style.css (copied from src/style.css)
use dioxus::prelude::*;

#[component]
pub fn App() -> Element {
    let mut done = use_signal(|| false);
    // setter set_done: assign via done.set(value)
    rsx! {
        main {
            class: "board",
            img {
                src: "assets/public/logo.svg",
                alt: "logo",
            }
            h1 {
                "Task Board"
            }
            label {
                input {
                    r#type: "checkbox",
                    checked: "{{rustport: done}}",
                    onchange: move |_| { /* TODO port handler: () => setDone(!done) */ },
                }
                "Ship the port"
            }
        }
    }
}
