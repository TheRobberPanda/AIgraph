import { invoke } from "@tauri-apps/api/core";

export interface GraphNode {
  id: string;
  /**
   * A conversation is a sun, an idea a planet, and a bridge the statement
   * that let two ideas disagree and both stand — it sits between them.
   */
  kind: "conversation" | "idea" | "bridge";
  label: string;
  weight: number;
  session_id: number | null;
  /** An idea's id. Null for conversations and bridges. */
  idea_id: number | null;
  /** Retained in the node shape; the app no longer draws answers, so it is
   *  always null. */
  answer_id: number | null;
  /** Bridges only: the two ideas whose contradiction this statement settled.
   *  It hangs from neither — it sits between them. */
  between?: [number, number];
  /** The idea's tag. Empty for conversations. */
  tag: string;
  /** When a conversation happened. Empty for ideas. */
  date: string;
  /** Supported by more than one conversation — these connect the map. */
  shared: boolean;
  /** Rewritten in the last few minutes. */
  just_revised: boolean;
  /** Conversations only: brought in from outside rather than lived here. */
  imported?: boolean;
}

export interface GraphEdge {
  /** The stored link this came from, where there is one. Structural edges —
   *  a conversation to its ideas, a tag chain — are computed rather than
   *  stored, so they have none and nothing can be done to them. */
  id?: number;
  source: string;
  target: string;
  kind:
    | "from"
    | "related"
    | "recall"
    | "contradicts"
    | "walkback"
    | "tag"
    | "bridges";
  weight: number;
  /** Why the two relate, where reconciliation said so. Absent on structural
   *  edges and on links drawn from a similarity score alone. */
  reasoning?: string;
}

export interface GraphData {
  nodes: GraphNode[];
  edges: GraphEdge[];
}

/** The map for one folder, or every folder when null. */
export function loadGraph(folder?: number | null): Promise<GraphData> {
  return invoke<GraphData>("graph", { folder: folder ?? null });
}
