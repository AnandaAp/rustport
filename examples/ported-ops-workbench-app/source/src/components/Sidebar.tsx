import React, { useContext, useState } from "react";
import { OpsContext } from "../context/OpsContext";

export function Sidebar() {
  const ops = useContext(OpsContext);
  const [activeNav, setActiveNav] = useState("dashboard");

  return (
    <aside className="hidden md:flex flex-col w-64 bg-surface text-slate-100 dark:bg-slate-950 p-4 gap-4 border-r border-slate-800">
      <div className="flex items-center gap-3 pb-3 border-b border-slate-800">
        <img src="/brand-mark.svg" alt="Ops Workbench" width="24" height="24" />
        <h2 className="text-base font-bold text-white">Ops Workbench</h2>
      </div>
      <nav className="flex flex-col gap-2">
        <button
          className="rounded-lg px-3 py-2 text-left text-sm font-medium bg-brand text-white hover:bg-blue-700"
          onClick={() => setActiveNav("dashboard")}
        >
          Incident Dashboard
        </button>
        <button
          className="rounded-lg px-3 py-2 text-left text-sm font-medium text-slate-300 hover:bg-slate-800"
          onClick={() => setActiveNav("deployments")}
        >
          Deployment Queue
        </button>
        <button
          className="rounded-lg px-3 py-2 text-left text-sm font-medium text-slate-300 hover:bg-slate-800"
          onClick={() => setActiveNav("settings")}
        >
          Alert Settings
        </button>
      </nav>
      <div className="mt-auto rounded-lg bg-slate-800 p-3 text-xs text-slate-300">
        <p className="font-semibold text-white">Active Cluster</p>
        <p className="text-accent">{ops.region} — Healthy</p>
        <p className="text-slate-400">Section: {activeNav}</p>
      </div>
    </aside>
  );
}
