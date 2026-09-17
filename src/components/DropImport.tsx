import { useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import ImportBatches from "./ImportBatches";
import { describeOrigins, importPaths, intakeState, onIntake, scanImport, setIntake } from "../lib/intake";

/**
 * Drop anything on the window. While files hover, what they hold is already
 * being worked out; letting go imports it. A running import shows its progress
 * in the same place.
 */
export default function DropImport() {
  const [s, setS] = useState(intakeState());
  useEffect(() => onIntake(setS), []);

  useEffect(() => {
    let scanFor = "";
    let webview;
    try {
      webview = getCurrentWebview();
    } catch {
      // Not inside Tauri (a browser harness): nothing can be dropped.
      return;
    }
    const p = webview.onDragDropEvent((e) => {
      const ev = e.payload;
      if (ev.type === "enter") {
        // Internal drags (the panel buttons) carry no paths.
        if (!ev.paths.length) return;
        const key = ev.paths.join("\n");
        scanFor = key;
        setIntake({ hovering: true, preview: null });
        void scanImport(ev.paths)
          .then((preview) => {
            if (scanFor === key) setIntake({ preview });
          })
          .catch(() => {});
      } else if (ev.type === "leave") {
        scanFor = "";
        setIntake({ hovering: false, preview: null });
      } else if (ev.type === "drop") {
        scanFor = "";
        setIntake({ hovering: false, preview: null });
        void importPaths(ev.paths);
      }
    });
    return () => {
      void p.then((un) => un());
    };
  }, []);

  if (s.hovering) {
    return (
      <div className="drop-import" aria-live="polite">
        <div className="drop-card">
          <div className="drop-title">Drop here</div>
          <div className="drop-sub">
            {s.progress
              ? "An import is already running — wait for it to finish."
              : !s.preview
                ? "Looking at what this is…"
                : s.preview.total === 0
                  ? "Nothing in this can be imported."
                  : `${s.preview.total} to import — ${describeOrigins(s.preview.origins)}`}
          </div>
        </div>
      </div>
    );
  }
  if (s.progress) {
    const pct = s.progress.total ? (s.progress.done / s.progress.total) * 100 : 0;
    return (
      <div className="import-progress" aria-live="polite">
        <span>
          Importing{s.progress.total ? ` ${s.progress.done} of ${s.progress.total}` : "…"}
        </span>
        <span className="import-progress-bar">
          <span style={{ width: `${pct}%` }} />
        </span>
      </div>
    );
  }
  // Just finished: offer the batch a folder of its own, while it is still
  // obvious which conversations "these" are.
  if (s.justImported) {
    return (
      <div className="import-progress import-done" aria-live="polite">
        <ImportBatches only={s.justImported} onDismiss={() => setIntake({ justImported: null })} />
      </div>
    );
  }
  return null;
}
