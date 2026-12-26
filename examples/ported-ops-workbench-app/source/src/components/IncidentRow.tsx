import React, { useState } from "react";

export interface IncidentRowProps {
  id: string;
  title: string;
  severity: string;
  locked: boolean;
}

export function IncidentRow({ id, title, severity, locked }: IncidentRowProps) {
  const [selected, setSelected] = useState(false);
  const [acknowledged, setAcknowledged] = useState(false);

  return (
    <div className="flex items-center justify-between gap-4 rounded-lg border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-4">
      <div className="flex items-center gap-3">
        <input
          type="checkbox"
          checked={selected}
          onChange={() => setSelected(!selected)}
        />
        <div className="flex flex-col gap-1">
          <span className="text-sm font-semibold text-slate-900 dark:text-slate-100">
            {id}: {title}
          </span>
          <span className="text-xs font-medium text-danger">
            Severity: {severity}
          </span>
        </div>
      </div>
      <div className="flex items-center gap-2">
        <button
          className="rounded-md bg-brand px-3 py-1 text-xs font-semibold text-white hover:bg-blue-700 disabled:opacity-50"
          onClick={() => setAcknowledged(true)}
        >
          Acknowledge
        </button>
        <button
          className="rounded-md bg-slate-200 dark:bg-slate-800 px-3 py-1 text-xs font-semibold text-slate-700 dark:text-slate-300 disabled:opacity-50"
          disabled
          onClick={() => setAcknowledged(false)}
        >
          Escalate (Locked)
        </button>
      </div>
    </div>
  );
}
