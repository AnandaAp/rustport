import React, { useState } from "react";

export function Settings() {
  const [webhookUrl, setWebhookUrl] = useState("https://hooks.ops.internal/incidents");
  const [slackChannel, setSlackChannel] = useState("#sre-alerts");
  const [pagerEscalation, setPagerEscalation] = useState(true);
  const [savedNotice, setSavedNotice] = useState(false);

  return (
    <main className="flex flex-col gap-6 p-6 bg-slate-50 dark:bg-slate-950 text-slate-900 dark:text-slate-100">
      <header className="flex flex-col gap-1">
        <h1 className="text-2xl font-bold text-slate-900 dark:text-white">
          Alert Routing &amp; Escalation Settings
        </h1>
        <p className="text-sm text-slate-600 dark:text-slate-400">
          Configure outbound incident webhooks, chat channels, and on-call paging.
        </p>
      </header>

      <section className="flex flex-col gap-4 rounded-xl border border-slate-200 dark:border-slate-800 bg-white dark:bg-slate-900 p-6">
        <div className="flex flex-col gap-2">
          <label className="text-xs font-semibold uppercase text-slate-500">
            Webhook Endpoint
          </label>
          <input
            type="text"
            value={webhookUrl}
            className="rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-2 text-sm bg-white dark:bg-slate-950"
            onChange={(e) => setWebhookUrl(e.target.value)}
          />
        </div>

        <div className="flex flex-col gap-2">
          <label className="text-xs font-semibold uppercase text-slate-500">
            Primary Slack Channel
          </label>
          <input
            type="text"
            value={slackChannel}
            className="rounded-lg border border-slate-300 dark:border-slate-700 px-3 py-2 text-sm bg-white dark:bg-slate-950"
            onChange={(e) => setSlackChannel(e.target.value)}
          />
        </div>

        <label className="flex items-center gap-2 text-sm font-medium">
          <input
            type="checkbox"
            checked={pagerEscalation}
            onChange={() => setPagerEscalation(!pagerEscalation)}
          />
          <span>Auto-page secondary on-call after 10 minutes unacknowledged</span>
        </label>

        <div className="flex items-center gap-3 pt-2">
          <button
            className="rounded-lg bg-brand px-4 py-2 text-sm font-semibold text-white hover:bg-blue-700"
            onClick={() => setSavedNotice(true)}
          >
            Save Configuration
          </button>
          <button
            className="rounded-lg bg-slate-200 dark:bg-slate-800 px-4 py-2 text-sm font-semibold"
            onClick={() => setSavedNotice(false)}
          >
            Reset
          </button>
        </div>

        {savedNotice && (
          <p className="text-xs font-semibold text-accent">
            Alert routing configuration saved.
          </p>
        )}
      </section>
    </main>
  );
}
