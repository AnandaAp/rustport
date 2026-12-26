import React, { createContext, useState } from "react";

export interface OpsWorkspaceState {
  region: string;
  darkMode: boolean;
  setRegion: (region: string) => void;
  toggleDarkMode: () => void;
}

export const OpsContext = createContext<OpsWorkspaceState>({
  region: "ap-southeast-1",
  darkMode: false,
  setRegion: () => {},
  toggleDarkMode: () => {},
});

export function OpsProvider({ children }: { children: React.ReactNode }) {
  const [region, setRegion] = useState("ap-southeast-1");
  const [darkMode, setDarkMode] = useState(false);

  return (
    <section className="min-h-screen bg-slate-50 text-slate-900 dark:bg-slate-950 dark:text-slate-100">
      <div className="flex items-center justify-between px-4 py-2 border-b border-slate-200 dark:border-slate-800">
        <span className="text-xs font-semibold uppercase text-slate-500">Region: {region}</span>
        <button
          className="rounded-md bg-brand px-3 py-1 text-xs font-semibold text-white"
          onClick={() => setDarkMode(!darkMode)}
        >
          Toggle Theme
        </button>
      </div>
      {children}
    </section>
  );
}
