export interface IncidentRecord {
  id: string;
  service: string;
  severity: "sev1" | "sev2" | "sev3";
  title: string;
  region: string;
  acknowledged: boolean;
}

export interface DeploymentRecord {
  releaseId: string;
  service: string;
  environment: "production" | "staging" | "canary";
  status: "healthy" | "rolling" | "rolled_back";
  commitSha: string;
}

export async function fetchIncidents(region: string, severity: string): Promise<IncidentRecord[]> {
  const params = new URLSearchParams({ region, severity });
  const response = await fetch(`/api/v1/incidents?${params.toString()}`);
  if (!response.ok) {
    throw new Error(`Incident API failed with status ${response.status}`);
  }
  return (await response.json()) as IncidentRecord[];
}

export async function triggerRollback(releaseId: string): Promise<{ ok: boolean }> {
  const response = await fetch(`/api/v1/deployments/${encodeURIComponent(releaseId)}/rollback`, {
    method: "POST",
  });
  return { ok: response.ok };
}
