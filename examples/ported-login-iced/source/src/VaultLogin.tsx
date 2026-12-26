import { useState } from "react";

export default function VaultLogin() {
  const [account, setAccount] = useState("");
  const [masterKey, setMasterKey] = useState("");
  const [autoLock, setAutoLock] = useState(true);

  return (
    <main className="min-h-screen bg-slate-950 p-6 flex items-center justify-center">
      <section className="w-full max-w-md rounded-2xl bg-slate-900 p-8 border border-slate-800">
        <h1 className="text-2xl font-bold text-white">Unlock KeyVault</h1>
        <p className="text-sm text-slate-400">Local encrypted credential store</p>
        <form className="mt-6 flex flex-col gap-4">
          <label className="text-sm text-slate-300">
            Account ID
            <input
              type="email"
              value={account}
              placeholder="ananda@vault.local"
              onChange={(e) => setAccount(e.target.value)}
              className="w-full rounded-lg bg-slate-800 px-3 py-2 text-white"
            />
          </label>
          <label className="text-sm text-slate-300">
            Master Passphrase
            <input
              type="password"
              value={masterKey}
              placeholder="Master passphrase"
              onChange={(e) => setMasterKey(e.target.value)}
              className="w-full rounded-lg bg-slate-800 px-3 py-2 text-white"
            />
          </label>
          <label className="flex items-center gap-2 text-sm text-slate-300">
            <input
              type="checkbox"
              checked={autoLock}
              onChange={() => setAutoLock(!autoLock)}
            />
            Auto-lock vault after 5 minutes idle
          </label>
          <div className="grid grid-cols-2 gap-3">
            <button type="submit" className="rounded-lg bg-indigo-500 py-2 font-semibold text-white">
              Unlock Vault
            </button>
            <button type="button" className="rounded-lg bg-slate-800 py-2 text-slate-200">
              Touch ID / Biometric
            </button>
          </div>
        </form>
      </section>
    </main>
  );
}
