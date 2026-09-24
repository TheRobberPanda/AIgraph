/**
 * The category a conversation is filed under: one word saying what the
 * conversation *is* — a project, a story, a piece of politics.
 *
 * One per conversation. The category names a kind, not a subject, so it stays
 * small enough to sort the rail and colour the map by. A category is given by
 * the person: the picker offers the defaults and whatever is already in use,
 * and the app's own guesses may only ever choose from those — never coin a new
 * one.
 *
 * Kept on this machine, next to the other small per-person things, rather than
 * in the store: it is a label for finding and grouping, not part of what was
 * said. The store carries a copy so the assistant and the digest can read it,
 * but this is what the rail and the map read.
 */

const KEY = "conversation.category";
/** The old key, from when a conversation could wear several categories. */
const LEGACY_KEY = "conversation.tags";
const EVENT = "aigraph:categories";

/** Offered first when picking, and the only categories the app itself may use.
 *  These are the kinds of conversation the map sorts by. New ones can be added
 *  by hand, but are discouraged — the set stays small so a glance at the map
 *  means something. Kept in step with `DEFAULT_CATEGORIES` in the store. */
export const DEFAULT_CATEGORIES = [
  "project", "politics", "story", "personal", "work",
  "study", "philosophy", "dream", "game", "health",
];

/** A category is one word, lowercased. Anything multi-word collapses to its
 *  first word, so no stored category ever spans whitespace. */
export function singleWord(category: string): string {
  return category.trim().toLowerCase().split(/\s+/)[0] ?? "";
}

/** The category each conversation is filed under, by id. */
export function categories(): Record<number, string> {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (raw && typeof raw === "object" && !Array.isArray(raw)) {
      const out: Record<number, string> = {};
      for (const [id, v] of Object.entries(raw as Record<string, unknown>)) {
        const w = singleWord(String(v ?? ""));
        if (!w || w !== String(v ?? "").trim().toLowerCase()) continue;
        const key = Number(id);
        if (Number.isFinite(key)) out[key] = w;
      }
      return out;
    }
  } catch {
    // Fall through to the legacy shape.
  }
  return legacyCategories();
}

/** The old cache from when a conversation wore several categories: keep each
 *  conversation's first, and stop reading the old key. */
function legacyCategories(): Record<number, string> {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(LEGACY_KEY) ?? "{}");
    if (!raw || typeof raw !== "object" || Array.isArray(raw)) return {};
    const out: Record<number, string> = {};
    for (const [id, v] of Object.entries(raw as Record<string, unknown>)) {
      const list = Array.isArray(v) ? v : [v];
      const key = Number(id);
      if (!Number.isFinite(key)) continue;
      for (const x of list) {
        const w = singleWord(String(x ?? ""));
        if (w && w === String(x ?? "").trim().toLowerCase()) {
          out[key] = w;
          break;
        }
      }
    }
    return out;
  } catch {
    return {};
  }
}

/** A conversation's category, or the empty string when it wears none. */
export function categoryOf(sessionId: number | null | undefined): string {
  return sessionId == null ? "" : categories()[sessionId] ?? "";
}

function write(all: Record<number, string>, id: number, category: string) {
  const w = singleWord(category).slice(0, 40);
  if (w) all[id] = w;
  else delete all[id];
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    // A full store loses the categories, nothing else.
  }
  window.dispatchEvent(new Event(EVENT));
}

/** Set a conversation's category, or clear it with an empty string. Returns it
 *  as stored. */
export function setCategory(sessionId: number, category: string): string {
  const all = categories();
  write(all, sessionId, category);
  return all[sessionId] ?? "";
}

/** Wear this category, or take it off if it is already on — what a click in
 *  the picker does. Returns it as stored. */
export function toggleCategory(sessionId: number, category: string): string {
  const current = categoryOf(sessionId);
  const w = singleWord(category);
  return setCategory(sessionId, current === w ? "" : w);
}

/** Take a category off every conversation wearing it. Returns how many had it. */
export function forgetCategoryEverywhere(category: string): number {
  const w = singleWord(category);
  const all = categories();
  let n = 0;
  for (const [id, current] of Object.entries(all)) {
    if (current !== w) continue;
    write(all, Number(id), "");
    n++;
  }
  return n;
}

/** Bring assigned categories — the live annotation's, the digest's — into the
 *  cache, so the list the rail's picker offers is the same list the categories
 *  on conversations come from. The store is the source of truth, so a category
 *  the AI gives a conversation later is mirrored here too. What the cache
 *  already holds stays: the person's own pick does not move because a read
 *  filed something else. */
export function seedFrom(sessions: { id: number; category: string }[]) {
  const all = categories();
  let changed = false;
  for (const s of sessions) {
    const stored = singleWord(s.category);
    if (!stored || all[s.id]) continue;
    all[s.id] = stored;
    changed = true;
  }
  if (!changed) return;
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    return;
  }
  window.dispatchEvent(new Event(EVENT));
}

/** Every category in use, most used first, then the defaults. Only single-word
 *  ones qualify. */
export function knownCategories(): string[] {
  const count = new Map<string, number>();
  for (const c of Object.values(categories())) {
    if (!c || c !== singleWord(c)) continue;
    count.set(c, (count.get(c) ?? 0) + 1);
  }
  const used = [...count.entries()]
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .map(([c]) => c);
  return [...used, ...DEFAULT_CATEGORIES.filter((c) => !count.has(c))];
}

export function onCategoriesChanged(f: () => void): () => void {
  window.addEventListener(EVENT, f);
  return () => window.removeEventListener(EVENT, f);
}
