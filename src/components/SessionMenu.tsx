import { deleteSession, setSessionArchived, type SessionSummary } from "../lib/chat";
import { reextractSession } from "../lib/ideas";
import type { ContextMenuItem } from "./ContextMenu";

/** What the menu just did, for callers that have to react differently. */
export type SessionChange = "read" | "archived" | "deleted";

/**
 * The actions a conversation has, wherever it is right-clicked.
 *
 * The rail was the only place with them for a while, so opening one meant
 * losing the way to rename, move or file it — the same object with a different
 * set of verbs depending on where you were looking at it from. One list,
 * shared, so the two cannot drift apart.
 */
export function sessionMenuItems({
  session,
  onRename,
  onMove,
  onChanged,
  onError,
  onDelete,
}: {
  session: SessionSummary;
  /** Start renaming in place, with the current name to edit. */
  onRename: (sessionId: number, current: string) => void;
  onMove: (sessionId: number) => void;
  onChanged: (change: SessionChange) => void;
  onError: (message: string) => void;
  /** Take over deleting, e.g. to hold it back behind a restore notice. */
  onDelete?: (sessionId: number) => void;
}): ContextMenuItem[] {
  const fail = (e: unknown) => onError(String(e));
  return [
    {
      label: "Rename",
      group: "work",
      onSelect: () => onRename(session.id, session.title || session.opening),
    },
    {
      // Put it back in the digest for a full re-read, useful when the
      // extraction prompt has changed or a read went badly. Nothing is cleared
      // now: its ideas stay exactly as they are until the new read succeeds,
      // and the reading starts when the queue is run.
      label: "Read it again",
      group: "work",
      onSelect: () => void reextractSession(session.id).then(() => onChanged("read")).catch(fail),
    },
    {
      label: session.archived ? "Unarchive" : "Archive",
      group: "file",
      confirm: session.archived ? undefined : "Yes, archive it",
      onSelect: () =>
        void setSessionArchived(session.id, !session.archived)
          .then(() => onChanged("archived"))
          .catch(fail),
    },
    {
      // File it in another folder, or a new one made on the spot.
      label: "Move to folder…",
      group: "file",
      onSelect: () => onMove(session.id),
    },
    {
      label: "Delete",
      group: "danger",
      danger: true,
      // With a restore notice to catch a slip, asking first is one step too many.
      confirm: onDelete ? undefined : "Yes, delete it",
      onSelect: () =>
        onDelete
          ? onDelete(session.id)
          : void deleteSession(session.id).then(() => onChanged("deleted")).catch(fail),
    },
  ];
}
