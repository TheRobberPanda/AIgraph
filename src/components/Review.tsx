import { useCallback, useEffect, useMemo, useRef, useState } from "react";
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
import "../styles/review.css";

type Kind = ReviewItem["kind"];
type Filter = "all" | Kind;

/** What each kind of pair is really asking. */
const KIND_LABEL: Record<Kind, string> = {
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

const FILTERS: { key: Filter; label: string }[] = [
  { key: "all", label: "All" },
  { key: "duplicate", label: "Repeats" },
  { key: "refines", label: "Refinements" },
  { key: "contradicts", label: "Contradictions" },
];

function acceptLabel(kind: Kind): string {
  return kind === "contradicts" ? "Mark as contradiction" : "Merge";
}

function rejectLabel(kind: Kind): string {
  return kind === "contradicts" ? "Not a contradiction" : "Keep apart";
}

const pct = (n: number) => `${Math.round(n * 100)}%`;

/** A word with case and edge punctuation stripped, for comparing claims. */
const norm = (w: string) => w.toLowerCase().replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, "");

interface Part {
  text: string;
  diff: boolean;
}

/**
 * Split two claims into runs, marking words found in only one of them. When
 * more than 60% of either side differs the sentences are unrelated and
 * highlighting everything would be noise, so neither side is marked.
 */
export function diffClaims(a: string, b: string): [Part[], Part[]] {
  const split = (s: string) => s.split(/(\s+)/).filter((t) => t !== "");
  const ta = split(a);
  const tb = split(b);
  const words = (ts: string[]) => ts.filter((t) => norm(t) !== "");
  const setA = new Set(words(ta).map(norm));
  const setB = new Set(words(tb).map(norm));
  const mark = (ts: string[], other: Set<string>): Part[] =>
    ts.map((t) => ({ text: t, diff: norm(t) !== "" && !other.has(norm(t)) }));
  const pa = mark(ta, setB);
  const pb = mark(tb, setA);
  const ratio = (ps: Part[]) => {
    const w = ps.filter((p) => norm(p.text) !== "");
    return w.length ? w.filter((p) => p.diff).length / w.length : 0;
  };
  if (ratio(pa) > 0.6 || ratio(pb) > 0.6) {
    return [[{ text: a, diff: false }], [{ text: b, diff: false }]];
  }
  return [pa, pb];
}

function Marked({ parts }: { parts: Part[] }) {
  return (
    <>
      {parts.map((p, i) =>
        p.diff ? (
          <mark key={i} className="rv-diff">
            {p.text}
          </mark>
        ) : (
          <span key={i}>{p.text}</span>
        ),
      )}
    </>
  );
}

/** One claim, with the name above it when that name adds anything. */
function Side({
  label,
  title,
  claim,
  parts,
}: {
  label: string;
  title: string;
  claim: string;
  parts: Part[];
}) {
  const named = title.trim() && title.trim() !== claim.trim();
  return (
    <section className="rv-card" aria-label={`Idea ${label}`}>
      <span className="rv-card-label">{label}</span>
      {named && <strong className="rv-card-title">{title}</strong>}
      <p className="rv-card-claim">
        <Marked parts={parts} />
      </p>
    </section>
  );
}

function Glyph({ kind }: { kind: Kind }) {
  return <span className={`rv-glyph ${kind}`} aria-hidden="true" />;
}

/** Newest merge touching this pair, or null when none can be told apart. */
function findMerge(merges: MergeItem[], item: ReviewItem): MergeItem | null {
  const ids = new Set([item.idea_a, item.idea_b]);
  const hits = merges.filter(
    (m) => ids.has(m.kept_id) && m.absorbed_id !== null && ids.has(m.absorbed_id),
  );
  if (hits.length === 0) return null;
  return hits.reduce((best, m) =>
    m.created_at > best.created_at || (m.created_at === best.created_at && m.id > best.id) ? m : best,
  );
}

