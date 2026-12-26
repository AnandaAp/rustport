use dioxus::prelude::*;

#[component]
pub fn Page() -> Element {
    let mut email = use_signal(|| "");
    // setter set_email: assign via email.set(value)
    let mut password = use_signal(|| "");
    // setter set_password: assign via password.set(value)
    let mut show_password = use_signal(|| false);
    // setter set_show_password: assign via show_password.set(value)
    let mut remember_me = use_signal(|| true);
    // setter set_remember_me: assign via remember_me.set(value)
    let mut error_msg = use_signal(|| "");
    // setter set_error_msg: assign via error_msg.set(value)
    let mut is_submitting = use_signal(|| false);
    // setter set_is_submitting: assign via is_submitting.set(value)
    let email_input_ref = use_signal(|| None::<()>); // TODO port useRef: dioxus rsx has no DOM ref, wire onmounted/web-sys instead (initial: null, React type: HTMLInputElement | null)
    // useEffect deps: [] (run once on mount) (dioxus tracks signals read inside)
    use_effect(move || { /* TODO port useEffect body: emailInputRef.current?.focus(); */ });
    rsx! {
        main {
            class: "auth-shell flex items-center justify-center p-6",
            section {
                class: "w-full max-w-md rounded-2xl bg-slate-900 p-8 shadow-xl border border-slate-800",
                header {
                    class: "flex items-center gap-3 mb-6",
                    img {
                        src: "assets/public/brand-mark.svg",
                        alt: "Acme Cloud",
                        width: "32",
                        height: "32",
                    }
                    div {
                        h1 {
                            class: "text-xl font-bold text-white",
                            "Sign in to Acme Cloud"
                        }
                        p {
                            class: "text-sm text-slate-400",
                            "SSO and passkey-ready workspace access"
                        }
                    }
                }
                if error_msg {
                    div {
                        role: "alert",
                        class: "mb-4 rounded-lg bg-red-950 p-3 text-sm text-red-200",
                        span {
                            "{error_msg}"
                        }
                    }
                }
                form {
                    onsubmit: move |_| { /* TODO port handler: handleSubmit */ },
                    class: "flex flex-col gap-4",
                    label {
                        class: "flex flex-col gap-1 text-sm text-slate-200",
                        "Work email"
                        input {
                            // TODO port ref manually (dioxus onmounted/use_signal): emailInputRef
                            r#type: "email",
                            value: "{email}",
                            placeholder: "alex@acme.dev",
                            onchange: move |_| { /* TODO port handler: (e) => setEmail(e.target.value) */ },
                            class: "rounded-lg bg-slate-800 px-3 py-2 text-white border border-slate-700",
                        }
                    }
                    label {
                        class: "flex flex-col gap-1 text-sm text-slate-200",
                        "Password"
                        input {
                            r#type: "password",
                            value: "{password}",
                            placeholder: "Enter your password",
                            onchange: move |_| { /* TODO port handler: (e) => setPassword(e.target.value) */ },
                            class: "rounded-lg bg-slate-800 px-3 py-2 text-white border border-slate-700",
                        }
                    }
                    div {
                        class: "flex items-center justify-between text-sm text-slate-300",
                        label {
                            class: "flex items-center gap-2",
                            input {
                                r#type: "checkbox",
                                checked: remember_me,
                                onchange: move |_| { /* TODO port handler: () => setRememberMe(!rememberMe) */ },
                            }
                            "Keep me signed in for 30 days"
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| { /* TODO port handler: () => setShowPassword(!showPassword) */ },
                            "Toggle visibility"
                        }
                    }
                    button {
                        r#type: "submit",
                        disabled: is_submitting,
                        class: "w-full rounded-lg bg-blue-600 py-2.5 font-semibold text-white",
                        "Sign in"
                    }
                }
                div {
                    class: "mt-6 flex gap-3",
                    button {
                        r#type: "button",
                        onclick: move |_| { /* TODO port handler: () => setErrorMsg("") */ },
                        class: "flex-1 rounded-lg bg-slate-800 py-2 text-sm text-slate-200",
                        "Continue with GitHub"
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| { /* TODO port handler: () => setErrorMsg("") */ },
                        class: "flex-1 rounded-lg bg-slate-800 py-2 text-sm text-slate-200",
                        "Continue with Passkey"
                    }
                }
                footer {
                    class: "mt-6 text-center text-xs text-slate-400",
                    a {
                        href: "/register",
                        "New to Acme Cloud? Create a workspace"
                    }
                }
            }
        }
    }
}
