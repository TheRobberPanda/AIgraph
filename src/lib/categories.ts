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
 *  Each names what the person is doing in the conversation, never its subject,
 *  and sits under one of six kinds the model is shown but the person is not.
 *  New ones can be added by hand, but are discouraged — the set stays small so
 *  a glance at the map means something. Kept in step with `DEFAULT_CATEGORIES`
 *  in the store. */
export const DEFAULT_CATEGORIES = [
  "project", "work", "study", "philosophy", "opinion", "story", "dream", "personal",
];

/** Former defaults that named a subject, and where the store moved the app's
 *  own guesses of them. */
const RETIRED: Record<string, string> = { health: "personal", politics: "opinion", game: "project" };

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

/**
 * Rename a category: every conversation wearing it wears the new word instead.
 * Returns the ids changed. Unlike categorising, a rename is the person's own
 * request, so the new word does not have to be one already in use.
 */
export function renameCategoryEverywhere(from: string, to: string): number[] {
  const f = singleWord(from);
  const t = singleWord(to).slice(0, 40);
  if (!f || !t || f === t) return [];
  const all = categories();
  const changed: number[] = [];
  for (const [id, current] of Object.entries(all)) {
    if (current !== f) continue;
    const key = Number(id);
    all[key] = t;
    changed.push(key);
  }
  if (!changed.length) return [];
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    // A full store loses the categories, nothing else.
  }
  window.dispatchEvent(new Event(EVENT));
  return changed;
}

/** Drop one conversation's category — its conversation is gone. The store is
 *  the source of truth, so one that comes back from the bin is re-seeded by
 *  `seedFrom`. Says nothing when there was none. */
export function forgetCategory(sessionId: number) {
  const all = categories();
  if (!(sessionId in all)) return;
  delete all[sessionId];
  persist(all);
}

/** Drop categories whose conversation no longer exists. The cache can hold an
 *  id from a conversation deleted before the delete-time prune reached it. Live
 *  ids come from the store; a binned conversation is not live, and gets its
 *  category re-seeded if it comes back. */
export function pruneCategories(liveIds: Set<number>) {
  const all = categories();
  let changed = false;
  for (const id of Object.keys(all)) {
    if (liveIds.has(Number(id))) continue;
    delete all[Number(id)];
    changed = true;
  }
  if (changed) persist(all);
}

/** Write the whole cache and tell everyone it moved. A full store loses the
 *  categories, nothing else. */
function persist(all: Record<number, string>) {
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    return;
  }
  window.dispatchEvent(new Event(EVENT));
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
    // A retired default the store has since moved follows it; one the person
    // chose by hand the store kept, and so does this.
    const moved = RETIRED[all[s.id] ?? ""] === stored;
    if (!stored || (all[s.id] && !moved)) continue;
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

/** What the store says beyond who wears what: the defaults the person hid and
 *  the categories they added, worn or not. Mirrored here so the picker can
 *  list without asking the store first. */
const CATALOG_KEY = "conversation.category.catalog";
type Catalog = { hidden: string[]; custom: string[] };

function catalog(): Catalog {
  try {
    const raw = JSON.parse(localStorage.getItem(CATALOG_KEY) ?? "null") as Partial<Catalog> | null;
    return {
      hidden: Array.isArray(raw?.hidden) ? raw.hidden.map(String) : [],
      custom: Array.isArray(raw?.custom) ? raw.custom.map(String) : [],
    };
  } catch {
    return { hidden: [], custom: [] };
  }
}

/** Mirror the store's hidden defaults and added categories. */
export function syncCatalog(next: Catalog) {
  const was = JSON.stringify(catalog());
  const now = JSON.stringify({ hidden: [...next.hidden].sort(), custom: [...next.custom].sort() });
  if (was === now) return;
  try {
    localStorage.setItem(CATALOG_KEY, now);
  } catch {
    return;
  }
  window.dispatchEvent(new Event(EVENT));
}

/** Defaults the person hid: not offered anywhere. */
export function hiddenCategories(): string[] {
  return catalog().hidden;
}

/** Every category in use, most used first, then the defaults not hidden, then
 *  the ones the person added that nothing wears yet. Only single-word ones
 *  qualify. */
export function knownCategories(): string[] {
  const { hidden, custom } = catalog();
  const count = new Map<string, number>();
  for (const c of Object.values(categories())) {
    if (!c || c !== singleWord(c)) continue;
    count.set(c, (count.get(c) ?? 0) + 1);
  }
  const used = [...count.entries()]
    .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
    .map(([c]) => c);
  const defaults = DEFAULT_CATEGORIES.filter((c) => !count.has(c) && !hidden.includes(c));
  const added = custom.filter((c) => !count.has(c) && !DEFAULT_CATEGORIES.includes(c));
  return [...used, ...defaults, ...added];
}

const OPEN_EVENT = "aigraph:open-categories";

/** Open the categories table in Settings — with the add row ready, for a new
 *  one. */
export function openCategoryManager(adding: boolean) {
  pendingOpen = { adding };
  window.dispatchEvent(new CustomEvent(OPEN_EVENT, { detail: { adding } }));
}

/** The request Settings has not seen yet: it mounts only after the app has
 *  switched to it, so it picks this up then. */
let pendingOpen: { adding: boolean } | null = null;

export function takeCategoryManagerRequest(): { adding: boolean } | null {
  const p = pendingOpen;
  pendingOpen = null;
  return p;
}

export function onOpenCategoryManager(f: (adding: boolean) => void): () => void {
  const h = (e: Event) => f(!!(e as CustomEvent<{ adding?: boolean }>).detail?.adding);
  window.addEventListener(OPEN_EVENT, h);
  return () => window.removeEventListener(OPEN_EVENT, h);
}

export function onCategoriesChanged(f: () => void): () => void {
  window.addEventListener(EVENT, f);
  return () => window.removeEventListener(EVENT, f);
}
