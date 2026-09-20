/**
 * One tag per conversation: what it is about — a dream, a game idea, work.
 *
 * Kept on this machine, next to the other small per-person things, rather than
 * in the store: it is a label for finding and grouping, not part of what was
 * said. The rail shows it and lets it be set; the map can gather conversations
 * that share one.
 */

const KEY = "conversation.tags";
const EVENT = "aigraph:tags";

/** Offered first when picking; anything else can be typed. */
export const SUGGESTED_TAGS = ["dream", "game idea", "story", "work", "project", "personal", "study", "health", "politics"];

export function tags(): Record<number, string> {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    return v && typeof v === "object" && !Array.isArray(v) ? (v as Record<number, string>) : {};
  } catch {
    return {};
  }
}

export function tagOf(sessionId: number | null | undefined): string {
  return sessionId == null ? "" : tags()[sessionId] ?? "";
}

/** Set it, or clear it with an empty string. Returns the tag as stored, so a
 *  caller can persist the same value the cache now holds. */
export function setTag(sessionId: number, tag: string): string {
  const all = tags();
  const clean = tag.replace(/\s+/g, " ").trim().toLowerCase().slice(0, 40);
  if (clean) all[sessionId] = clean;
  else delete all[sessionId];
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    // A full store loses the tag, nothing else.
  }
  window.dispatchEvent(new Event(EVENT));
  return clean;
}

/** Bring assigned tags — the live annotation's, the digest's — into the cache,
 *  so the list the rail's picker offers is the same list the tags on
 *  conversations come from. A tag the person set themselves is never
 *  overwritten. */
export function seedFrom(sessions: { id: number; tag: string }[]) {
  const all = tags();
  let changed = false;
  for (const s of sessions) {
    if (s.tag && !all[s.id]) {
      all[s.id] = s.tag;
      changed = true;
    }
  }
  if (!changed) return;
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    return;
  }
  window.dispatchEvent(new Event(EVENT));
}

/** Every tag in use, most used first, then the suggestions. */
export function knownTags(): string[] {
  const count = new Map<string, number>();
  for (const t of Object.values(tags())) count.set(t, (count.get(t) ?? 0) + 1);
  const used = [...count.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([t]) => t);
  return [...used, ...SUGGESTED_TAGS.filter((t) => !count.has(t))];
}

export function onTagsChanged(f: () => void): () => void {
  window.addEventListener(EVENT, f);
  return () => window.removeEventListener(EVENT, f);
}
