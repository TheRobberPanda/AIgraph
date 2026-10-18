import { useCallback, useEffect, useRef, useState } from "react";
import {
  decideReview,
  listMerges,
  listReview,
  onReviewChanged,
  parseVotes,
  sweepEngine,
  undoMerge,
  type MergeItem,
  type ReviewItem,
  type Vote,
} from "../lib/review";
import { currentFolder, folderColor, listFolders, ROOT_FOLDER } from "../lib/folders";
import { longDate } from "../lib/format";
import FolderMark from "./FolderMark";
import FolderPicker from "./FolderPicker";
import Sheet from "./Sheet";

/** What each kind of pair is really asking. */
const KIND_LABEL: Record<ReviewItem["kind"], string> = {
  duplicate: "Said twice?",
  refines: "Said more precisely?",
  contradicts: "Can't both be true?",
};

/** What a judge is, in words rather than its id. A swapped read is named
 *  apart so its agreement with the first one is not read as two judges. */
const JUDGE: Record<Vote["judge"], string> = {
  llm: "language model",
  llm_swapped: "language model, sides swapped",
  nli: "local check",
};

/** How the judges saw it, on one line. A verdict without a confidence — the
 *  local check's — is left bare rather than rounded to a false "0%". */
function judged(votes: Vote[]): string {
  return votes
    .map((v) => {
      const pct = v.confidence > 0 ? ` ${Math.round(v.confidence * 100)}%` : "";
      return `${JUDGE[v.judge] ?? v.judge}: ${v.verdict}${pct}`;
    })
    .join(" · ");
}

function acceptLabel(kind: ReviewItem["kind"]): string {
  return kind === "contradicts" ? "Mark as contradiction" : "Merge";
}

function rejectLabel(kind: ReviewItem["kind"]): string {
  return kind === "contradicts" ? "Not a contradiction" : "Keep apart";
}

/** One claim, with the name above it when that name adds anything. */
function Side({ title, claim }: { title: string; claim: string }) {
  const named = title.trim() && title.trim() !== claim.trim();
  return (
    <div className="review-side">
      {named && <strong>{title}</strong>}
      <span>{claim}</span>
    </div>
  );
}

/**
 * What the reconciliation engine would not settle alone.
 *
 * Possible repeats, refinements and contradictions wait here until a person
 * says what to do with them. Merges the engine did make on its own are listed
 * underneath, each one still takeable-back, so an over-eager fold is a click
 * to undo rather than something lost.
 */
