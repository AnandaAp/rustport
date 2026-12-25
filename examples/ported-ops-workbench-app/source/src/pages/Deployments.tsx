import React, { useCallback, useEffect, useMemo, useState } from "react";

export function Deployments() {
  const [envFilter, setEnvFilter] = useState("production");
  const [dryRun, setDryRun] = useState(true);
  const [rollbackActive, setRollbackActive] = useState(false);

  const envHeading = useMemo(() => {
    return `Environment: ${envFilter}`;
  }, [envFilter]);

  const handleRollback = useCallback(() => {
    setRollbackActive(true);
  }, []);

  useEffect(() => {
    console.log("poll deployments for", envFilter);
  }, [envFilter]);

  return (
    <main className="flex flex-col gap-6 p-6 bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100">
      <header className="flex items-center justify-between gap-4">
        <div className="flex flex-col gap-1">
          <h1 className="text-2xl font-bold text-slate-900 dark:text-white">
            Deployment Pipeline
          </h1>
          <p className="text-sm text-slate-600 dark:text-slate-400">
            {envHeading}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <button
            className="rounded-lg bg-brand px-4 py-2 text-sm font-semibold text-white hover:bg-blue-700"
            onClick={() => setEnvFilter("production")}
          >
            Production
          </button>
          <button
            className="rounded-lg bg-slate-200 dark:bg-slate-800 px-4 py-2 text-sm font-semibold"
            onClick={() => setEnvFilter("staging")}
          >
            Staging
          </button>
          <button
            className="rounded-lg bg-slate-200 dark:bg-slate-800 px-4 py-2 text-sm font-semibold"
            onClick={() => setEnvFilter("canary")}
          >
            Canary
          </button>
        </div>
      </header>

      <section className="flex items-center justify-between rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
        <label className="flex items-center gap-2 text-sm font-medium">
          <input
            type="checkbox"
            checked={dryRun}
            onChange={() => setDryRun(!dryRun)}
          />
          <span>Run pre-flight canary verification (dry-run)</span>
        </label>
        <div className="flex items-center gap-2">
          <button
            className="rounded-md bg-danger px-3 py-2 text-xs font-semibold text-white disabled:opacity-50"
            onClick={handleRollback}
          >
            Trigger Emergency Rollback
          </button>
          <button
            className="rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-2 text-xs font-semibold disabled:opacity-50"
            disabled
          >
            Freeze Window Active
          </button>
        </div>
      </section>

      <section className="flex flex-col gap-3 overflow-y-auto max-h-80 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
        <h2 className="text-base font-semibold">Recent Releases</h2>
        <div className="flex items-center justify-between rounded-lg bg-slate-100 dark:bg-slate-800 p-3">
          <span className="text-sm font-medium">rel-2026.12.25-01 — api-gateway (healthy)</span>
          <span className="text-xs font-semibold text-accent">100% traffic</span>
        </div>
        <div className="flex items-center justify-between rounded-lg bg-slate-100 dark:bg-slate-800 p-3">
          <span className="text-sm font-medium">rel-2026.12.25-02 — billing-worker (rolling)</span>
          <span className="text-xs font-semibold text-brand">25% canary</span>
        </div>
      </section>

      {rollbackActive && (
        <aside className="rounded-xl border border-red-300 bg-red-50 dark:bg-red-950 p-4 text-sm text-danger">
          Rollback queued for {envFilter}. Monitoring replica drain status.
        </aside>
      )}
    </main>
  );
}
