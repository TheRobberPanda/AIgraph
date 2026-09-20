import { useEffect, useMemo, useRef, useState } from "react";
import { IconBranch, IconClose, IconTrash } from "./Icons";
import { applyChoices, leaves, removeLeaf, type Leaf } from "../lib/forks";
import type { Turn } from "../lib/chat";

/**
 * The branches of the conversation, top right of the chat.
 *
 * One row per branch end, indented by how many forks lead to it. Clicking a
 * row puts that branch on screen; the bin removes the answer it forked at,
 * and what was said after it. Hidden until there is a fork to show.
 */
export default function ForkMap({
  turns,
  disabled,
  onShow,
}: {
  turns: Turn[];
  disabled: boolean;
  onShow: (next: Turn[]) => void;
}) {
  const [open, setOpen] = useState(false);
  const [confirming, setConfirming] = useState<number | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const settled = useMemo(() => turns.filter((t) => !t.queued), [turns]);
  const ends = useMemo(() => leaves(settled), [settled]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  useEffect(() => setConfirming(null), [open, turns]);

  if (ends.length < 2) return null;

  const label = (leaf: Leaf) => {
    const last = leaf.choices[leaf.choices.length - 1];
    const lastSaid = [...leaf.turns].reverse().find((t) => t.role === "user")?.content ?? "";
    const snippet = lastSaid.length > 60 ? `${lastSaid.slice(0, 60).trimEnd()}…` : lastSaid;
    return { last, snippet };
  };

  return (
    <div className="fork-map" ref={box}>
      <button
        type="button"
        className={open ? "fork-map-btn on" : "fork-map-btn"}
        data-tip="Forks of this conversation"
        aria-label="Forks of this conversation"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
      >
        <IconBranch />
        <span className="fork-map-count">{ends.length}</span>
      </button>
      {open && (
        <div className="fork-map-pop" role="menu">
          <div className="fork-map-head">
            {ends.length} forks · all of them are read in the digest
          </div>
          <ul>
            {ends.map((leaf, n) => {
              const { last, snippet } = label(leaf);
              const depth = leaf.choices.length;
              return (
                <li
                  key={leaf.choices.map((c) => `${c.at}.${c.pick}`).join("-")}
                  className={leaf.current ? "fork-row current" : "fork-row"}
                  style={{ paddingLeft: `${0.5 + (depth - 1) * 0.9}rem` }}
                >
                  <button
                    type="button"
                    className="fork-row-main"
                    disabled={disabled || leaf.current}
                    onClick={() => {
                      onShow(applyChoices(settled, leaf.choices));
                      setOpen(false);
                    }}
                  >
                    <span className="fork-dot" />
                    <span className="fork-text">
                      <span className="fork-title">
                        Answer {last.pick + 1} at message {last.at + 1}
                        <span className="fork-meta"> · {leaf.turns.length} messages</span>
                      </span>
                      {snippet && <span className="fork-snippet">{snippet}</span>}
                    </span>
                  </button>
                  <button
                    type="button"
                    className={confirming === n ? "fork-delete confirm" : "fork-delete"}
                    data-tip={confirming === n ? "Click again to delete" : "Delete this fork"}
                    aria-label={confirming === n ? "Confirm delete" : "Delete this fork"}
                    disabled={disabled}
                    onClick={() => {
                      if (confirming !== n) return setConfirming(n);
                      setConfirming(null);
                      onShow(removeLeaf(settled, leaf));
                    }}
                  >
                    {confirming === n ? <IconClose /> : <IconTrash />}
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </div>
  );
}
