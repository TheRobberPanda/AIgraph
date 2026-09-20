import { useLayoutEffect, useRef, useState } from "react";

/** Below this, the whole list is cheaper than the arithmetic of windowing. */
const WINDOW_FROM = 60;
/** Rows kept above and below the opening, so a flick scrolls onto drawn rows. */
const OVERSCAN = 8;
/** Only until the first row has been measured. */
const GUESS_ROW = 34;

/**
 * A list's rows, drawn only where they can be seen.
 *
 * An imported archive puts thousands of conversations in the app, and every
 * one of them was a row of its own — a name, a date, an icon, a handful of
 * SVG paths. Nothing looped over them, so nothing showed up as slow
 * JavaScript; the cost was the engine restyling and laying out tens of
 * thousands of elements whenever anything at all changed, which is most of a
 * frame, every frame.
 *
 * So the ones outside the scroller are not built. Their height is held open by
 * padding, which keeps the scrollbar honest and the scroll position exactly
 * where it would otherwise be.
 *
 * Rows have to be the same height for the arithmetic to hold. Where they are
 * not — a row opened out to show a whole conversation — the caller says so
 * with `off`, and the list is drawn whole again.
 */
export default function WindowedList<T>({
  scroller,
  list,
  className,
  off = false,
  children,
}: {
  /** The element that scrolls these rows; every window is measured against it. */
  scroller: React.RefObject<HTMLElement | null>;
  list: T[];
  className?: string;
  /** Draw everything, whatever the length: rows are not one height right now. */
  off?: boolean;
  children: (item: T, last: boolean) => React.ReactNode;
}) {
  const ul = useRef<HTMLUListElement | null>(null);
  const [row, setRow] = useState(GUESS_ROW);
  const [range, setRange] = useState<[number, number]>([0, WINDOW_FROM]);
  const windowed = !off && list.length > WINDOW_FROM;

  // Rows are one line of name over one of meta, so they are all the same
  // height — but that height is rem, and the app's text can be scaled. Measure
  // it rather than assume it.
  useLayoutEffect(() => {
    const first = ul.current?.firstElementChild as HTMLElement | null;
    const h = first?.getBoundingClientRect().height;
    if (h && Math.abs(h - row) > 0.5) setRow(h);
  });

  useLayoutEffect(() => {
    const box = scroller.current;
    const el = ul.current;
    if (!windowed || !box || !el) return;
    const measure = () => {
      const view = box.getBoundingClientRect();
      // Where the list starts, relative to what the scroller shows. Includes
      // the padding standing in for the rows above, so it does not drift as
      // the window moves.
      const top = el.getBoundingClientRect().top - view.top;
      const first = Math.max(0, Math.floor(-top / row) - OVERSCAN);
      const last = Math.min(list.length, Math.ceil((view.height - top) / row) + OVERSCAN);
      setRange(([a, b]) => (a === first && b === last ? [a, b] : [first, last]));
    };
    measure();
    box.addEventListener("scroll", measure, { passive: true });
    const ro = new ResizeObserver(measure);
    ro.observe(box);
    return () => {
      box.removeEventListener("scroll", measure);
      ro.disconnect();
    };
  }, [scroller, windowed, row, list.length]);

  if (!windowed) {
    return (
      <ul className={className} ref={ul}>
        {list.map((s, i) => children(s, i === list.length - 1))}
      </ul>
    );
  }

  const [first, last] = [
    Math.min(range[0], Math.max(0, list.length - 1)),
    Math.min(range[1], list.length),
  ];
  return (
    <ul
      className={className}
      ref={ul}
      style={{ paddingTop: first * row, paddingBottom: Math.max(0, list.length - last) * row }}
    >
      {list.slice(first, last).map((s, i) => children(s, first + i === list.length - 1))}
    </ul>
  );
}
