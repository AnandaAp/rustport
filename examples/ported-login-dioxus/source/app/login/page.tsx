import { useEffect, useRef, useState } from "react";

export default function LoginPage() {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [rememberMe, setRememberMe] = useState(true);
  const [errorMsg, setErrorMsg] = useState("");
  const [isSubmitting, setIsSubmitting] = useState(false);
  const emailInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    emailInputRef.current?.focus();
  }, []);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!email.includes("@")) {
      setErrorMsg("Enter a valid work email address.");
      return;
    }
    setIsSubmitting(true);
  };

  return (
    <main className="auth-shell flex items-center justify-center p-6">
      <section className="w-full max-w-md rounded-2xl bg-slate-900 p-8 shadow-xl border border-slate-800">
        <header className="flex items-center gap-3 mb-6">
          <img src="/brand-mark.svg" alt="Acme Cloud" width="32" height="32" />
          <div>
            <h1 className="text-xl font-bold text-white">Sign in to Acme Cloud</h1>
            <p className="text-sm text-slate-400">SSO and passkey-ready workspace access</p>
          </div>
        </header>

        {errorMsg && (
          <div role="alert" className="mb-4 rounded-lg bg-red-950 p-3 text-sm text-red-200">
            <span>{errorMsg}</span>
          </div>
        )}

        <form onSubmit={handleSubmit} className="flex flex-col gap-4">
          <label className="flex flex-col gap-1 text-sm text-slate-200">
            Work email
            <input
              ref={emailInputRef}
              type="email"
              value={email}
              placeholder="alex@acme.dev"
              onChange={(e) => setEmail(e.target.value)}
              className="rounded-lg bg-slate-800 px-3 py-2 text-white border border-slate-700"
            />
          </label>

          <label className="flex flex-col gap-1 text-sm text-slate-200">
            Password
            <input
              type="password"
              value={password}
              placeholder="Enter your password"
              onChange={(e) => setPassword(e.target.value)}
              className="rounded-lg bg-slate-800 px-3 py-2 text-white border border-slate-700"
            />
          </label>

          <div className="flex items-center justify-between text-sm text-slate-300">
            <label className="flex items-center gap-2">
              <input
                type="checkbox"
                checked={rememberMe}
                onChange={() => setRememberMe(!rememberMe)}
              />
              Keep me signed in for 30 days
            </label>
            <button type="button" onClick={() => setShowPassword(!showPassword)}>
              Toggle visibility
            </button>
          </div>

          <button
            type="submit"
            disabled={isSubmitting}
            className="w-full rounded-lg bg-blue-600 py-2.5 font-semibold text-white"
          >
            Sign in
          </button>
        </form>

        <div className="mt-6 flex gap-3">
          <button type="button" onClick={() => setErrorMsg("")} className="flex-1 rounded-lg bg-slate-800 py-2 text-sm text-slate-200">
            Continue with GitHub
          </button>
          <button type="button" onClick={() => setErrorMsg("")} className="flex-1 rounded-lg bg-slate-800 py-2 text-sm text-slate-200">
            Continue with Passkey
          </button>
        </div>

        <footer className="mt-6 text-center text-xs text-slate-400">
          <a href="/register">New to Acme Cloud? Create a workspace</a>
        </footer>
      </section>
    </main>
  );
}
