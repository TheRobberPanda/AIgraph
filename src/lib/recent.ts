/** The last few conversations picked back up in the chat, newest arrival first. */

const KEY = "rail.recentlyRead";
const EVENT = "aigraph:recent";

/** How many conversations the recent list holds. */
export const RECENT_LIMIT = 5;

export function recentlyRead(): number[] {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "number") : [];
  } catch {
    return [];
  }
}

export function markRead(id: number) {
  // A track: one already there keeps its place; a new one enters at the top
  // and pushes the oldest off the end.
  const now = recentlyRead();
  if (now.includes(id)) return;
  const list = [id, ...now].slice(0, RECENT_LIMIT);
  try {
    localStorage.setItem(KEY, JSON.stringify(list));
  } catch {
    // Only a convenience.
  }
  window.dispatchEvent(new Event(EVENT));
}

export function onRecentChanged(f: () => void): () => void {
  window.addEventListener(EVENT, f);
  return () => window.removeEventListener(EVENT, f);
}
