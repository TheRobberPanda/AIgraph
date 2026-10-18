import { invoke } from "@tauri-apps/api/core";
import type { Addendum } from "./ideas";

/** A run of transcript. Highlighted runs carry the idea they produced. */
export interface Segment {
  text: string;
  idea_id: number | null;
  claim: string | null;
  title: string | null;
  reasoning: string | null;
  tag: string | null;
  /** This run opens a paragraph. Derived from stored offsets — the text itself
   *  is never edited, so highlights cannot drift. */
  paragraph_start: boolean;
}

export interface ViewTurn {
  id: number;
  role: "user" | "assistant";
  segments: Segment[];
  /** A short version of an answer. The answer itself is always in `segments`. */
  digest: string | null;
}

export interface ConversationView {
  session_id: number;
  started_at: string;
  title: string;
  model: string;
  turns: ViewTurn[];
  /** Contradictions touching an idea this conversation produced. */
  contradictions: SessionClash[];
  /** Walk-backs touching an idea this conversation produced. */
  walkbacks: SessionClash[];
  /** The AI settings this conversation ran under. An open map on purpose:
   *  what the model is told will grow, and the screen can show whatever is
   *  in here without another change to the schema. */
  ai_profile: Record<string, string | undefined>;
}

/** A relation between two ideas where one side came from this conversation. */
export interface SessionClash {
  relation_id: number;
  /** The side that belongs here. When both do, the lower id. */
  idea_id: number;
  idea_claim: string;
  idea_title: string;
  other_id: number;
  other_claim: string;
  other_title: string;
  reasoning: string | null;
  resolved: boolean;
  resolution: string | null;
}

export interface IdeaEvidence {
  id: number;
  session_id: number;
  turn_id: number;
  started_at: string;
  quote: string;
  reasoning: string;
  normalized: boolean;
  /** The conversation this was said in, by name. A date alone does not tell
   *  you which piece of thinking a quote came out of. */
  session_title: string;
  /** The words either side of the quote in the turn it came from, already
   *  cut to whole words and marked with an ellipsis where they were cut.
   *  Empty at the start or end of a turn. Sliced in Rust: these are byte
   *  offsets into UTF-8 and JavaScript indexes UTF-16. */
  before: string;
  after: string;
}

export interface IdeaRevision {
  id: number;
  prev_claim: string;
  new_claim: string;
  confidence: number;
  created_at: string;
  reverted_at: string | null;
}

export interface IdeaView {
  id: number;
  claim: string;
  title: string;
  revision: number;
  evidence: IdeaEvidence[];
  revisions: IdeaRevision[];
  /** What this idea is recorded as contradicting, and has not been settled. */
  contradictions: Contradiction[];
  /** Where this idea was later softened or walked back. */
  walkbacks: Contradiction[];
  /** What settling a contradiction added beside the claim. */
  addenda: Addendum[];
}

/** Another idea that cannot be true at the same time as this one. */
export interface Contradiction {
  relation_id: number;
  other_id: number;
  other_claim: string;
  other_title: string;
  reasoning: string | null;
  /** Already dealt with. Kept in the view so the decision can be taken back. */
  resolved: boolean;
  /** How both stand, in the person's words, when they said. */
  resolution: string | null;
}

export function conversationView(sessionId: number): Promise<ConversationView> {
  return invoke<ConversationView>("conversation_view", { sessionId });
}

export function ideaView(ideaId: number): Promise<IdeaView> {
  return invoke<IdeaView>("idea_view", { ideaId });
}

export function revertRevision(revisionId: number): Promise<void> {
  return invoke("revert_revision", { revisionId });
}

/** Take a settled contradiction back, so it can be settled differently. */
export function unresolveRelation(relationId: number): Promise<void> {
  return invoke("unresolve_relation", { relationId });
}
