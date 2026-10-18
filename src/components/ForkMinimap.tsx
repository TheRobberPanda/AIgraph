import { useState } from "react";
import type { Turn } from "../lib/chat";
import { applyChoices, removeLeaf, type Leaf } from "../lib/forks";
import type { MapLayout, MapNode } from "../lib/minimap";

/**
 * The forks of a conversation, drawn small.
 *
 * One node per turn: a lane across says which branch, a row down says where in
 * it. Each answer keeps its lane, and the branch on screen is lit; every other
 * answer runs beside the first from the turn it forked at. Clicking a node puts
 * its branch on screen, and Delete on an unused branch end drops it. No words:
 * what was said is read in the conversation, the map is only for picking.
 */

/** Lane spacing when there's room; lanes squeeze toward MIN_COL before the map scrolls. */
const COL = 17;
const MIN_COL = 7;
/** Width the popup has for the drawing, in drawing units (22rem at SCALE). */
const FIT = 165;
/** A row holds one turn's dots. */
const ROW = 10;
const PAD = 6;
/** Drawn at twice its units, so the dots are easy to press. */
const SCALE = 2;

export default function ForkMinimap({
  turns,
  layout,
  disabled,
  onShow,
}: {
  turns: Turn[];
  layout: MapLayout;
  disabled: boolean;
  onShow: (next: Turn[]) => void;
}) {
  const [confirming, setConfirming] = useState<number | null>(null);
  const col = Math.max(MIN_COL, Math.min(COL, (FIT - PAD * 2) / layout.lanes));
  const px = (n: MapNode) => PAD + n.x * col;
  const py = (n: MapNode) => PAD + n.y * ROW;
  const width = PAD * 2 + (layout.lanes - 1) * col;
  const height = PAD * 2 + (layout.rows - 1) * ROW;

  const place = (from: number, to: number) => {
    const a = layout.nodes[from];
    const b = layout.nodes[to];
    const x1 = px(a);
    const y1 = py(a);
    const x2 = px(b);
    const y2 = py(b);
    // Down the fork's lane, then out into its own at the turn.
    if (x1 === x2) return `M ${x1} ${y1} L ${x2} ${y2}`;
    const bend = y2 - ROW / 2 + 2;
    return `M ${x1} ${y1} L ${x1} ${bend} C ${x1} ${y2}, ${x2} ${bend}, ${x2} ${y2}`;
  };

  const choose = (n: MapNode) => {
    if (disabled || n.active) return;
    onShow(applyChoices(turns, n.choices));
  };

  const drop = (n: MapNode) => {
    if (disabled) return;
    if (confirming !== n.id) return setConfirming(n.id);
    setConfirming(null);
    onShow(removeLeaf(turns, { choices: n.choices, turns: [], current: false } as Leaf));
  };

  const where = (n: MapNode) => {
    const last = n.choices[n.choices.length - 1];
    return last ? `Branch ${last.pick + 1} at message ${last.at + 1}` : `Message ${n.y + 1}`;
  };

  return (
    <svg
      className="fork-minimap"
      viewBox={`0 0 ${width} ${height}`}
      width={width * SCALE}
      height={height * SCALE}
      preserveAspectRatio="xMidYMid meet"
      role="group"
      aria-label="Forks of this conversation"
    >
      {/* Branches off the screen first, so their thin grey line — which rides
          the spine down to its bend — runs under the green, not over it. */}
      {[...layout.edges].sort((a, b) => +a.active - +b.active).map((e) => (
        <path
          key={`${e.from}-${e.to}`}
          className={e.active ? "fm-edge active" : "fm-edge"}
          d={place(e.from, e.to)}
        />
      ))}
      {layout.nodes.map((n) => {
        const x = px(n);
        const y = py(n);
        const deletable = n.leaf && n.choices.length > 0 && !n.active;
        const cls = `fm-node${n.active ? " active" : ""}${n.leaf ? " leaf" : ""} ${n.role}${
          confirming === n.id ? " confirming" : ""
        }`;
        return (
          <g
            key={n.id}
            className={cls}
            role="button"
            tabIndex={disabled || n.active ? -1 : 0}
            aria-label={where(n)}
            aria-current={n.active || undefined}
            onClick={() => choose(n)}
            onKeyDown={(e) => {
              if (e.key === "Delete" || e.key === "Backspace") {
                if (deletable) {
                  e.preventDefault();
                  drop(n);
                }
                return;
              }
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                choose(n);
              }
            }}
          >
            {/* A generous hit target, so a 3px rule is still easy to press. */}
            <rect x={x - 4} y={y - 4} width={8} height={8} className="fm-hit" />
            <circle cx={x} cy={y} r={n.active ? 2.8 : 2.2} className="fm-mark" />
          </g>
        );
      })}
    </svg>
  );
}
