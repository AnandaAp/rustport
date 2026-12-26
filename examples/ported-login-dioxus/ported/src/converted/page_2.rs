use dioxus::prelude::*;

#[component]
pub fn Page2() -> Element {
    let mut workspace = use_signal(|| "");
    // setter set_workspace: assign via workspace.set(value)
    let mut email = use_signal(|| "");
    // setter set_email: assign via email.set(value)
    let mut accepted_terms = use_signal(|| false);
    // setter set_accepted_terms: assign via accepted_terms.set(value)
    rsx! {
        main {
            class: "auth-shell flex items-center justify-center p-6",
            section {
                class: "w-full max-w-md rounded-2xl bg-slate-900 p-8 border border-slate-800",
                h1 {
                    class: "text-xl font-bold text-white",
                    "Create your workspace"
                }
                form {
                    class: "mt-4 flex flex-col gap-4",
                    input {
                        r#type: "text",
                        value: "{workspace}",
                        placeholder: "Workspace name",
                        onchange: move |_| { /* TODO port handler: (e) => setWorkspace(e.target.value) */ },
                    }
                    input {
                        r#type: "email",
                        value: "{email}",
                        placeholder: "owner@company.dev",
                        onchange: move |_| { /* TODO port handler: (e) => setEmail(e.target.value) */ },
                    }
                    label {
                        class: "flex items-center gap-2 text-sm text-slate-300",
                        input {
                            r#type: "checkbox",
                            checked: accepted_terms,
                            onchange: move |_| { /* TODO port handler: () => setAcceptedTerms(!acceptedTerms) */ },
                        }
                        "I accept the security policy"
                    }
                    button {
                        r#type: "submit",
                        class: "rounded-lg bg-blue-600 py-2 text-white",
                        "Create account"
                    }
                }
            }
        }
    }
}
