/**
 * Which conversations likely say again what an earlier one said.
 *
 * Only the later of the two carries the warning: the first time something was
 * said is the original, and flagging it too sent people to delete the wrong
 * one. A warning waved off stays off — it is kept here, per conversation.
 */
import { repeatedAmong } from "./similarity";
import { isImportConversation } from "./import";
import type { SessionSummary } from "./chat";

const KEY = "repeats.dismissed";
const EVENT = "aigraph:repeats";

export function dismissedRepeats(): Set<number> {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return new Set(Array.isArray(v) ? v.filter((x) => typeof x === "number") : []);
  } catch {
    return new Set();
  }
}

/** "Not a repeat": the warning on this conversation goes away for good. */
export function dismissRepeat(id: number) {
  const now = dismissedRepeats();
  now.add(id);
  try {
    localStorage.setItem(KEY, JSON.stringify([...now]));
  } catch {
    // Only a convenience.
  }
  window.dispatchEvent(new Event(EVENT));
}

export function onRepeatsChanged(f: () => void): () => void {
  window.addEventListener(EVENT, f);
  return () => window.removeEventListener(EVENT, f);
}

function newer(a: SessionSummary, b: SessionSummary): boolean {
  if (a.started_at && b.started_at && a.started_at !== b.started_at) return a.started_at > b.started_at;
  return a.id > b.id;
}

/** From each later conversation to the earlier one it likely repeats. */
export function laterRepeats(sessions: SessionSummary[], dismissed: Set<number>): Map<number, number> {
  const found = repeatedAmong(
    // Imports are not thinking said twice: an export shares its framing
    // across every conversation in it, which flagged all of them.
    sessions.filter((s) => !isImportConversation(s.model)),
    (s) => s.id,
    (s) => `${s.title} ${s.opening}`,
    0.6,
    undefined,
    newer,
  );
  // Still in the pool above: a waved-off one can be the original of another.
  for (const id of dismissed) found.delete(id);
  return found;
}
