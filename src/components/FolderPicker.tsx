import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { onEscapeLayer } from "../lib/escape";
import {
  createFolder,
  deleteFolder,
  folderColor,
  listFolders,
  folderMerges,
  mergeFolders,
  ROOT_FOLDER,
  type Folder,
} from "../lib/folders";
import FolderMark from "./FolderMark";
import { reextractAll } from "../lib/settings";
import { peep } from "../lib/helper";

/**
 * Choose where this stretch of thinking gets filed, or start a new folder.
 *
 * Opened from the composer, because the decision belongs at the moment of
 * talking rather than in a settings screen visited afterwards.
 */
export default function FolderPicker({
  current,
  onPick,
  onClose,
  anchor,
  color,
}: {
  current: number;
  onPick: (id: number) => void;
  onClose: () => void;
  /** When set, opens upward from the folder button instead of as a window over
   *  everything. Used from the chat's folder button. */
  anchor?: { x: number; y: number; w: number } | null;
  /** The anchored popup's folder colour, to wash its background in. */
  color?: string;
}) {
  const [folders, setFolders] = useState<Folder[]>([]);
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  // Only a press that started on the wash closes it; releasing a drag or a
  // text selection out there does not.
  const downOnWash = useRef(false);
  /** Deleting takes two clicks: the first arms it, the second does it. A
   *  folder is easy to hit by accident and there is no undo. */
  const [arming, setArming] = useState<number | null>(null);
  /**
   * Re-reading a folder, armed the same way deleting is.
   *
   * Here rather than in Settings because this is where folders are, and it is
   * the only screen that lists all of them — the point being to re-read *a*
   * folder, not just the one you happen to be in. Deliberately quiet: it can
   * take a very long time and it is almost never the answer.
   */
  const [rereading, setRereading] = useState<number | null>(null);
  /** The folder being merged into another, so the target can be chosen. */
  const [merging, setMerging] = useState<number | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const refresh = () => listFolders().then(setFolders).catch((e) => setError(String(e)));
  /** The popup's own element, to tell a click inside it from one outside. */
  const popRef = useRef<HTMLDivElement>(null);
  /** Where the blurred copy of the page behind goes. WebKitGTK has no
   *  backdrop-filter, so the frost is painted by hand: a still clone of the
   *  app, blurred, laid back exactly where the real page is. The popup is
   *  portalled next to it — fixed inside the popup lands elsewhere, and a
   *  filter on the same element as its move-transform is dropped. */
  const frostRef = useRef<HTMLDivElement>(null);
  /** Where the popup ended up on screen, so the frost matches its rectangle. */
  const [frost, setFrost] = useState<{ x: number; y: number; w: number; h: number } | null>(null);

  useEffect(() => {
    if (!anchor || !popRef.current) return;
    const r = popRef.current.getBoundingClientRect();
    if (!(frost && frost.x === r.left && frost.y === r.top && frost.w === r.width && frost.h === r.height)) {
      setFrost({ x: r.left, y: r.top, w: r.width, h: r.height });
    }
    if (!frostRef.current || frostRef.current.hasChildNodes()) return;
    const src = document.querySelector("main.app, .app") ?? document.body;
    const copy = src.cloneNode(true) as HTMLElement;
    copy.querySelectorAll(".folder-pop").forEach((n) => n.remove());
    // cloneNode does not copy scroll positions; the copy would show every
    // scrolled region from the top.
    const walk: [Node, Node][] = [[src, copy]];
    while (walk.length) {
      const [a, b] = walk.pop()!;
      if (a instanceof HTMLElement && b instanceof HTMLElement) {
        b.scrollTop = a.scrollTop;
        b.scrollLeft = a.scrollLeft;
      }
      const ca = a.childNodes;
      const cb = b.childNodes;
      for (let i = 0; i < Math.min(ca.length, cb.length); i++) walk.push([ca[i], cb[i]]);
    }
    frostRef.current.replaceChildren(copy);
  }, [anchor, frost, folders, rereading, merging, note, error]);

  useEffect(() => {
    void refresh();
  }, []);

  useEffect(() => onEscapeLayer(onClose), [onClose]);

  // Popped up from the chat's folder button: a tap anywhere else lets it go.
  useEffect(() => {
    if (!anchor) return;
    const onDown = (e: MouseEvent) => {
      const root = popRef.current;
      if (root && !root.contains(e.target as Node)) onClose();
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [anchor, onClose]);

  async function doMerge(from: number, into: number) {
    setMerging(null);
    try {
      await mergeFolders(from, into);
      await refresh();
      const last = (await folderMerges().catch(() => []))[0];
      if (last) peep("Need to undo that merge?", [{ do: "unmerge_folders", merge_id: last.id, name: last.from_name }]);
      // Standing in the folder that just went away: follow its contents.
      if (current === from) onPick(into);
    } catch (err) {
      setError(String(err));
    }
  }

  async function add(e: React.FormEvent) {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) return;
    try {
      const id = await createFolder(trimmed);
      setName("");
      await refresh();
      onPick(id);
    } catch (err) {
      setError(String(err));
    }
  }

  const body = (
    <>
      <h2 className="section">File this conversation in</h2>

      {error && <p className="error">{error}</p>}

        <ul className="folder-list">
          {folders.map((f) => (
            <li key={f.id}>
              <button
                className={[
                  "folder-row",
                  f.id === current && "on",
                  merging === f.id && "merge-source",
                  merging !== null && merging !== f.id && "merge-target",
                ]
                  .filter(Boolean)
                  .join(" ")}
                style={{ "--folder-color": folderColor(f.name) } as React.CSSProperties}
                data-tip={
                  merging === f.id
                    ? "Click another folder to merge into it — or here to cancel"
                    : merging !== null
                      ? `Merge into ${f.name}`
                      : undefined
                }
                onClick={() => {
                  // Mid-merge, rows are targets: the next click says where
                  // the picked-up folder goes, and itself puts it back.
                  if (merging !== null) {
                    if (merging === f.id) setMerging(null);
                    else void doMerge(merging, f.id);
                    return;
                  }
                  onPick(f.id);
                  onClose();
                }}
              >
                <FolderMark name={f.name} id={f.id} />
                <span className="folder-name">{f.name}</span>
                <span className="row-meta">
                  {f.session_count} {f.session_count === 1 ? "conversation" : "conversations"}
                </span>
                {merging === f.id && (
                  <span className="merge-arrow" aria-hidden>
                    ↓
                  </span>
                )}
              </button>
              {rereading === f.id ? (
                <button
                  className="btn folder-remove armed"
                  onClick={() => {
                    setRereading(null);
                    reextractAll(f.id)
                      .then((n) =>
                        setNote(
                          `Queued ${n} conversation${n === 1 ? "" : "s"} in ${f.name} to be read again. Read starts when you press Read.`,
                        ),
                      )
                      .catch((e) => setError(String(e)));
                  }}
                  onMouseLeave={() => setRereading(null)}
                >
                  Re-read
                </button>
              ) : (
                <button
                  className="icon-btn folder-remove"
                  data-tip={`Read ${f.name} again from scratch — slow, and rarely needed`}
                  onClick={() => setRereading(f.id)}
                >
                  ↻
                </button>
              )}
              {f.id !== ROOT_FOLDER && (
                <button
                  className="icon-btn folder-remove"
                  data-tip={`Merge ${f.name} into another folder — nothing is deleted`}
                  onClick={() => setMerging((m) => (m === f.id ? null : f.id))}
                >
                  ⇄
                </button>
              )}
              {f.id !== ROOT_FOLDER &&
                (arming === f.id ? (
                  <button
                    className="btn folder-remove armed"
                    onClick={() => {
                      setArming(null);
                      void deleteFolder(f.id).then(refresh).catch((e) => setError(String(e)));
                    }}
                    onMouseLeave={() => setArming(null)}
                  >
                    Delete
                  </button>
                ) : (
                  <button
                    className="icon-btn folder-remove"
                    data-tip="Delete folder — its conversations go back to Root"
                    onClick={() => setArming(f.id)}
                  >
                    ×
                  </button>
                ))}
            </li>
          ))}
        </ul>

        {note && <p className="blurb">{note}</p>}

        <form className="row folder-new" onSubmit={add}>
          <input
            className="field"
            placeholder="New folder"
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
          <button className="btn" type="submit" disabled={!name.trim()}>
            Create
          </button>
        </form>

        <div className="modal-actions">
          <button className="btn" onClick={onClose}>
            Done
          </button>
        </div>
      </>
  );

  if (anchor) {
    // Attached to the folder button, growing upward from behind it, no wider
    // than the button it came from.
    return (
      <>
        <div
          ref={popRef}
          className="folder-pop"
          style={{
            left: anchor.x,
            width: anchor.w,
            bottom: `calc(100vh - ${anchor.y}px)`,
            ...(color ? { "--folder-color": color } : {}),
          } as React.CSSProperties}
        >
          <div className="folder-pop-body">{body}</div>
          <div className="folder-pop-tip" aria-hidden="true" />
        </div>
        {frost &&
          createPortal(
            <>
              <div
                className="folder-pop-frost"
                aria-hidden="true"
                style={{ left: frost.x, top: frost.y, width: frost.w, height: frost.h }}
              >
                <div
                  className="folder-pop-frost-copy"
                  style={{ transform: `translate(${-frost.x}px, ${-frost.y}px)` }}
                >
                  <div ref={frostRef} className="folder-pop-frost-blur" />
                </div>
              </div>
              <div
                className="folder-pop-tint"
                aria-hidden="true"
                // Portalled beside the popup, so it does not inherit the
                // popup's `--folder-color` — it carries its own, and without
                // it the wash falls back to the accent, not the folder.
                style={{
                  left: frost.x,
                  top: frost.y,
                  width: frost.w,
                  height: frost.h,
                  ...(color ? { "--folder-color": color } : {}),
                } as React.CSSProperties}
              />
            </>,
            document.body,
          )}
      </>
    );
  }

  return (
    <div
      className="modal-overlay"
      onMouseDown={(e) => { downOnWash.current = e.target === e.currentTarget; }}
      onClick={(e) => {
        if (e.target === e.currentTarget && downOnWash.current) onClose();
      }}
    >
      <div className="modal folder-modal" onClick={(e) => e.stopPropagation()}>
        {body}
      </div>
    </div>
  );
}