export default function Review({ onClose }: { onClose: () => void }) {
  const [items, setItems] = useState<ReviewItem[] | null>(null);
  const [merges, setMerges] = useState<MergeItem[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** The card whose call is running, so both its buttons can sit disabled. */
  const [busy, setBusy] = useState<string | null>(null);
  const [sweeping, setSweeping] = useState(false);
  /** Which folder the re-check runs on. Picked here, not in Settings: the
   *  list below is not filtered, so the scope is only about what to read. */
  const [folderId, setFolderId] = useState<number>(ROOT_FOLDER);
  const [folderName, setFolderName] = useState("Root");
  const [picking, setPicking] = useState(false);
  /** Where the folder button is, so the picker can grow from it. */
  const [anchor, setAnchor] = useState<{ x: number; y: number; w: number } | null>(null);

  const refresh = useCallback(() => {
    // A re-check reports its changes as events; the first of those is how the
    // notice below stops saying it is still going.
    setSweeping(false);
    listReview().then(setItems).catch((e) => setError(String(e)));
    listMerges().then(setMerges).catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    refresh();
    const p = onReviewChanged(refresh);
    return () => {
      void p.then((un) => un());
    };
  }, [refresh]);

  // The folder this re-check defaults to is the one being worked in.
  useEffect(() => {
    void currentFolder().then(setFolderId).catch(() => {});
  }, []);

  useEffect(() => {
    void listFolders()
      .then((fs) => setFolderName(fs.find((f) => f.id === folderId)?.name ?? "Root"))
      .catch(() => {});
  }, [folderId, picking]);

  async function decide(item: ReviewItem, accept: boolean) {
    setBusy(`review-${item.id}`);
    try {
      await decideReview(item.id, accept);
    } catch (e) {
      setError(String(e));
    }
    setBusy(null);
    refresh();
  }

  async function undo(merge: MergeItem) {
    setBusy(`merge-${merge.id}`);
    try {
      await undoMerge(merge.id);
    } catch (e) {
      setError(String(e));
    }
    setBusy(null);
    refresh();
  }

  /** Raise the folder picker from the button it belongs to. */
  function openPicker(e: React.MouseEvent<HTMLButtonElement>) {
    const r = e.currentTarget.getBoundingClientRect();
    setAnchor({ x: r.left, y: r.top, w: r.width });
    setPicking(true);
  }

  // A long re-check says so until it reports a change or the notice times out.
  const sweepTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(sweepTimer.current), []);

  function startSweep() {
    setSweeping(true);
    void sweepEngine(true, folderId).catch((e) => setError(String(e)));
    window.clearTimeout(sweepTimer.current);
    sweepTimer.current = window.setTimeout(() => setSweeping(false), 60_000);
  }

  const loading = items === null;

  return (
    <>
      <Sheet onClose={onClose}>
        <div className="pane-inner">
        <header className="head">
          <button className="btn" onClick={onClose}>
            Back
          </button>
          <h1>Review</h1>
          <span className="muted">
            {loading
              ? "Loading…"
              : items.length === 0
                ? "Nothing waiting"
                : `${items.length} waiting`}
          </span>
          <span className="head-end">
            {sweeping ? (
              <span className="muted">Checking {folderName} in the background…</span>
            ) : (
              <>
                <button
                  className="folder-banner compact"
                  style={{ "--folder-color": folderColor(folderName) } as React.CSSProperties}
                  onClick={openPicker}
                >
                  <FolderMark name={folderName} id={folderId} size={20} />
                  <span className="folder-banner-text">
                    <span className="folder-banner-label">Re-check</span>
                    <span className="folder-banner-name">{folderName}</span>
                  </span>
                </button>
                <button className="btn" onClick={startSweep}>
                  Re-check
                </button>
              </>
            )}
          </span>
        </header>

        {error && <p className="error">{error}</p>}

        <h2 className="section">Waiting on you</h2>
        {!loading && items.length === 0 ? (
          <p className="muted">
            Nothing waiting. Possible repeats and contradictions the engine
            isn't sure about land here.
          </p>
        ) : (
          items?.map((item) => {
            const votes = parseVotes(item.votes);
            const line = judged(votes);
            return (
              <div key={item.id} className="review-card">
                <div className="row">
                  <strong>{KIND_LABEL[item.kind]}</strong>
                  <span className="muted">{Math.round(item.confidence * 100)}%</span>
                </div>

                <div className="review-pair">
                  <Side title={item.title_a} claim={item.claim_a} />
                  <Side title={item.title_b} claim={item.claim_b} />
                </div>

                {item.reason && <p className="muted">{item.reason}</p>}

                {item.kind === "refines" && item.merged_claim && (
                  <p className="muted">
                    <em>Would read: {item.merged_claim}</em>
                  </p>
                )}

                {line && <p className="muted">How it was judged: {line}</p>}

                <div className="review-actions">
                  <button
                    className="btn on"
                    disabled={busy === `review-${item.id}`}
                    onClick={() => void decide(item, true)}
                  >
                    {acceptLabel(item.kind)}
                  </button>
                  <button
                    className="btn"
                    disabled={busy === `review-${item.id}`}
                    onClick={() => void decide(item, false)}
                  >
                    {rejectLabel(item.kind)}
                  </button>
                </div>
              </div>
            );
          })
        )}

        {merges && merges.length > 0 && (
          <>
            <h2 className="section">Recent merges</h2>
            <p className="muted">
              Merges the engine made on its own, and ones you accepted. Undo
              puts the idea back as its own.
            </p>
            {merges.map((merge) => (
              <div key={merge.id} className="review-card">
                <div className="row">
                  <strong>{merge.kept_claim}</strong>
                </div>
                <p className="muted">← {merge.claim}</p>
                <div className="review-actions">
                  <span className="muted">
                    {merge.verdict} · {longDate(merge.created_at)}
                  </span>
                  <button
                    className="btn"
                    disabled={busy === `merge-${merge.id}`}
                    onClick={() => void undo(merge)}
                  >
                    Undo
                  </button>
                </div>
              </div>
            ))}
          </>
        )}
        </div>
      </Sheet>

      {picking && (
        <FolderPicker
          current={folderId}
          anchor={anchor}
          color={folderColor(folderName)}
          onPick={(id) => setFolderId(id)}
          onClose={() => {
            setPicking(false);
            setAnchor(null);
          }}
        />
      )}
    </>
  );
}
