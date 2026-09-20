import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { onEscapeLayer } from "../lib/escape";

/**
 * A file opened over what you were doing, rather than instead of it.
 *
 * The background darkens but stays visible: you have not left the map or the
 * list, you are reading something on top of it. Clicking the wash or pressing
 * Escape puts it away.
 *
 * `depth` stacks one over another — an idea opened from a conversation's file
 * sits above that file rather than replacing it, so going back is closing
 * rather than navigating.
 */
export default function Sheet({
  onClose,
  depth = 0,
  size = "full",
  className,
  children,
}: {
  onClose: () => void;
  depth?: number;
  /** An extra class on the sheet itself, for one that needs its own size. */
  className?: string;
  /** "full" is a file you read against the thing behind it; "mid" is a
   *  control panel — models, mostly — that only needs its own height. */
  size?: "full" | "mid";
  children: React.ReactNode;
}) {
  // Registered once, calling whatever onClose is now. Re-registering on every
  // new closure moved this sheet to the top of the stack each time its parent
  // re-rendered, so Escape could close the one underneath instead.
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => onEscapeLayer(() => closeRef.current()), []);

  // Only a press that starts on the wash may close it. A click ends wherever
  // the button comes up, and the browser fires it at the press's and the
  // release's common ancestor — so selecting text that slipped past the
  // sheet's edge, or dragging out of it, closed the sheet on release.
  const downOnWash = useRef(false);

  // Rendered at the top of the document rather than where it was written.
  //
  // A stacked sheet is written inside the sheet below it, and that one is
  // `overflow: hidden` — while the wash under it carries a `backdrop-filter`,
  // which makes it the containing block for `position: fixed` descendants. So
  // the inner sheet was being clipped to the outer one's box: it opened
  // centred on the window, had its lower half cut off at the outer sheet's
  // edge, and read as a panel sitting too high. A portal takes it out from
  // under both.
  return createPortal(
    <div
      // The wash is only painted by the bottom layer. Stacked, each one
      // darkened the last and the whole window silted up.
      className={depth > 0 ? "sheet-overlay stacked" : "sheet-overlay"}
      style={{ zIndex: 70 + depth * 2 }}
      onMouseDown={(e) => { downOnWash.current = e.target === e.currentTarget; }}
      onClick={(e) => {
        if (e.target === e.currentTarget && downOnWash.current) onClose();
      }}
    >
      {/* A stacked sheet is inset on every side rather than pushed down. The
          offset was a top margin, so an idea opened from a conversation sat
          low in the window instead of centred — and the further in you went,
          the lower it sat. Inset keeps it centred and still shows there is
          something behind it. */}
      <div
        className={`sheet${size === "mid" ? " sheet-mid" : ""}${className ? ` ${className}` : ""}`}
        style={depth > 0 ? { width: `calc(min(72rem, 92vw) - ${depth * 3}rem)` } : undefined}
        onClick={(e) => e.stopPropagation()}
      >
        {children}
      </div>
    </div>,
    document.body,
  );
}
