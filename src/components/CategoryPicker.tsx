import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  categoryOf,
  knownCategories,
  onCategoriesChanged,
  openCategoryManager,
  toggleCategory,
} from "../lib/categories";
import { labelColor } from "../lib/labels";
import { setSessionCategory } from "../lib/chat";
import { IconCheck, IconPencil, IconPlus } from "./Icons";

export default function CategoryPicker({
  sessionId,
  anchor,
  onClose,
}: {
  sessionId: number;
  anchor: DOMRect;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  /** The category the conversation wears. Clicking one wears it, clicking it
   *  again takes it off: a conversation wears exactly one. */
  const [current, setCurrent] = useState<string>(() => categoryOf(sessionId));
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useEffect(() => onCategoriesChanged(() => setCurrent(categoryOf(sessionId))), [sessionId]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [onClose]);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const box = el.getBoundingClientRect();
    const margin = 8;
    // Placed from the menu's own measured box, so it never runs past the
    // window's edge.
    const left = Math.min(Math.max(margin, anchor.left), window.innerWidth - box.width - margin);
    const below = anchor.bottom + 4;
    const top =
      below + box.height + margin <= window.innerHeight
        ? below
        : Math.max(margin, anchor.top - box.height - 4);
    setPos({ left, top });
  }, [anchor]);

  /** Wear it, or take it off — and the category goes to the store, which locks
   *  it against the app's own guesses. */
  const pick = (category: string) => {
    const stored = toggleCategory(sessionId, category);
    void setSessionCategory(sessionId, stored);
  };

  /** Creating, renaming and deleting live in the categories table in
   *  Settings; the menu only picks, and takes the person there. */
  const manage = (adding: boolean) => {
    openCategoryManager(adding);
    onClose();
  };

  return createPortal(
    <div
      ref={ref}
      className="tag-menu"
      role="dialog"
      aria-label="Category"
      style={{
        position: "fixed",
        left: pos?.left ?? anchor.left,
        top: pos?.top ?? anchor.bottom + 4,
        visibility: pos ? undefined : "hidden",
      }}
    >
      <div className="tag-menu-list">
        {knownCategories().map((c) => {
          const on = current === c;
          return (
            <button
              key={c}
              type="button"
              className={on ? "tag-menu-item on" : "tag-menu-item"}
              aria-pressed={on}
              // The category is what the map goes by: the colour the node takes
              // and the group it is drawn with.
              title={on ? "The map groups this conversation by this category" : undefined}
              onClick={() => pick(c)}
            >
              <span className="tag-menu-check" aria-hidden="true">
                {on && <IconCheck />}
              </span>
              <i className="tag-dot" style={{ background: labelColor(c) }} aria-hidden="true" />
              {c}
            </button>
          );
        })}
      </div>
      <div className="tag-menu-foot">
        <button
          className="tag-menu-new"
          type="button"
          data-tip="Only when no category fits — new categories are discouraged"
          onClick={() => manage(true)}
        >
          <IconPlus />
          New category
        </button>
        <button
          className="tag-menu-new tag-menu-edit"
          type="button"
          data-tip="Rename, re-describe or delete categories"
          onClick={() => manage(false)}
        >
          <IconPencil />
          Edit
        </button>
      </div>
    </div>,
    document.body,
  );
}
