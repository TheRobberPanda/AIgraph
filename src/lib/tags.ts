/**
 * The categories a conversation is filed under: what it is about — a dream, a
 * game idea, work. One conversation may wear several.
 *
 * The first is the conversation's *primary* category: the colour its node
 * takes on the map and the group it is drawn inside. The rest are further
 * things it is filed under — listed, counted and filtered wherever categories
 * are, and offered by the rail's picker next time like any other.
 *
 * Kept on this machine, next to the other small per-person things, rather than
 * in the store: it is a label for finding and grouping, not part of what was
 * said. The store carries a copy so the assistant and the digest can read it,
 * but this is what the rail and the map read.
 */

const KEY = "conversation.tags";
const EVENT = "aigraph:tags";

/** How many categories one conversation may wear. Past a handful the map's
 *  colour stops meaning anything and the picker's list stops being a glance. */
export const MAX_CATEGORIES = 4;

/** Offered first when picking. These are the groups: the one-word conversation
 *  types the map sorts by. New ones can be added, but are discouraged — the
 *  set stays small so a glance at the map means something. */
export const SUGGESTED_TAGS = [
  "philosophy", "dream", "game", "story", "work",
  "project", "personal", "study", "health", "politics",
];

/** A tag is one word, lowercased. Anything multi-word collapses to its first
 *  word, so no stored tag ever spans whitespace. */
export function singleWord(tag: string): string {
  return tag.trim().toLowerCase().split(/\s+/)[0] ?? "";
}

/** The categories each conversation wears, by id, primary first.
 *
 *  A plain string is read as a list of one: that was the shape until a
 *  conversation could wear more than one category, and the older cache is
 *  still on disk on a machine that has not been written to since. */
export function tags(): Record<number, string[]> {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    if (!raw || typeof raw !== "object" || Array.isArray(raw)) return {};
    const out: Record<number, string[]> = {};
    for (const [id, v] of Object.entries(raw as Record<string, unknown>)) {
      const list = Array.isArray(v) ? v : [v];
      const clean: string[] = [];
      for (const x of list) {
        // One word, or it is not a category: an older label that spans
        // whitespace (a two-word annotation) is not offered again, and not
        // silently cut down to its first word either.
        const w = String(x ?? "").trim().toLowerCase();
        if (!w || w !== singleWord(w)) continue;
        if (!clean.includes(w)) clean.push(w);
        if (clean.length >= MAX_CATEGORIES) break;
      }
      const key = Number(id);
      if (clean.length && Number.isFinite(key)) out[key] = clean;
    }
    return out;
  } catch {
    return {};
  }
}

/** Every conversation's primary category, by id: the one the map colours a
 *  node by and gathers it with. */
export function tagMap(): Record<number, string> {
  const out: Record<number, string> = {};
  for (const [id, list] of Object.entries(tags())) out[Number(id)] = list[0] ?? "";
  return out;
}

/** A conversation's categories, primary first. */
export function tagListOf(sessionId: number | null | undefined): string[] {
  return sessionId == null ? [] : tags()[sessionId] ?? [];
}

/** Its primary category — the one the map and the rail's colour go by. Empty
 *  when the conversation wears none. */
export function tagOf(sessionId: number | null | undefined): string {
  return tagListOf(sessionId)[0] ?? "";
}

function write(all: Record<number, string[]>, id: number, list: string[]) {
  const clean: string[] = [];
  for (const t of list) {
    const w = singleWord(t).slice(0, 40);
    if (w && !clean.includes(w)) clean.push(w);
    if (clean.length >= MAX_CATEGORIES) break;
  }
  if (clean.length) all[id] = clean;
  else delete all[id];
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    // A full store loses the categories, nothing else.
  }
  window.dispatchEvent(new Event(EVENT));
}

/** Set the whole list, primary first. Returns it as stored. */
export function setTags(sessionId: number, list: string[]): string[] {
  const all = tags();
  write(all, sessionId, list);
  return all[sessionId] ?? [];
}

/** Wear this category, or take it off if it is already on — what a click in
 *  the picker does. Returns the list as stored. */
export function toggleTag(sessionId: number, tag: string): string[] {
  const current = tagListOf(sessionId);
  const w = singleWord(tag);
  const next = current.includes(w) ? current.filter((t) => t !== w) : [...current, w];
  return setTags(sessionId, next);
}

/** Set it, or clear it with an empty string — exactly one category, which is
 *  how the assistant and the digest file a conversation. Returns the primary
 *  as stored, so a caller can persist the same value the cache now holds. */
export function setTag(sessionId: number, tag: string): string {
  const clean = singleWord(tag).slice(0, 40);
  setTags(sessionId, clean ? [clean] : []);
  return clean;
}

/** Take a category off every conversation wearing it. Returns how many had it. */
export function forgetTagEverywhere(tag: string): number {
  const w = singleWord(tag);
  const all = tags();
  let n = 0;
  for (const [id, list] of Object.entries(all)) {
    if (!list.includes(w)) continue;
    write(all, Number(id), list.filter((t) => t !== w));
    n++;
  }
  return n;
}

/** Bring assigned categories — the live annotation's, the digest's — into the
 *  cache, so the list the rail's picker offers is the same list the categories
 *  on conversations come from. The store is the source of truth, so a category
 *  the AI gives a conversation later is mirrored here too — otherwise one
 *  settled after a conversation was first listed never reached the giveable
 *  list. What the cache already holds stays, and stays first: the primary the
 *  person chose does not move because a read filed something else alongside it. */
export function seedFrom(sessions: { id: number; tag: string }[]) {
  const all = tags();
  let changed = false;
  for (const s of sessions) {
    // The store keeps them in one field, comma-joined: see `set_session_tags`.
    // One word each, or it is not a category the app could have written.
    const stored = s.tag
      ? s.tag
          .split(",")
          .map((x) => x.trim().toLowerCase())
          .filter((x) => x && x === singleWord(x))
      : [];
    if (!stored.length) continue;
    const mine = all[s.id] ?? [];
    const next = [...mine, ...stored.filter((t) => !mine.includes(t))].slice(0, MAX_CATEGORIES);
    if (JSON.stringify(next) === JSON.stringify(mine)) continue;
    all[s.id] = next;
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

/** Every category in use, most used first, then the suggestions. Only
 *  single-word ones qualify — a stray multi-word label (an older one, like a
 *  two-word annotation) is never offered again. */
export function knownTags(): string[] {
  const count = new Map<string, number>();
  for (const list of Object.values(tags())) {
    for (const t of list) {
      if (!t || t !== singleWord(t)) continue;
      count.set(t, (count.get(t) ?? 0) + 1);
    }
  }
  const used = [...count.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).map(([t]) => t);
  return [...used, ...SUGGESTED_TAGS.filter((t) => !count.has(t))];
}

export function onTagsChanged(f: () => void): () => void {
  window.addEventListener(EVENT, f);
  return () => window.removeEventListener(EVENT, f);
}
