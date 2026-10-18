/** Dates, formatted the same way everywhere. */

/** "Friday, 21 August" — a day you might actually place. */
export function longDate(iso: string): string {
  return new Date(iso).toLocaleDateString(undefined, {
    weekday: "long",
    day: "numeric",
    month: "long",
  });
}

/** "21 August 2026" — for places where the weekday is noise. */
export function plainDate(iso: string): string {
  return new Date(iso).toLocaleDateString(undefined, {
    day: "numeric",
    month: "long",
    year: "numeric",
  });
}

/** "14:30" — the time of day, for placing something within a day. */
export function timeOnly(iso: string): string {
  return new Date(iso).toLocaleTimeString(undefined, {
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function dateTime(iso: string): string {
  return new Date(iso).toLocaleString(undefined, {
    day: "numeric",
    month: "long",
    hour: "2-digit",
    minute: "2-digit",
  });
}

/** "just now", "12m ago", "3d ago" — how long ago something was, briefly. */
export function whenAgo(iso: string): string {
  if (!iso) return "";
  const then = new Date(iso).getTime();
  if (!Number.isFinite(then)) return "";
  const seconds = Math.max(0, Math.round((Date.now() - then) / 1000));
  if (seconds < 60) return "just now";
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes}m ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours}h ago`;
  const days = Math.round(hours / 24);
  if (days < 7) return `${days}d ago`;
  return new Date(iso).toLocaleDateString(undefined, { day: "numeric", month: "short" });
}


/**
 * A model id fit to be read.
 *
 * `llama-server` reports the path it was given, so the id is an absolute
 * filename — fine as an identifier, unreadable in a button. The last part is
 * the part that distinguishes one model from another; a provider that reports
 * a proper name is left alone.
 */
export function modelName(id: string): string {
  if (!id.includes("/") && !id.includes("\\")) return id;
  const last = id.split(/[\\/]/).pop() ?? id;
  return last.replace(/\.gguf$/i, "");
}

/** A name for a conversation nobody named: its first few words. */
export function autoName(text: string, words = 6): string {
  const all = text.replace(/\s+/g, " ").trim().split(" ").filter(Boolean);
  const head = all.slice(0, words).join(" ").replace(/[,;:.!?-]+$/, "");
  return all.length > words ? `${head}…` : head;
}
