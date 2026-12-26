import { useState } from "react";

export default function RegisterPage() {
  const [workspace, setWorkspace] = useState("");
  const [email, setEmail] = useState("");
  const [acceptedTerms, setAcceptedTerms] = useState(false);

  return (
    <main className="auth-shell flex items-center justify-center p-6">
      <section className="w-full max-w-md rounded-2xl bg-slate-900 p-8 border border-slate-800">
        <h1 className="text-xl font-bold text-white">Create your workspace</h1>
        <form className="mt-4 flex flex-col gap-4">
          <input
            type="text"
            value={workspace}
            placeholder="Workspace name"
            onChange={(e) => setWorkspace(e.target.value)}
          />
          <input
            type="email"
            value={email}
            placeholder="owner@company.dev"
            onChange={(e) => setEmail(e.target.value)}
          />
          <label className="flex items-center gap-2 text-sm text-slate-300">
            <input
              type="checkbox"
              checked={acceptedTerms}
              onChange={() => setAcceptedTerms(!acceptedTerms)}
            />
            I accept the security policy
          </label>
          <button type="submit" className="rounded-lg bg-blue-600 py-2 text-white">
            Create account
          </button>
        </form>
      </section>
    </main>
  );
}
