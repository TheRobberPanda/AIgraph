import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  MAX_CATEGORIES,
  forgetTagEverywhere,
  knownTags,
  onTagsChanged,
  setTags,
  singleWord,
  tagListOf,
  tags,
  toggleTag,
} from "../lib/tags";
import { categoryColor } from "../lib/categories";
import { setSessionTags } from "../lib/chat";
import { IconCheck, IconPlus, IconTrash } from "./Icons";

export default function TagPicker({
  sessionId,
  anchor,
  onClose,
}: {
  sessionId: number;
  anchor: DOMRect;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  /** Every category the conversation wears, primary first. Clicking one wears
   *  it, clicking it again takes it off: a conversation can be about more than
   *  one thing, and the first one picked is the one the map goes by. */
  const [current, setCurrent] = useState<string[]>(() => tagListOf(sessionId));
  const [adding, setAdding] = useState(false);
  const [value, setValue] = useState("");
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);
  /** Deleting a category takes it off every conversation wearing it. The
   *  trash button arms it, because arming is the confirmation the second
   *  click would otherwise be: armed, one click on a category deletes it
   *  everywhere, and clicking the trash again puts the menu back to picking.
   *  A click that only pointed at a category, wanting a double click to
   *  finish, never landed — and the hint explaining it covered the very rows
   *  it was talking about. */
  const [armed, setArmed] = useState(false);

  useEffect(() => onTagsChanged(() => setCurrent(tagListOf(sessionId))), [sessionId]);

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
    // measured before that grew past the window's right edge — the delete
    // button went off the screen with it and nothing could be deleted.
    const left = Math.min(Math.max(margin, anchor.left), window.innerWidth - box.width - margin);
    const below = anchor.bottom + 4;
    const top =
      below + box.height + margin <= window.innerHeight
        ? below
        : Math.max(margin, anchor.top - box.height - 4);
    setPos({ left, top });
  }, [anchor, adding, armed]);

  /** Wear it, or take it off — and the whole list goes to the store, which
   *  cannot tell an added category from a removed one. */
  const pick = (tag: string) => {
    const next = toggleTag(sessionId, tag);
    void setSessionTags(sessionId, next);
  };

  /** Takes the category off every conversation wearing it, in the cache the
   *  menu lists from and in the store behind it. */
  const removeCategory = (tag: string) => {
    // Read before the change: afterwards there is nothing left to say which
    // conversations wore it, and each of them has to be told its own new list.
    const had = Object.entries(tags())
      .filter(([, list]) => list.includes(tag))
      .map(([id]) => Number(id));
    forgetTagEverywhere(tag);
    for (const id of had) void setSessionTags(id, tagListOf(id));
  };

  const add = () => {
    // One word is the rule the whole cache is built on, and the box already
    // refuses whitespace: this is the same value the store will keep.
    const clean = singleWord(value);
    if (!clean) return;
    const next = current.includes(clean) ? current : [...current, clean];
    const stored = setTags(sessionId, next);
    void setSessionTags(sessionId, stored);
    setValue("");
    setAdding(false);
  };

  // Only a single word is a valid tag, so the new-tag box refuses whitespace
  // before it is ever typed.
  const onNewTag = useCallback((raw: string) => setValue(raw.replace(/\s+/g, "").toLowerCase()), []);

  const full = current.length >= MAX_CATEGORIES;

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
        {knownTags().map((t) => {
          const at = current.indexOf(t);
          const on = at >= 0;
          return (
            <button
              key={t}
              type="button"
              className={
                (on ? "tag-menu-item on" : "tag-menu-item") + (armed ? " tag-menu-item-armed" : "")
              }
              aria-pressed={on}
              // The first one picked is what the map goes by: the colour the
              // node takes and the group it is drawn with.
              title={at === 0 ? "The map groups this conversation with this one" : undefined}
              onClick={() => {
                // Armed, the click that would pick is the click that deletes:
                // one gesture, and the trash is still right there to back out.
                if (armed) removeCategory(t);
                else pick(t);
              }}
            >
              <span className="tag-menu-check" aria-hidden="true">
                {on && <IconCheck />}
              </span>
              <i className="tag-dot" style={{ background: categoryColor(t) }} aria-hidden="true" />
              {t}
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
            onChange={(e) => onNewTag(e.target.value)}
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
            data-tip={
              full
                ? `A conversation holds ${MAX_CATEGORIES} categories — take one off first`
                : "Only when no category fits — new categories are discouraged"
            }
            disabled={full}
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
