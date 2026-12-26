import React, { useState } from "react";
import { OpsProvider } from "./context/OpsContext";
import { Sidebar } from "./components/Sidebar";
import { Dashboard } from "./pages/Dashboard";
import { Deployments } from "./pages/Deployments";
import { Settings } from "./pages/Settings";

export default function App() {
  const [view, setView] = useState("dashboard");

  return (
    <OpsProvider>
      <div className="flex min-h-screen bg-slate-50 dark:bg-slate-950">
        <Sidebar />
        <div className="flex-1 flex flex-col">
          <nav className="flex items-center gap-2 px-6 py-3 border-b border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900">
            <button
              className="rounded-md bg-brand px-3 py-1 text-xs font-semibold text-white"
              onClick={() => setView("dashboard")}
            >
              Dashboard
            </button>
            <button
              className="rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-1 text-xs font-semibold"
              onClick={() => setView("deployments")}
            >
              Deployments
            </button>
            <button
              className="rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-1 text-xs font-semibold"
              onClick={() => setView("settings")}
            >
              Settings
            </button>
          </nav>
          {view === "dashboard" && <Dashboard />}
          {view === "deployments" && <Deployments />}
          {view === "settings" && <Settings />}
        </div>
      </div>
    </OpsProvider>
  );
}
