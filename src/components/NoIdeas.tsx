import { useState } from "react";
import { deleteSession, setSessionArchived, type SessionSummary } from "../lib/chat";
import { longDate } from "../lib/format";
import Sheet from "./Sheet";
import Confirm from "./Confirm";
import { IconArchive, IconClose, IconTrash } from "./Icons";
import { t, useLang } from "../lib/i18n";

/**
 * The conversations here that produced nothing, listed rather than swept.
 *
 * The rail's "no ideas" used to be a single bulk delete behind a confirmation,
 * which asked you to trust a count. A conversation with no ideas is not
 * necessarily worthless — it may only have been read badly — so the list opens
 * instead: each one can be read back, archived out of the way, or deleted, and
 * the two sweeps are still here for when the count really is clutter.
 */
export default function NoIdeas({
  sessions,
  archived,
  onOpen,
  onChanged,
  onClose,
}: {
  /** Those with no ideas, already filtered by the rail. */
  sessions: SessionSummary[];
  /** The rail is showing archived ones, so these cannot be archived again. */
  archived: boolean;
  /** Read one whole, in the rail's own file sheet. */
  onOpen: (sessionId: number) => void;
  /** One has been archived or deleted: the rail reads its list again. */
  onChanged: () => void;
  onClose: () => void;
}) {
  useLang();
  const [error, setError] = useState<string | null>(null);
  /** A sweep of the whole list, waiting on confirmation. */
  const [sweep, setSweep] = useState<"archive" | "delete" | null>(null);
  /** Ids already dealt with, so the row goes quiet before the list is reread. */
  const [done, setDone] = useState<Set<number>>(new Set());

  const left = sessions.filter((s) => !done.has(s.id));

  async function act(s: SessionSummary, what: "archive" | "delete") {
    try {
      if (what === "archive") await setSessionArchived(s.id, true);
      else await deleteSession(s.id);
      setDone((d) => new Set(d).add(s.id));
      onChanged();
    } catch (e) {
      setError(String(e));
    }
  }

  async function sweepAll(what: "archive" | "delete") {
    setSweep(null);
    try {
      for (const s of left) {
        if (what === "archive") await setSessionArchived(s.id, true);
        else await deleteSession(s.id);
      }
      setDone(new Set(sessions.map((s) => s.id)));
      onChanged();
      onClose();
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <Sheet size="mid" onClose={onClose}>
      <div className="no-ideas">
        <div className="sheet-head">
          <h2 className="sheet-title">{t("no_ideas_title", { n: left.length })}</h2>
          <button className="icon-btn" data-tip={t("close")} onClick={onClose}>
            <IconClose />
          </button>
        </div>

        {error && <p className="error">{error}</p>}

        <p className="muted no-ideas-note">{t("no_ideas_note")}</p>

        {left.length === 0 ? (
          <p className="empty">{t("no_ideas_empty")}</p>
        ) : (
          <>
            <ul className="no-ideas-list">
              {left.map((s) => (
                <li key={s.id} className="no-ideas-item">
                  <button
                    className="rail-row"
                    data-tip={t("rail_open_tip")}
                    onClick={() => onOpen(s.id)}
                  >
                    <span className="rail-name">
                      {s.title || s.opening || t("rail_untitled", { n: s.id })}
                    </span>
                    <span className="rail-meta">
                      {s.started_at ? longDate(s.started_at) : ""} ·{" "}
                      {t("rail_turns", { n: s.turn_count })}
                    </span>
                  </button>
                  {!archived && (
                    <button
                      className="icon-btn"
                      data-tip={t("no_ideas_archive_tip")}
                      aria-label={t("no_ideas_archive")}
                      onClick={() => void act(s, "archive")}
                    >
                      <IconArchive />
                    </button>
                  )}
                  <button
                    className="icon-btn quiet-danger"
                    data-tip={t("no_ideas_delete_tip")}
                    aria-label={t("delete")}
                    onClick={() => void act(s, "delete")}
                  >
                    <IconTrash />
                  </button>
                </li>
              ))}
            </ul>

            <div className="row no-ideas-bar">
              {!archived && (
                <button className="btn" onClick={() => setSweep("archive")}>
                  <IconArchive />
                  {t("no_ideas_archive_all", { n: left.length })}
                </button>
              )}
              <button className="btn quiet-danger" onClick={() => setSweep("delete")}>
                <IconTrash />
                {t("no_ideas_delete_all", { n: left.length })}
              </button>
            </div>
          </>
        )}
      </div>

      {sweep && (
        <Confirm
          title={
            sweep === "archive"
              ? t("no_ideas_confirm_archive", { n: left.length })
              : t("no_ideas_confirm_delete", { n: left.length })
          }
          danger={sweep === "delete"}
          onConfirm={() => void sweepAll(sweep)}
          onCancel={() => setSweep(null)}
        />
      )}
    </Sheet>
  );
}
