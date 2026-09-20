import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { knownTags, onTagsChanged, setTag, tagOf } from "../lib/tags";
import { setSessionTag } from "../lib/chat";
import { IconCheck, IconPlus } from "./Icons";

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
  const [current, setCurrent] = useState(() => tagOf(sessionId));
  const [adding, setAdding] = useState(false);
  const [value, setValue] = useState("");
  const [pos, setPos] = useState<{ left: number; top: number } | null>(null);

  useEffect(() => onTagsChanged(() => setCurrent(tagOf(sessionId))), [sessionId]);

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
    const left = Math.min(Math.max(margin, anchor.left), window.innerWidth - box.width - margin);
    const below = anchor.bottom + 4;
    const top =
      below + box.height + margin <= window.innerHeight
        ? below
        : Math.max(margin, anchor.top - box.height - 4);
    setPos({ left, top });
  }, [anchor, adding]);

  const pick = (tag: string) => {
    const stored = setTag(sessionId, tag === current ? "" : tag);
    void setSessionTag(sessionId, stored);
  };

  const add = () => {
    const clean = value.trim();
    if (!clean) return;
    const stored = setTag(sessionId, clean);
    void setSessionTag(sessionId, stored);
    setValue("");
    setAdding(false);
  };

  return createPortal(
    <div
      ref={ref}
      className="tag-menu"
      role="dialog"
      aria-label="Tag"
      style={{
        position: "fixed",
        left: pos?.left ?? anchor.left,
        top: pos?.top ?? anchor.bottom + 4,
        visibility: pos ? undefined : "hidden",
      }}
    >
      <div className="tag-menu-list">
        {knownTags().map((t) => {
          const on = t === current;
          return (
            <button
              key={t}
              type="button"
              className={on ? "tag-menu-item on" : "tag-menu-item"}
              aria-pressed={on}
              onClick={() => pick(t)}
            >
              <span className="tag-menu-check" aria-hidden="true">
                {on && <IconCheck />}
              </span>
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
            placeholder="new tag"
            onChange={(e) => setValue(e.target.value)}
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
        <button className="tag-menu-new" type="button" onClick={() => setAdding(true)}>
          <IconPlus />
          New tag
        </button>
      )}
    </div>,
    document.body,
  );
}
