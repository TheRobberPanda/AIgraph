import { invoke } from "@tauri-apps/api/core";
import type { Role, Turn } from "./chat";

/**
 * Branches of a conversation.
 *
 * An answer asked for again keeps the old one. Each kept answer is a variant
 * of that turn, and carries everything said after it, so picking an older
 * answer brings its whole continuation back — and what was said on the
 * branch being left is kept the same way. The tree lives on the turns
 * themselves; the backend gets a flat copy (see `Fork`) for the digest.
 */

export interface Message {
  role: Role;
  content: string;
}

/** A backend fork: see `journal::Fork`. */
export interface Fork {
  parent: number | null;
  from: number;
  messages: Message[];
}

/** One way a turn went, with what followed it. */
export interface Variant {
  content: string;
  timing?: Turn["timing"];
  tail: Turn[];
}

/** A branch picked at one turn: turn `at` shows variant `pick`. */
export interface Choice {
  at: number;
  pick: number;
}

/** What the model sees: the turns on screen that are part of the conversation. */
export function pathMessages(turns: Turn[]): Message[] {
  return turns
    .filter((t) => !t.queued && !(t.role === "assistant" && !t.content))
    .map((t) => ({ role: t.role, content: t.content }));
}

/** Show variant `pick` at turn `at`, keeping the branch being left. */
export function switchVariant(turns: Turn[], at: number, pick: number): Turn[] {
  const t = turns[at];
  if (!t?.variants || pick === t.variant || pick < 0 || pick >= t.variants.length) return turns;
  const variants = [...t.variants];
  variants[t.variant ?? 0] = { content: t.content, timing: t.timing, tail: turns.slice(at + 1) };
  const v = variants[pick];
  return [
    ...turns.slice(0, at),
    { ...t, content: v.content, timing: v.timing, variants, variant: pick },
    ...v.tail,
  ];
}

/**
 * Every branch not on screen, flattened for the backend. Parents come first.
 *
 * `from` counts messages, not turns: the backend's copy (and `graftForks`)
 * has no empty answers, so a screen index past one pointed at the wrong turn
 * and the fork was lost. A fork's own first turn is kept even when empty —
 * without it the fork had no messages, was dropped, and every later fork's
 * `parent` pointed one off.
 */
export function collectForks(turns: Turn[]): Fork[] {
  const out: Fork[] = [];
  const walk = (branch: Turn[], start: number, parent: number | null) => {
    for (let i = start; i < branch.length; i++) {
      const t = branch[i];
      if (!t.variants) continue;
      t.variants.forEach((_, k) => {
        if (k === (t.variant ?? 0)) return;
        const other = switchVariant(branch, i, k);
        const head = other[i];
        out.push({
          parent,
          from: pathMessages(other.slice(0, i)).length,
          messages: [{ role: head.role, content: head.content }, ...pathMessages(other.slice(i + 1))],
        });
        walk(other, i + 1, out.length - 1);
      });
    }
  };
  walk(turns, 0, null);
  return out;
}

/** Rebuild the tree from the backend's flat forks, onto the main turns. */
export function graftForks(main: Turn[], forks: Fork[]): Turn[] {
  const root = main.map((t) => ({ ...t }));
  const branches: Turn[][] = [];
  // Each branch's own turns, as its variant holds them.
  const tails: Turn[][] = [];
  for (const f of forks) {
    const parent = f.parent === null ? root : branches[f.parent];
    const [head, ...rest] = f.messages;
    // An empty answer was never kept, so its forks have nothing to hang on:
    // it comes back empty rather than taking them with it.
    if (parent && head && parent[f.from]?.role !== head.role && f.from <= parent.length) {
      const empty: Turn = { role: head.role, content: "" };
      parent.splice(f.from, 0, empty);
      if (f.parent !== null) tails[f.parent]?.splice(f.from - forks[f.parent].from - 1, 0, empty);
    }
    const host = parent?.[f.from];
    if (!host || !head) {
      branches.push([]);
      tails.push([]);
      continue;
    }
    const tail: Turn[] = rest.map((m) => ({ role: m.role, content: m.content }));
    if (!host.variants) {
      host.variants = [{ content: "", tail: [] }];
      host.variant = 0;
    }
    host.variants.push({ content: head.content, tail });
    const turn: Turn = {
      role: head.role,
      content: head.content,
      variants: host.variants,
      variant: host.variants.length - 1,
    };
    branches.push([...parent.slice(0, f.from), turn, ...tail]);
    tails.push(tail);
  }
  return root;
}

/** One end of the tree, as the picks that lead to it from the screen. */
export interface Leaf {
  choices: Choice[];
  turns: Turn[];
  current: boolean;
}

export function leaves(turns: Turn[]): Leaf[] {
  const out: Leaf[] = [];
  const walk = (branch: Turn[], start: number, choices: Choice[], current: boolean) => {
    for (let i = start; i < branch.length; i++) {
      const t = branch[i];
      if (!t.variants || t.variants.length < 2) continue;
      t.variants.forEach((_, k) => {
        walk(
          switchVariant(branch, i, k),
          i + 1,
          [...choices, { at: i, pick: k }],
          current && k === (t.variant ?? 0),
        );
      });
      return;
    }
    out.push({ choices, turns: branch, current });
  };
  walk(turns, 0, [], true);
  return out;
}

/** Follow a leaf's picks from the screen. */
export function applyChoices(turns: Turn[], choices: Choice[]): Turn[] {
  return choices.reduce((b, c) => switchVariant(b, c.at, c.pick), turns);
}

/**
 * Remove the branch a leaf ends on — its last pick, which nothing else
 * shares. Returns the screen's turns, on the same branch as before unless
 * that was the one removed.
 */
export function removeLeaf(turns: Turn[], leaf: Leaf): Turn[] {
  const last = leaf.choices[leaf.choices.length - 1];
  if (!last) return turns;
  // Walk to the fork, drop the variant there, and walk back along the picks
  // the screen was on.
  const before = leaf.choices.slice(0, -1);
  const restore = before.map((c) => ({ at: c.at, pick: turns[c.at]?.variant ?? 0 }));
  let branch = applyChoices(turns, before);
  const host = branch[last.at];
  if (!host?.variants) return turns;
  const was = host.variant ?? 0;
  if (was === last.pick) {
    branch = switchVariant(branch, last.at, last.pick === 0 ? 1 : last.pick - 1);
  }
  const h = branch[last.at];
  const variants = h.variants!.filter((_, k) => k !== last.pick);
  let variant = h.variant ?? 0;
  if (variant > last.pick) variant--;
  branch = [
    ...branch.slice(0, last.at),
    variants.length > 1 ? { ...h, variants, variant } : { ...h, variants: undefined, variant: undefined },
    ...branch.slice(last.at + 1),
  ];
  // Back to the branch that was on screen: switching back at the first pick
  // where the two parted brings all of it back, its own picks included.
  const parted = before.findIndex((c, j) => c.pick !== restore[j].pick);
  if (parted >= 0) branch = switchVariant(branch, restore[parted].at, restore[parted].pick);
  return branch;
}

export function setForks(forks: Fork[], messages?: Message[]): Promise<void> {
  return invoke("set_forks", { forks, messages: messages ?? null });
}

export function liveForks(): Promise<Fork[]> {
  return invoke<Fork[]>("live_forks");
}
