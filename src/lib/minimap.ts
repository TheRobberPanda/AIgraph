import type { Role, Turn } from "./chat";
import { switchVariant, type Choice } from "./forks";

/**
 * The shape of a conversation's forks, laid out for drawing.
 *
 * A lane across and a row down, like `git log --graph`: a row is a turn's place
 * in the conversation, so the answers one turn forked into sit side by side on
 * the same row — they don't move the talk on. A fork's first answer keeps its
 * lane; every other way it went takes the next lane, branching off where the
 * fork did. Lanes don't move when another branch is put on screen. Nothing here decides pixels — the
 * drawing picks a size for a lane and a row; this only says how many of each
 * there are and who connects to whom.
 */

export interface MapNode {
  id: number;
  /** Lane across the map: 0 is the first answer all the way down, each fork goes out one. */
  x: number;
  /** Row down the map: the turn's place in the conversation. Variants share it. */
  y: number;
  role: Role;
  content: string;
  /** On the branch currently on screen. */
  active: boolean;
  /** A place a branch ends — the answer it ends on, or where it stops. */
  leaf: boolean;
  /** Picks from the screen that reach here. */
  choices: Choice[];
}

export interface MapEdge {
  from: number;
  to: number;
  active: boolean;
}

export interface MapLayout {
  nodes: MapNode[];
  edges: MapEdge[];
  /** Distinct branch ends. */
  leaves: number;
  /** Lanes used, so a drawing knows how wide it is. */
  lanes: number;
  /** Rows used, so a drawing knows how tall it is. */
  rows: number;
}

const isFork = (t: Turn) => !!t.variants && t.variants.length >= 2;

export function mapLayout(turns: Turn[]): MapLayout {
  const nodes: MapNode[] = [];
  const edges: MapEdge[] = [];
  let lane = 0;
  let rows = 0;

  function emit(t: Turn, x: number, y: number, choices: Choice[], active: boolean, parent: number | null): number {
    if (x > lane) lane = x;
    if (y >= rows) rows = y + 1;
    const id = nodes.length;
    nodes.push({ id, x, y, role: t.role, content: t.content, active, leaf: false, choices });
    if (parent !== null) edges.push({ from: parent, to: id, active });
    return id;
  }

  // Walk one branch, returning the ids of the ends it reaches.
  function walk(
    branch: Turn[],
    start: number,
    choices: Choice[],
    active: boolean,
    x: number,
    parent: number | null,
  ): number[] {
    let cur = parent;
    for (let i = start; i < branch.length; i++) {
      const t = branch[i];
      if (isFork(t)) {
        const ends: number[] = [];
        const shown = t.variant ?? 0;
        // Lanes follow the answers' order, not which is on screen: picking a
        // branch lights it where it is instead of swapping it onto the spine.
        t.variants!.forEach((_, k) => {
          const current = k === shown;
          const theme = switchVariant(branch, i, k);
          // The first answer keeps this lane; each later one takes the next.
          const cx = k === 0 ? x : ++lane;
          const pick: Choice[] = [...choices, { at: i, pick: k }];
          const id = emit(theme[i], cx, i, pick, active && current, cur);
          const tail = walk(theme, i + 1, pick, active && current, cx, id);
          ends.push(...(tail.length ? tail : [id]));
        });
        return ends;
      }
      const id = emit(t, x, i, choices, active, cur);
      cur = id;
    }
    return cur === null ? [] : [cur];
  }

  const ends = walk(turns, 0, [], true, 0, null);
  for (const id of ends) if (nodes[id]) nodes[id].leaf = true;
  return { nodes, edges, leaves: ends.length, lanes: lane + 1, rows };
}
