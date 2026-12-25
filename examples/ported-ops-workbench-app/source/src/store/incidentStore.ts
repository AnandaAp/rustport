import type { IncidentRecord } from "../api/opsClient";

export interface IncidentFilters {
  query: string;
  severity: string;
  onlyUnacked: boolean;
}

export function filterIncidents(
  records: IncidentRecord[],
  filters: IncidentFilters
): IncidentRecord[] {
  const needle = filters.query.trim().toLowerCase();
  return records.filter((item) => {
    if (filters.severity !== "all" && item.severity !== filters.severity) {
      return false;
    }
    if (filters.onlyUnacked && item.acknowledged) {
      return false;
    }
    if (needle.length > 0) {
      return (
        item.title.toLowerCase().includes(needle) ||
        item.service.toLowerCase().includes(needle) ||
        item.id.toLowerCase().includes(needle)
      );
    }
    return true;
  });
}
