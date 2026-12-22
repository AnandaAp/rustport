use dioxus::prelude::*;

#[component]
pub fn Index() -> Element {
    rsx! {
        // document title (port to document head): Task Board
        div {
            id: "root",
        }
    }
}
