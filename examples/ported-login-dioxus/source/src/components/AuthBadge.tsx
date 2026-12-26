interface AuthBadgeProps {
  label: string;
  verified: boolean;
}

export function AuthBadge({ label, verified }: AuthBadgeProps) {
  return (
    <span className="inline-flex items-center gap-1 rounded-full bg-emerald-950 px-3 py-1 text-xs text-emerald-300">
      <strong>{label}</strong>
      {verified && <em>TLS 1.3 Verified</em>}
    </span>
  );
}
