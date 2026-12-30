const HHMM = /^([01]\d|2[0-3]):([0-5]\d)(?::[0-5]\d)?$/;

/**
 * Resolve a local `HH:MM` (optional seconds from `<input type="time">`) into
 * an RFC3339 UTC instant. If that clock time has already passed today (or is
 * the current minute), the next occurrence is tomorrow.
 */
export function resolveStartAfterIso(hhmm: string, now: Date = new Date()): string | null {
  const match = HHMM.exec(hhmm.trim());
  if (!match) return null;
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  const next = new Date(now.getTime());
  next.setSeconds(0, 0);
  next.setHours(hours, minutes, 0, 0);
  if (next.getTime() <= now.getTime()) {
    next.setDate(next.getDate() + 1);
  }
  return next.toISOString();
}

/** Local date+time label for a stored start-after instant. */
export function formatStartAfterLabel(iso: string): string {
  const when = new Date(iso);
  if (Number.isNaN(when.getTime())) return iso;
  return when.toLocaleString([], {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

/** True when `start_after` is set and still in the future. */
export function isStartAfterPending(
  startAfter: string | null | undefined,
  now: Date = new Date(),
): boolean {
  if (!startAfter) return false;
  const when = new Date(startAfter);
  if (Number.isNaN(when.getTime())) return false;
  return when.getTime() > now.getTime();
}
