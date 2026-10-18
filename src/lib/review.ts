import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** One pair the engine judged, but not surely enough to settle on its own. */
export interface ReviewItem {
  id: number;
  idea_a: number;
  idea_b: number;
  claim_a: string;
  claim_b: string;
  title_a: string;
  title_b: string;
  kind: "duplicate" | "refines" | "contradicts";
  confidence: number;
  reason: string | null;
  merged_claim: string | null;
  /** JSON array of how each judge saw the pair. Read with `parseVotes`. */
  votes: string;
  created_at: string;
}

/** What one judge made of a pair. Several are asked so an unsure one can be
 *  told from a confident one, and so their disagreement is on record. */
export interface Vote {
  judge: "llm" | "llm_swapped" | "nli";
  verdict: string;
  confidence: number;
  reason: string | null;
  merged_claim: string | null;
}

/** One merge that can still be taken back. */
export interface MergeItem {
  id: number;
  kept_id: number;
  kept_claim: string;
  absorbed_id: number | null;
  claim: string;
  verdict: string;
  confidence: number;
  created_at: string;
}

/** Pairs waiting on a person, with both claims and names resolved. */
export function listReview(): Promise<ReviewItem[]> {
  return invoke<ReviewItem[]>("list_review");
}

/** Settle one pair: accept the engine's read, or turn it down. */
export function decideReview(id: number, accept: boolean): Promise<void> {
  return invoke("decide_review", { id, accept });
}

/** The merges the engine made that can still be undone, newest first. */
export function listMerges(limit = 20): Promise<MergeItem[]> {
  return invoke<MergeItem[]>("list_merges", { limit });
}

/** Put a folded idea back as its own. Resolves to how many ideas came back. */
export function undoMerge(id: number): Promise<number> {
  return invoke<number>("undo_merge", { id });
}

/** Read every pair again, rather than only the ones the last read could not
 *  settle. Runs in the background; the change shows up as an event. Scoped to
 *  one folder when `folder` is set, every folder when it is null. */
export function sweepEngine(all: boolean, folder: number | null): Promise<void> {
  return invoke("engine_sweep", { all, folder });
}

/** Fires when the review set can have changed — a sweep, or a merge undone.
 *  Ideas moving can bring pairs with them, so both are watched. */
export function onReviewChanged(cb: () => void): Promise<UnlistenFn> {
  return Promise.all([
    listen("review:changed", () => cb()),
    listen("ideas:changed", () => cb()),
  ]).then(([offReview, offIdeas]) => () => {
    offReview();
    offIdeas();
  });
}

/** The judges' verdicts kept for one pair. Empty when the JSON is unreadable,
 *  so a bad record shows the pair without a judgement rather than throwing. */
export function parseVotes(json: string): Vote[] {
  try {
    const parsed = JSON.parse(json);
    return Array.isArray(parsed) ? (parsed as Vote[]) : [];
  } catch {
    return [];
  }
}
