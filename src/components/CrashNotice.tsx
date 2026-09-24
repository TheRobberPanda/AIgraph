import { useEffect } from "react";
import { openPath } from "@tauri-apps/plugin-opener";
import { onEscapeLayer } from "../lib/escape";

/**
 * The last run closed without shutting down.
 *
 * Said in the window rather than as an OS dialog — the same words, with the
 * same offer to open the folder, and a third answer for anyone who would
 * rather not be told again.
 */
export default function CrashNotice({
  folder,
  onClose,
  onDismissForever,
}: {
  /** Where every conversation is kept as a plain file. */
  folder: string;
  onClose: () => void;
  /** Close, and stop showing this at the next launch. */
  onDismissForever: () => void;
}) {
  useEffect(() => onEscapeLayer(onClose), [onClose]);

  return (
    <div className="modal-overlay clear" onClick={onClose}>
      <div
        className="modal crash-notice"
        role="alertdialog"
        aria-label="AIgraph closed unexpectedly"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 className="crash-notice-title">AIgraph closed unexpectedly</h2>
        <p>
          The app did not get to close properly last time. Every conversation is
          saved as it happens, in:
        </p>
        <p className="crash-notice-path">{folder}</p>
        <p>Anything still open has also been filed with your conversations.</p>
        <div className="modal-actions">
          <button className="btn" onClick={onDismissForever}>
            Don't show again
          </button>
          <button
            className="btn on"
            autoFocus
            onClick={() => {
              void openPath(folder);
              onClose();
            }}
          >
            Open folder
          </button>
          <button className="btn" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
