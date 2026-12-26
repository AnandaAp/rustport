export function SessionBanner() {
  return (
    <aside className="rounded-lg bg-amber-950 p-3 text-xs text-amber-200">
      <strong>Security Notice:</strong> 2 failed attempts remaining before cooldown.
    </aside>
  );
}
