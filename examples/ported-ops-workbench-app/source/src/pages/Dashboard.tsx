import React, { useCallback, useContext, useEffect, useMemo, useState } from "react";
import { OpsContext } from "../context/OpsContext";

export function Dashboard() {
  const ops = useContext(OpsContext);
  const [searchQuery, setSearchQuery] = useState("");
  const [severityFilter, setSeverityFilter] = useState("all");
  const [onlyUnacked, setOnlyUnacked] = useState(true);
  const [activeTags, setActiveTags] = useState(["edge", "db"]);

  const summaryLabel = useMemo(() => {
    return `${ops.region} (${severityFilter})`;
  }, [ops.region, severityFilter]);

  const handleResetFilters = useCallback(() => {
    setSearchQuery("");
    setSeverityFilter("all");
    setOnlyUnacked(false);
  }, []);

  useEffect(() => {
    console.log("connect incident stream");
    return () => {
      console.log("disconnect incident stream");
    };
  }, []);

  useEffect(() => {
    console.log("sync incidents", ops.region, severityFilter);
  }, [ops.region, severityFilter]);

  useEffect(() => {
    console.log("sync tag subscriptions", activeTags);
  }, [activeTags.join(",")]);

  return (
    <main className="flex flex-col gap-6 p-6 bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100">
      <header className="flex items-center justify-between gap-4">
        <div className="flex flex-col gap-1">
          <h1 className="text-2xl font-bold text-slate-900 dark:text-white">
            Incident Command Dashboard
          </h1>
          <p className="text-sm text-slate-600 dark:text-slate-400">
            Active scope: {summaryLabel}
          </p>
        </div>
        <button
          className="rounded-lg bg-brand px-4 py-2 text-sm font-semibold text-white hover:bg-blue-700"
          onClick={handleResetFilters}
        >
          Reset Filters
        </button>
      </header>

      <section className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
        <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-md">
          <span className="text-xs font-semibold uppercase text-slate-500">Open SEV-1</span>
          <strong className="text-2xl font-bold text-danger">2</strong>
        </div>
        <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-md">
          <span className="text-xs font-semibold uppercase text-slate-500">MTTR (24h)</span>
          <strong className="text-2xl font-bold text-slate-900 dark:text-white">14m</strong>
        </div>
        <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-md">
          <span className="text-xs font-semibold uppercase text-slate-500">Error Budget</span>
          <strong className="text-2xl font-bold text-accent">99.94%</strong>
        </div>
        <div className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 shadow-md">
          <span className="text-xs font-semibold uppercase text-slate-500">Active Responders</span>
          <strong className="text-2xl font-bold text-slate-900 dark:text-white">7</strong>
        </div>
      </section>

      <section className="flex flex-wrap items-center gap-3 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
        <input
          type="text"
          value={searchQuery}
          placeholder="Filter by service, incident ID, or owner..."
          className="flex-1 rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-2 text-sm bg-white dark:bg-slate-950"
          onChange={(e) => setSearchQuery(e.target.value)}
        />
        <button
          className="rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-2 text-xs font-semibold"
          onClick={() => setSeverityFilter("sev1")}
        >
          SEV-1 Only
        </button>
        <button
          className="rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-2 text-xs font-semibold"
          onClick={() => setSeverityFilter("all")}
        >
          All Severities
        </button>
        <label className="flex items-center gap-2 text-xs font-medium">
          <input
            type="checkbox"
            checked={onlyUnacked}
            onChange={() => setOnlyUnacked(!onlyUnacked)}
          />
          <span>Unacknowledged only</span>
        </label>
      </section>

      <section className="flex flex-col gap-3 overflow-y-auto max-h-96 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
        <h2 className="text-base font-semibold text-slate-900 dark:text-white">
          Live Incident Queue
        </h2>
        <div className="flex items-center justify-between rounded-lg bg-slate-100 dark:bg-slate-800 p-3">
          <span className="text-sm font-medium">INC-4092 — Primary DB connection saturation</span>
          <button
            className="rounded-md bg-brand px-3 py-1 text-xs font-semibold text-white"
            onClick={() => setActiveTags(["edge", "db", "urgent"])}
          >
            Tag Urgent
          </button>
        </div>
        <div className="flex items-center justify-between rounded-lg bg-slate-100 dark:bg-slate-800 p-3">
          <span className="text-sm font-medium">INC-4088 — Edge TLS handshake spike (ap-southeast-1)</span>
          <button
            className="rounded-md bg-slate-300 dark:bg-slate-700 px-3 py-1 text-xs font-semibold disabled:opacity-50"
            disabled
          >
            Auto-Mitigated
          </button>
        </div>
      </section>
    </main>
  );
}
