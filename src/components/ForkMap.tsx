import { memo, useEffect, useMemo, useRef, useState } from "react";
import { IconBranch } from "./Icons";
import { mapLayout } from "../lib/minimap";
import ForkMinimap from "./ForkMinimap";
import type { Turn } from "../lib/chat";

/**
 * The forks of the conversation, behind a branch button at the top right.
 *
 * The tree itself is `ForkMinimap`. Nothing shows until there is a fork to
 * pick between.
 */
function ForkMap({
  turns,
  disabled,
  onShow,
}: {
  turns: Turn[];
  disabled: boolean;
  onShow: (next: Turn[]) => void;
}) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);

  const settled = useMemo(() => turns.filter((t) => !t.queued), [turns]);
  const layout = useMemo(() => mapLayout(settled), [settled]);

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

  const wanted = layout.leaves >= 2;
  useEffect(() => {
    if (!wanted) setOpen(false);
  }, [wanted]);
  if (!wanted) return null;

  return (
    <div className="fork-map" ref={box}>
      <button
        type="button"
        className={open ? "fork-map-btn on" : "fork-map-btn"}
        data-tip="Branches of this conversation"
        aria-label="Branches of this conversation"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
      >
        <IconBranch />
        <span className="fork-map-count">{layout.leaves}</span>
      </button>
      {open && (
        <div className="fork-map-pop" role="menu">
          <ForkMinimap turns={settled} layout={layout} disabled={disabled} onShow={onShow} />
        </div>
      )}
    </div>
  );
}

export default memo(ForkMap);
