/** The last conversations opened, newest first, each with when it was opened. */

const KEY = "rail.recentlyRead";
const EVENT = "aigraph:recent";

/** How many are kept on disk. The rail shows fewer, per the setting. */
export const RECENT_KEEP = 50;

/** Shown when the setting says nothing: conversations remembered as recent. */
export const RECENT_LIMIT = 8;

export interface RecentEntry {
  id: number;
  /** ISO time it was last opened; empty on entries from the old list. */
  at: string;
}

export function recentlyRead(): RecentEntry[] {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    if (!Array.isArray(raw)) return [];
    const out: RecentEntry[] = [];
    for (const x of raw) {
      // The old shape was a bare list of ids, with no time kept.
      if (typeof x === "number") out.push({ id: x, at: "" });
      else if (x && typeof (x as RecentEntry).id === "number") {
        const e = x as { id: number; at?: unknown };
        out.push({ id: e.id, at: typeof e.at === "string" ? e.at : "" });
      }
    }
    return out;
  } catch {
    return [];
  }
}

/** Remember that a conversation was just opened, at the top of the list. */
export function markRead(id: number) {
  const at = new Date().toISOString();
  write([{ id, at }, ...recentlyRead().filter((x) => x.id !== id)].slice(0, RECENT_KEEP));
}

function write(list: RecentEntry[]) {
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
