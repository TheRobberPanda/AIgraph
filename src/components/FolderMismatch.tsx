import { useEffect } from "react";
import { onEscapeLayer } from "../lib/escape";
import { folderColor, type ForeignReference } from "../lib/folders";
import { t, useLang } from "../lib/i18n";
import FolderMark from "./FolderMark";

/**
 * Asked before filing when the conversation points back at ideas the folder it
 * is about to go into does not hold.
 *
 * A conversation begun in one folder and carried on in another still recalls
 * the first, because the titles it was shown came from there. Filing it in the
 * second would leave those connections behind, in a folder the ideas are not
 * in. Rather than refuse, this says so and offers the folder to switch to —
 * along with filing here anyway, for when the move was deliberate.
 */
export default function FolderMismatch({
  folders,
  here,
  onFileHere,
  onFileIn,
  onCancel,
}: {
  /** The folders holding the referenced ideas, most-referenced first. */
  folders: ForeignReference[];
  /** The folder it would otherwise be filed into. */
  here: string;
  onFileHere: () => void;
  onFileIn: (folderId: number) => void;
  onCancel: () => void;
}) {
  useLang();
  useEffect(() => onEscapeLayer(onCancel), [onCancel]);

  return (
    <div className="modal-overlay clear" onClick={onCancel}>
      <div className="modal folder-mismatch" onClick={(e) => e.stopPropagation()}>
        <h2 className="section">{t("chat_foreign_title")}</h2>
        <p className="blurb">{t("chat_foreign_note", { folder: here })}</p>
        <ul className="folder-list">
          {folders.map((f) => (
            <li key={f.folder_id}>
              <button
                className="folder-row"
                style={{ "--folder-color": folderColor(f.name) } as React.CSSProperties}
                onClick={() => onFileIn(f.folder_id)}
              >
                <FolderMark name={f.name} id={f.folder_id} />
                <span className="folder-name">{f.name}</span>
                <span className="row-meta">
                  {f.count === 1
                    ? t("chat_foreign_one")
                    : t("chat_foreign_count", { n: f.count })}
                </span>
              </button>
            </li>
          ))}
        </ul>
        <div className="modal-actions">
          <button className="btn" onClick={onCancel}>
            {t("cancel")}
          </button>
          <button className="btn on" onClick={onFileHere}>
            {t("chat_foreign_here", { folder: here })}
          </button>
        </div>
      </div>
    </div>
  );
}