interface Toast {
  key: number;
  item: ReviewItem;
  /** Settles when the decide call has, so an undo never races it. */
  done: Promise<boolean>;
}

/**
 * What the reconciliation engine would not settle alone.
 *
 * Possible repeats, refinements and contradictions wait here until a person
 * says what to do with them, one pair at a time. Merges the engine made on its
 * own are listed under History, each one still takeable-back.
 */
export default function Review({ onClose }: { onClose: () => void }) {
  const [items, setItems] = useState<ReviewItem[] | null>(null);
  const [merges, setMerges] = useState<MergeItem[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<"waiting" | "history">("waiting");
  const [filter, setFilter] = useState<Filter>("all");
  const [selId, setSelId] = useState<number | null>(null);
  const [skipped, setSkipped] = useState<Set<number>>(() => new Set());
  const [toast, setToast] = useState<Toast | null>(null);
  const [busyMerge, setBusyMerge] = useState<number | null>(null);
  const [sweeping, setSweeping] = useState(false);
  /** Which folder the re-check runs on. */
  const [folderId, setFolderId] = useState<number>(ROOT_FOLDER);
  const [folderName, setFolderName] = useState("Root");
  const [picking, setPicking] = useState(false);
  const [anchor, setAnchor] = useState<{ x: number; y: number; w: number } | null>(null);

  /** Pairs whose decide call has not come back; a refresh must not bring them back. */
  const inflight = useRef<Set<number>>(new Set());
  const listRef = useRef<HTMLDivElement>(null);
  const toastKey = useRef(0);

  const refresh = useCallback(() => {
    setSweeping(false);
    listReview()
      .then((list) => setItems(list.filter((i) => !inflight.current.has(i.id))))
      .catch((e) => setError(String(e)));
    listMerges().then(setMerges).catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    refresh();
    const p = onReviewChanged(refresh);
    return () => {
      void p.then((un) => un());
    };
  }, [refresh]);

  useEffect(() => {
    void currentFolder().then(setFolderId).catch(() => {});
  }, []);

  useEffect(() => {
    void listFolders()
      .then((fs) => setFolderName(fs.find((f) => f.id === folderId)?.name ?? "Root"))
      .catch(() => {});
  }, [folderId, picking]);

  const counts = useMemo(() => {
    const c: Record<Filter, number> = { all: 0, duplicate: 0, refines: 0, contradicts: 0 };
    for (const i of items ?? []) {
      c.all++;
      c[i.kind]++;
    }
    return c;
  }, [items]);

  /** What the queue shows: filtered, most confident first, skipped last. */
  const ordered = useMemo(() => {
    const list = (items ?? []).filter((i) => filter === "all" || i.kind === filter);
    return list.sort((a, b) => {
      const sa = skipped.has(a.id) ? 1 : 0;
      const sb = skipped.has(b.id) ? 1 : 0;
      return sa - sb || b.confidence - a.confidence || a.id - b.id;
    });
  }, [items, filter, skipped]);

  const selIdx = Math.max(
    0,
    ordered.findIndex((i) => i.id === selId),
  );
  const sel: ReviewItem | undefined = ordered[selIdx];

  // Keep the selected row in view as the selection moves.
  useEffect(() => {
    if (sel === undefined) return;
    listRef.current
      ?.querySelector<HTMLElement>(`[data-id="${sel.id}"]`)
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [sel?.id, tab]);

  // The undo offer lapses after six seconds.
  useEffect(() => {
    if (!toast) return;
    const t = window.setTimeout(() => setToast((cur) => (cur?.key === toast.key ? null : cur)), 6000);
    return () => window.clearTimeout(t);
  }, [toast]);

  /** Settle the selected pair now and call the backend in the background. */
  function decide(item: ReviewItem, accept: boolean) {
    const next = ordered[selIdxOf(item) + 1] ?? ordered[selIdxOf(item) - 1];
    inflight.current.add(item.id);
    setItems((prev) => (prev ?? []).filter((i) => i.id !== item.id));
    setSelId(next?.id ?? null);
    setError(null);

    const call = decideReview(item.id, accept).then(
      () => {
        inflight.current.delete(item.id);
        refresh();
        return true;
      },
      (e) => {
        inflight.current.delete(item.id);
        // Put it back where it was and say why.
        setItems((prev) => ((prev ?? []).some((i) => i.id === item.id) ? prev : [...(prev ?? []), item]));
        setTab("waiting");
        setFilter("all");
        setSelId(item.id);
        setToast(null);
        setError(String(e));
        return false;
      },
    );

    if (accept && item.kind !== "contradicts") {
      setToast({ key: ++toastKey.current, item, done: call });
    }
  }

  function selIdxOf(item: ReviewItem): number {
    return ordered.findIndex((i) => i.id === item.id);
  }

  function skip(item: ReviewItem) {
    const next = ordered[selIdxOf(item) + 1] ?? ordered[0];
    setSkipped((s) => new Set(s).add(item.id));
    setSelId(next?.id ?? null);
  }

  function move(delta: number) {
    if (ordered.length === 0) return;
    const i = Math.min(ordered.length - 1, Math.max(0, selIdx + delta));
    setSelId(ordered[i].id);
  }

  async function undoToast() {
    const t = toast;
    if (!t) return;
    setToast(null);
    if (!(await t.done)) return;
    try {
      const hit = findMerge(await listMerges(), t.item);
      if (!hit) {
        setError("Couldn't tell which merge that was. Use the History tab to undo it.");
        return;
      }
      await undoMerge(hit.id);
    } catch (e) {
      setError(String(e));
    }
    refresh();
  }

  async function undoRow(merge: MergeItem) {
    setBusyMerge(merge.id);
    try {
      await undoMerge(merge.id);
    } catch (e) {
      setError(String(e));
    }
    setBusyMerge(null);
    refresh();
  }

  function openPicker(e: React.MouseEvent<HTMLButtonElement>) {
    const r = e.currentTarget.getBoundingClientRect();
    setAnchor({ x: r.left, y: r.top, w: r.width });
    setPicking(true);
  }

  const sweepTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(sweepTimer.current), []);

  function startSweep() {
    setSweeping(true);
    void sweepEngine(true, folderId).catch((e) => setError(String(e)));
    window.clearTimeout(sweepTimer.current);
    sweepTimer.current = window.setTimeout(() => setSweeping(false), 60_000);
  }

  // Keys. One listener, calling whatever the latest render left here.
  const keys = useRef<(e: KeyboardEvent) => void>(() => {});
  keys.current = (e) => {
    if (picking || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
    const t = e.target as HTMLElement | null;
    if (t && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName))) return;
    const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    const onButton = t?.tagName === "BUTTON";
    const stop = () => e.preventDefault();

    if (k === "h") {
      stop();
      setTab((v) => (v === "waiting" ? "history" : "waiting"));
      return;
    }
    if (k === "u" && toast) {
      stop();
      void undoToast();
      return;
    }
    if (tab !== "waiting") return;

    if (k === "j" || k === "ArrowDown") {
      stop();
      move(1);
    } else if (k === "k" || k === "ArrowUp") {
      stop();
      move(-1);
    } else if ((k === "a" || (k === "Enter" && !onButton)) && sel) {
      stop();
      decide(sel, true);
    } else if (k === "x" && sel) {
      stop();
      decide(sel, false);
    } else if (k === "s" && sel) {
      stop();
      skip(sel);
    } else if (k >= "1" && k <= "4") {
      const f = FILTERS[Number(k) - 1];
      if (counts[f.key] > 0) {
        stop();
        setFilter(f.key);
      }
    }
  };
  useEffect(() => {
    const f = (e: KeyboardEvent) => keys.current(e);
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, []);

  const loading = items === null;

  const recheck = sweeping ? (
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
  );

  function renderQueue() {
    return (
      <aside className="rv-queue" aria-label="Waiting pairs">
        <div className="rv-chips" role="group" aria-label="Filter by kind">
          {FILTERS.map((f, i) => (
            <button
              key={f.key}
              className={`rv-chip${filter === f.key ? " on" : ""}`}
              disabled={counts[f.key] === 0}
              aria-pressed={filter === f.key}
              title={`Show ${f.label.toLowerCase()} (${i + 1})`}
              onClick={() => setFilter(f.key)}
            >
              {f.label} <span className="rv-chip-n">{counts[f.key]}</span>
            </button>
          ))}
        </div>

        <div
          ref={listRef}
          className="rv-list"
          role="listbox"
          aria-label="Pairs waiting on you"
          aria-orientation="vertical"
          tabIndex={0}
        >
          {loading
            ? Array.from({ length: 6 }, (_, i) => <div key={i} className="rv-row rv-skel" aria-hidden="true" />)
            : ordered.map((item, i) => {
                const a = item.title_a.trim() || item.claim_a;
                const b = item.title_b.trim() || item.claim_b;
                const isSkipped = skipped.has(item.id);
                return (
                  <div
                    key={item.id}
                    data-id={item.id}
                    role="option"
                    aria-selected={i === selIdx}
                    aria-label={`${KIND_LABEL[item.kind]} ${a}, ${b}, ${pct(item.confidence)}${isSkipped ? ", skipped" : ""}`}
                    className={`rv-row${i === selIdx ? " sel" : ""}${isSkipped ? " skipped" : ""}`}
                    onClick={() => setSelId(item.id)}
                  >
                    <Glyph kind={item.kind} />
                    <span className="rv-row-text">
                      <span className="rv-row-title">{a}</span>
                      <span className="rv-row-title">{b}</span>
                      {isSkipped && <span className="rv-row-note">skipped</span>}
                    </span>
                    <span className="rv-row-conf" aria-hidden="true">
                      <span className="rv-bar">
                        <span style={{ width: pct(item.confidence) }} />
                      </span>
                      <span className="rv-pct">{pct(item.confidence)}</span>
                    </span>
                  </div>
                );
              })}
        </div>

        <p className="rv-hint muted">
          <kbd>J</kbd>
          <kbd>K</kbd> move · <kbd>A</kbd> accept · <kbd>X</kbd> reject · <kbd>S</kbd> skip · <kbd>U</kbd> undo ·{" "}
          <kbd>1</kbd>–<kbd>4</kbd> filter · <kbd>H</kbd> history · <kbd>Esc</kbd> close
        </p>
      </aside>
    );
  }

  function renderFocus() {
    if (loading) {
      return (
        <div className="rv-focus" aria-busy="true">
          <div className="rv-focus-body">
            <div className="rv-skel rv-skel-title" />
            <div className="rv-pair">
              <div className="rv-skel rv-skel-card" />
              <div className="rv-skel rv-skel-card" />
            </div>
          </div>
        </div>
      );
    }
    if (!sel) {
      return (
        <div className="rv-focus">
          <div className="rv-empty">
            <p>
              {items && items.length > 0
                ? "Nothing in this filter."
                : "Nothing waiting. Possible repeats and contradictions the engine isn't sure about land here."}
            </p>
            <div className="rv-empty-actions">
              {items && items.length > 0 ? (
                <button className="btn" onClick={() => setFilter("all")}>
                  Show all
                </button>
              ) : (
                <button className="btn" disabled={sweeping} onClick={startSweep}>
                  Re-check
                </button>
              )}
            </div>
          </div>
        </div>
      );
    }
    const votes = parseVotes(sel.votes);
    const [pa, pb] = diffClaims(sel.claim_a, sel.claim_b);
    return (
      <div className="rv-focus">
        <div className="rv-focus-body">
          <div className="rv-question">
            <h2>{KIND_LABEL[sel.kind]}</h2>
            <span className="rv-meta">
              {selIdx + 1} of {ordered.length} · {pct(sel.confidence)}
            </span>
          </div>

          <div className="rv-pair">
            <Side label="A" title={sel.title_a} claim={sel.claim_a} parts={pa} />
            <Side label="B" title={sel.title_b} claim={sel.claim_b} parts={pb} />
          </div>

          {sel.kind === "refines" && sel.merged_claim && (
            <section className="rv-card rv-would" aria-label="Would read">
              <span className="rv-card-label">Would read</span>
              <p className="rv-card-claim">{sel.merged_claim}</p>
            </section>
          )}

          {sel.reason && (
            <div className="rv-why">
              <h3>Why it was flagged</h3>
              <p className="muted">{sel.reason}</p>
            </div>
          )}

          {votes.length > 0 && (
            <ul className="rv-votes" aria-label="How the judges saw it">
              {votes.map((v, i) => (
                <li key={i} className="rv-vote">
                  <span className="rv-vote-judge">{JUDGE[v.judge] ?? v.judge}</span>
                  <span>{v.verdict}</span>
                  {v.confidence > 0 && <span className="rv-vote-pct">{pct(v.confidence)}</span>}
                </li>
              ))}
            </ul>
          )}
        </div>

        <div className="rv-actions">
          <button className="btn on" onClick={() => decide(sel, true)}>
            {acceptLabel(sel.kind)} <kbd>A</kbd>
          </button>
          <button className="btn" onClick={() => decide(sel, false)}>
            {rejectLabel(sel.kind)} <kbd>X</kbd>
          </button>
          <button className="btn" onClick={() => skip(sel)}>
            Skip <kbd>S</kbd>
          </button>
        </div>
      </div>
    );
  }

  function renderHistory() {
    return (
      <div className="rv-history">
        <p className="muted">
          Merges the engine made on its own, and ones you accepted. Undo puts the idea back as its own.
        </p>
        {merges === null ? (
          Array.from({ length: 3 }, (_, i) => <div key={i} className="rv-skel rv-skel-card" aria-hidden="true" />)
        ) : merges.length === 0 ? (
          <p className="muted">No merges to take back.</p>
        ) : (
          merges.map((m) => (
            <div key={m.id} className="rv-merge">
              <div className="rv-merge-text">
                <strong>{m.kept_claim}</strong>
                <p className="muted">← {m.claim}</p>
                <span className="muted rv-merge-meta">
                  {m.verdict} · {longDate(m.created_at)}
                </span>
              </div>
              <button className="btn" disabled={busyMerge === m.id} onClick={() => void undoRow(m)}>
                Undo
              </button>
            </div>
          ))
        )}
      </div>
    );
  }

  return (
    <>
      <Sheet onClose={onClose}>
        <div className="pane-inner rv-root">
          <header className="head rv-head">
            <button className="btn" onClick={onClose}>
              Back
            </button>
            <h1>Review</h1>
            <div className="rv-tabs" role="tablist" aria-label="Review sections">
              <button
                role="tab"
                aria-selected={tab === "waiting"}
                className={`btn${tab === "waiting" ? " on" : ""}`}
                onClick={() => setTab("waiting")}
              >
                Waiting{items ? ` (${items.length})` : ""}
              </button>
              <button
                role="tab"
                aria-selected={tab === "history"}
                className={`btn${tab === "history" ? " on" : ""}`}
                onClick={() => setTab("history")}
              >
                History{merges ? ` (${merges.length})` : ""}
              </button>
            </div>
            <span className="head-end rv-head-end">{recheck}</span>
          </header>

          {error && (
            <p className="error" role="alert">
              {error}
            </p>
          )}

          {tab === "waiting" ? (
            <div className="rv-shell">
              {renderQueue()}
              {renderFocus()}
            </div>
          ) : (
            renderHistory()
          )}
        </div>
      </Sheet>

      {toast && (
        <div className="rv-toast" role="status">
          <span>Merged</span>
          <button className="btn" onClick={() => void undoToast()}>
            Undo <kbd>U</kbd>
          </button>
        </div>
      )}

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
