import { useEffect, useState } from "react";
import { forgetImport, importBatches, onImportsChanged, updateImport, type ImportBatch } from "../lib/imports";
import { longDate } from "../lib/format";
import MoveTo from "./MoveTo";

/**
 * Past imports, one row each, each movable to a folder as a whole.
 *
 * `only` narrows it to one batch — the card shown right after an import.
 */
export default function ImportBatches({ only, onDismiss }: { only?: string; onDismiss?: () => void }) {
  const [list, setList] = useState<ImportBatch[]>(importBatches);
  const [moving, setMoving] = useState<ImportBatch | null>(null);
  useEffect(() => onImportsChanged(() => setList(importBatches())), []);

  const shown = only ? list.filter((b) => b.id === only) : list;
  if (!shown.length) {
    return only ? null : <p className="muted">Nothing imported yet.</p>;
  }

  return (
    <>
      <ul className="import-batches">
        {shown.map((b) => (
          <li key={b.id} className="import-batch">
            <span className="import-batch-main">
              <span>
                {b.sessionIds.length} imported{b.what ? ` — ${b.what}` : ""}
              </span>
              <span className="row-meta">
                {longDate(b.at)}
                {b.movedTo && ` · moved to ${b.movedTo}`}
              </span>
            </span>
            <button className="btn" onClick={() => setMoving(b)}>
              {only ? "Move them to a folder…" : "Move to folder…"}
            </button>
            {only ? (
              <button className="btn subtle" onClick={onDismiss}>
                Leave them here
              </button>
            ) : (
              <button
                className="btn subtle"
                data-tip="Forget this import. The conversations stay."
                onClick={() => forgetImport(b.id)}
              >
                Forget
              </button>
            )}
          </li>
        ))}
      </ul>
      {moving && (
        <MoveTo
          sessionIds={moving.sessionIds}
          title={`Move these ${moving.sessionIds.length} imported conversations to`}
          onDone={(f) => {
            updateImport(moving.id, { movedTo: f.name });
            onDismiss?.();
          }}
          onClose={() => setMoving(null)}
        />
      )}
    </>
  );
}
