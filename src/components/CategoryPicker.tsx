import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  categoryOf,
  forgetCategoryEverywhere,
  knownCategories,
  onCategoriesChanged,
  setCategory,
  singleWord,
  toggleCategory,
  categories,
} from "../lib/categories";
import { labelColor } from "../lib/labels";
import { setSessionCategory } from "../lib/chat";
import { IconCheck, IconPlus, IconTrash } from "./Icons";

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
  const [adding, setAdding] = useState(false);
  const [value, setValue] = useState("");
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  /** Deleting a category takes it off every conversation wearing it. The
   *  trash button arms it, because arming is the confirmation the second
   *  click would otherwise be: armed, one click on a category deletes it
   *  everywhere, and clicking the trash again puts the menu back to picking. */
  const [armed, setArmed] = useState(false);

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
    // Placed from the menu's own measured box, and re-measured whenever the
    // box changes: arming the trash adds a word to the foot row, and a menu
    // measured before that grew past the window's right edge.
    const left = Math.min(Math.max(margin, anchor.left), window.innerWidth - box.width - margin);
    const below = anchor.bottom + 4;
    const top =
      below + box.height + margin <= window.innerHeight
        ? below
        : Math.max(margin, anchor.top - box.height - 4);
    setPos({ left, top });
  }, [anchor, adding, armed]);

  /** Wear it, or take it off — and the category goes to the store, which locks
   *  it against the app's own guesses. */
  const pick = (category: string) => {
    const stored = toggleCategory(sessionId, category);
    void setSessionCategory(sessionId, stored);
  };

  /** Takes the category off every conversation wearing it, in the cache the
   *  menu lists from and in the store behind it. */
  const removeCategory = (category: string) => {
    // Read before the change: afterwards there is nothing left to say which
    // conversations wore it, and each of them has to be told.
    const had = Object.entries(categories())
      .filter(([, c]) => c === category)
      .map(([id]) => Number(id));
    forgetCategoryEverywhere(category);
    for (const id of had) void setSessionCategory(id, "");
  };

  const add = () => {
    // One word is the rule the whole cache is built on, and the box already
    // refuses whitespace: this is the same value the store will keep.
    const clean = singleWord(value);
    if (!clean) return;
    const stored = setCategory(sessionId, clean);
    void setSessionCategory(sessionId, stored);
    setValue("");
    setAdding(false);
  };

  // Only a single word is a valid category, so the new-category box refuses
  // whitespace before it is ever typed.
  const onNewCategory = useCallback(
    (raw: string) => setValue(raw.replace(/\s+/g, "").toLowerCase()),
    [],
  );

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
              className={
                (on ? "tag-menu-item on" : "tag-menu-item") + (armed ? " tag-menu-item-armed" : "")
              }
              aria-pressed={on}
              // The category is what the map goes by: the colour the node takes
              // and the group it is drawn with.
              title={on ? "The map groups this conversation by this category" : undefined}
              onClick={() => {
                // Armed, the click that would pick is the click that deletes:
                // one gesture, and the trash is still right there to back out.
                if (armed) removeCategory(c);
                else pick(c);
              }}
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
      {adding ? (
        <div className="tag-menu-add">
          <input
            className="field"
            autoFocus
            value={value}
            placeholder="one word"
            onChange={(e) => onNewCategory(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") add();
              if (e.key === "Escape") {
                e.stopPropagation();
                setAdding(false);
                setValue("");
              }
            }}
          />
          <button className="btn btn-send" type="button" onClick={add}>
            Add
          </button>
        </div>
      ) : (
        <div className="tag-menu-foot">
          <button
            className="tag-menu-new"
            type="button"
            data-tip="Only when no category fits — new categories are discouraged"
            onClick={() => setAdding(true)}
          >
            <IconPlus />
            New category
          </button>
          <button
            type="button"
            className={armed ? "tag-menu-trash on" : "tag-menu-trash"}
            aria-pressed={armed}
            data-tip={
              armed ? "Click a category to delete it everywhere — click here again to stop" : "Delete a category from every conversation"
            }
            onClick={() => {
              setArmed((v) => !v);
            }}
          >
            <IconTrash />
            {armed ? "Deleting…" : ""}
          </button>
        </div>
      )}
    </div>,
    document.body,
  );
}
