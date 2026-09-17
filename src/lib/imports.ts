/**
 * Every import, remembered as its own batch.
 *
 * An export zip lands a hundred conversations in whatever folder was open,
 * and the next thing wanted is usually to put them somewhere of their own.
 * Remembering only "these were imported" would lump every import together;
 * a batch per import is what lets one of them be moved on its own later.
 *
 * Kept in the webview's storage: it is a convenience about where things came
 * from, and the conversations themselves carry the fact that they were
 * imported either way.
 */

const KEY = "aigraph.imports";
const EVENT = "aigraph:imports";
/** Enough to find an import from weeks ago, not a history of everything. */
const KEPT = 50;

export interface ImportBatch {
  id: string;
  /** When it ran, ISO. */
  at: string;
  /** "12 from ChatGPT, 3 from files". */
  what: string;
  sessionIds: number[];
  /** The folder it was last moved into from here, if it was. */
  movedTo?: string;
}

export function importBatches(): ImportBatch[] {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(v) ? v : [];
  } catch {
    return [];
  }
}

function write(list: ImportBatch[]): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(list.slice(0, KEPT)));
  } catch {
    // Not remembered; the import itself still happened.
  }
  window.dispatchEvent(new CustomEvent(EVENT));
}

/** Remember one import. Newest first. Returns the batch, or null if nothing came in. */
export function rememberImport(what: string, sessionIds: number[]): ImportBatch | null {
  if (!sessionIds.length) return null;
  const batch: ImportBatch = {
    id: `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
    at: new Date().toISOString(),
    what,
    sessionIds,
  };
  write([batch, ...importBatches()]);
  return batch;
}

export function updateImport(id: string, patch: Partial<ImportBatch>): void {
  write(importBatches().map((b) => (b.id === id ? { ...b, ...patch } : b)));
}

export function forgetImport(id: string): void {
  write(importBatches().filter((b) => b.id !== id));
}

export function onImportsChanged(cb: () => void): () => void {
  window.addEventListener(EVENT, cb);
  return () => window.removeEventListener(EVENT, cb);
}
