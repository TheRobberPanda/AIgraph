import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { ReactNode } from "react";
import {
  IconArchive,
  IconBranch,
  IconCopy,
  IconExpand,
  IconFolder,
  IconPencil,
  IconRemake,
  IconRewind,
  IconSend,
  IconSpeaker,
  IconTag,
  IconTrash,
} from "./Icons";

export interface ContextMenuItem {
  label: string;
  onSelect: () => void;
  danger?: boolean;
  /**
   * Ask again before doing it. The first click swaps the label for this one
   * and the second carries it out.
   *
   * For anything that throws work away. A right-click menu opens under the
   * pointer, which is exactly where the next click lands — so the gap between
   * meaning to open it and having deleted something is one twitch wide.
   */
  confirm?: string;
  /** Drawn in place of the label, which becomes its hover hint. Guessed from
   *  the label when not given. */
  icon?: ReactNode;
  /** A category the item belongs to, for menus laid out as icon rows: items
   *  in different groups are spaced apart. */
  group?: string;
  /**
   * A small panel opened under this item's button instead of running
   * `onSelect` and closing the menu. Icon-row menus use it to choose
   * something without the row's words coming back and the menu going away.
   */
  panel?: (ctx: { close: () => void; anchor: DOMRect }) => ReactNode;
}

/** The icon a label stands for, so every menu gets one without each caller
 *  having to pick it. Checked in order: "Delete this message" is a delete. */
const ICONS: [RegExp, () => ReactNode][] = [
  [/^delete/i, () => <IconTrash />],
  [/archive/i, () => <IconArchive />],
  [/rename/i, () => <IconPencil />],
  [/^copy/i, () => <IconCopy />],
  [/^expand/i, () => <IconExpand />],
  [/aloud/i, () => <IconSpeaker />],
  [/go back|rewind/i, () => <IconRewind />],
  [/fork/i, () => <IconBranch />],
  [/again|re-?try/i, () => <IconRemake />],
  [/folder/i, () => <IconFolder />],
  [/tag/i, () => <IconTag />],
  [/continue/i, () => <IconSend />],
];

export function iconFor(item: ContextMenuItem): ReactNode {
  return item.icon ?? ICONS.find(([re]) => re.test(item.label))?.[1]() ?? null;
}

/**
 * A small floating menu at a point on screen, replacing the browser's own
 * right-click menu with actions that actually apply here.
 *
 * It renders through a portal at the document root, because `position: fixed`
 * is only relative to the viewport while no ancestor transforms it — and this
 * menu is mounted from panels, sheets and canvases, some of which do. Inside
 * one of those it was positioned as if the transformed box were the window,
 * and the menu landed cropped outside the app.
 *
 * The clamping reads the menu's own rendered size rather than counting items:
 * labels wrap, and a guess that is wrong by a line is a menu cut off at the
 * bottom edge — the exact thing this exists to prevent.
 */
export default function ContextMenu({
  x,
  y,
  items,
  onClose,
  above,
  labelled = false,
  centered = false,
  over,
}: {
  x: number;
  y: number;
  items: ContextMenuItem[];
  onClose: () => void;
  /**
   * For a menu anchored under something rather than at the pointer: where
   * that thing's top edge is. With no room below, the menu sits above it
   * instead of being pushed up over what it belongs to.
   */
  above?: number;
  /** Each item shows its icon and its words, not the icon alone. */
  labelled?: boolean;
  /** `x` is where the menu's middle goes, not its left edge. */
  centered?: boolean;
  /**
   * The box of the thing right-clicked. The menu is laid over exactly that
   * box, its icons in a row as if part of the title, and only that box is
   * darkened — whatever the menu does not cover still shows through. `x`,
   * `y` and `centered` are ignored.
   */
  over?: { left: number; top: number; width: number; height: number };
}) {
  const ref = useRef<HTMLDivElement>(null);
  /** Which item is armed, if any. */
  const [armed, setArmed] = useState<string | null>(null);
  /** Where the menu actually goes, decided from its own measured box. */
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      // Laid over a row, a right-click is left to `onRight`: closing here
      // would let the same click open the menu straight back up.
      if (over && e.button === 2) return;
      if (ref.current && !ref.current.contains(e.target as Node)) onClose();
    };
    // A second right-click on the row closes the menu rather than reopening it.
    const onRight = (e: MouseEvent) => {
      if (!over) return;
      const inside =
        e.clientX >= over.left && e.clientX <= over.left + over.width &&
        e.clientY >= over.top && e.clientY <= over.top + over.height;
      if (inside) {
        e.preventDefault();
        e.stopPropagation();
      }
      onClose();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    document.addEventListener("contextmenu", onRight, true);
    return () => {
      document.removeEventListener("contextmenu", onRight, true);
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [onClose, over]);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    if (over) {
      setPos({ left: over.left, top: over.top });
      return;
    }
    const box = el.getBoundingClientRect();
    const margin = 8;
    // Near the right or bottom edge the menu is pulled back inside, past
    // its own width and height — the pointer stays over the first item,
    // which is where the eye already is.
    const left = centered
      ? Math.min(Math.max(margin, x - box.width / 2), window.innerWidth - box.width - margin)
      : x + box.width + margin > window.innerWidth
        ? Math.max(margin, x - box.width)
        : x;
    const fitsBelow = y + box.height + margin <= window.innerHeight;
    const top = fitsBelow
      ? y
      : above !== undefined && above - box.height - margin >= margin
        ? above - box.height - margin / 2
        : Math.max(margin, window.innerHeight - box.height - margin);
    setPos({ left, top });
  }, [x, y, above, centered, items.length, over]);

  return createPortal(
    <>
    {over && (
      <div
        className="context-dim"
        aria-hidden="true"
        style={{ left: over.left, top: over.top, width: over.width, height: over.height }}
      />
    )}
    <div
      ref={ref}
      className={labelled ? "context-menu labelled" : over ? "context-menu over" : "context-menu"}
      style={{
        position: "fixed",
        ...(over && { width: over.width, height: over.height }),
        left: pos?.left ?? x,
        top: pos?.top ?? y,
        // Measured before it is placed: invisible, not flickering at the
        // raw point and then jumping.
        visibility: pos ? undefined : "hidden",
      }}
    >
      {items.map((item, i) => {
        const isArmed = armed === item.label;
        return (
          <button
            key={item.label}
            className={
              (item.danger || isArmed ? "context-item danger" : "context-item") +
              (isArmed ? " armed" : "") +
              // The first action is the one most reached for: its icon
              // sits on the accent. Never a delete, which stays red.
              (i === 0 && !item.danger && !item.confirm ? " primary" : "")
            }
            onClick={() => {
              if (item.confirm && !isArmed) {
                setArmed(item.label);
                return;
              }
              item.onSelect();
              onClose();
            }}
            onMouseLeave={() => isArmed && setArmed(null)}
            data-tip={labelled ? undefined : isArmed ? item.confirm : item.label}
            aria-label={isArmed ? item.confirm : item.label}
          >
            {/* Armed, the button fills red in place rather than growing
                words: a wider menu slid out from under the pointer, and
                leaving it closed the menu before the second click. */}
            {labelled ? (
              <>
                {iconFor(item)}
                <span className="context-label">{isArmed && item.confirm ? item.confirm : item.label}</span>
              </>
            ) : (
              iconFor(item) ?? item.label
            )}
          </button>
        );
      })}
    </div>
    </>,
    document.body,
  );
}
