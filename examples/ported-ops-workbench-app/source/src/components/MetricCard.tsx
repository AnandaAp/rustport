import React from "react";

export interface MetricCardProps {
  label: string;
  value: string;
  delta: string;
}

export function MetricCard({ label, value, delta }: MetricCardProps) {
  return (
    <article className="rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 shadow-md backdrop-blur-sm flex flex-col gap-2">
      <span className="text-xs font-semibold uppercase text-slate-500 dark:text-slate-400">
        {label}
      </span>
      <strong className="text-2xl font-bold text-slate-900 dark:text-white">
        {value}
      </strong>
      <span className="text-xs font-medium text-accent">
        {delta}
      </span>
    </article>
  );
}
