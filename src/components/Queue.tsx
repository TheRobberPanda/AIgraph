import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import ArmedButton from "./ArmedButton";
import { listSessions, setSessionArchived, type SessionSummary } from "../lib/chat";
import NoIdeas from "./NoIdeas";
import { ConversationFile } from "./Deep";
import {
  extractionProgress,
  extractionTrouble,
  onExtractionProgress,
  pace,
  pendingSessions,
  stopDigest,
  wireLog,
  type ExtractionProgress,
  type Stalled,
  type WireRequest,
} from "../lib/ideas";
import { parseLiveRead } from "../lib/liveRead";
import { conversationView, type ConversationView } from "../lib/views";
import { longDate } from "../lib/format";
import Sheet from "./Sheet";
import { IconArchive, IconBook, IconChevron } from "./Icons";
import { t, useLang } from "../lib/i18n";
import { activeModels, type ActiveModels } from "../lib/settings";
import WindowedList from "./WindowedList";

/** Past this many, a read is worth a word about cost before it starts. */
const MANY = 100;
const LOCAL_LABELS = ["Ollama", "LM Studio", "In the app"];

/** What a read ends with when Stop was pressed; `STOPPED_READ` in commands.rs. */
const STOPPED_READ = "stopped before it finished";

/** How much of a conversation a row shows: its title, its start, or all of it. */
type Depth = 0 | 1 | 2;

const DEPTH_TIP: Record<Depth, string> = {
  0: "Show how it starts",
  1: "Show the whole conversation",
  2: "Fold it back to the title",
};

/** A conversation's name when it has no title yet: its first spoken line. */
function titleOf(s: SessionSummary): string {
  if (s.title.trim()) return s.title;
  const first = s.opening
    .split("\n")
    .map((line) => line.trim())
    .find(Boolean);
  return (first ?? "").slice(0, 90) || `Conversation ${s.id}`;
}

/**
 * What is waiting to be read, and the moment reading is agreed to.
 *
 * Reading a conversation costs minutes of a model's time and produces ideas
 * that then have to be dealt with — so it is a thing to confirm, not something
 * that starts the second a conversation is filed. This is that confirmation,
 * and it is also the place to set one aside without reading it.
 *
 * Rows start as titles. A click shows how a conversation starts, a second
 * shows all of it, a third folds it back. The one being read shows what the
 * model has found so far beside it, as it writes.
 *
 * Nothing here is deleted. A conversation put aside moves to the Archived
 * window, reached from beside the Read button.
 */
export default function Queue({
  onClose,
  onChanged,
  onDigest,
  onPickModel,
  folder,
}: {
  /** Only this folder's conversations; all of them when absent. */
  folder?: number;
  onClose: () => void;
  onChanged: () => void;
  /** Begin reading the waiting conversations, once confirmed. */
  onDigest: () => void;
  /** Open the model picker, to read a big backlog with something cheaper. */
  onPickModel?: () => void;
}) {
  useLang();
  /** "Read these now" pressed over a backlog big enough to warn about. */
  const [warnMany, setWarnMany] = useState(false);
  const [models, setModels] = useState<ActiveModels | null>(null);
  useEffect(() => {
    void activeModels().then(setModels).catch(() => {});
  }, []);
  const [rows, setRows] = useState<SessionSummary[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** What went wrong, and what is still going. */
  const [trouble, setTrouble] = useState<Stalled[]>([]);
  const [progress, setProgress] = useState<ExtractionProgress | null>(null);
  /** Which reason was just copied, so the button can say so briefly. */
  const [copied, setCopied] = useState<number | null>(null);
  const [depth, setDepth] = useState<Record<number, Depth>>({});
  /** Whole conversations, fetched the first time one is opened all the way. */
  const [full, setFull] = useState<Record<number, ConversationView | "loading">>({});
  /** The failures, folded away until asked for. */
  const [errorsOpen, setErrorsOpen] = useState(false);
  /** The model's reply to the read in flight, as far as it has got. */
  const [wire, setWire] = useState<WireRequest | null>(null);

  /** Read already, and nothing came of them: listed from here, not the rail,
   *  whose head is the folder's name's room. */
  const [empty, setEmpty] = useState<SessionSummary[]>([]);
  const [emptyOpen, setEmptyOpen] = useState(false);
  const [openFile, setOpenFile] = useState<number | null>(null);
  const refreshEmpty = useCallback(() => {
    void listSessions(folder ?? null)
      .then((l) =>
        setEmpty(
          l.filter(
            (s) =>
              !s.archived &&
              !s.reread_queued &&
              s.idea_count === 0 &&
              s.extract_state !== "pending" &&
              s.extract_state !== "extracting",
          ),
        ),
      )
      .catch(() => {});
  }, [folder]);
  useEffect(refreshEmpty, [refreshEmpty]);

  const inFolder = (r: SessionSummary[]) =>
    folder === undefined ? r : r.filter((s) => s.folder_id === folder);

  const refresh = useCallback(() => {
    pendingSessions()
      .then((r) => setRows(inFolder(r)))
      .catch((e) => setError(String(e)));
    void extractionTrouble().then(setTrouble).catch(() => {});
    void extractionProgress().then(setProgress).catch(() => {});
    // `inFolder` closes over a prop that does not change while this is open.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [folder]);

  useEffect(() => {
    void refresh();
    // Live, not a snapshot. This panel opened, read the state once and then
    // sat there — so a conversation that failed while it was open never
    // appeared, and the one reason worth reading was the one it could not
    // show. Every progress event is also the moment something may have
    // changed here.
    let reading: number | null = null;
    const stop = onExtractionProgress((p) => {
      setProgress(p);
      const at = p.running?.session_id ?? null;
      if (at === reading) return;
      reading = at;
      void extractionTrouble().then(setTrouble).catch(() => {});
      void pendingSessions()
        .then((r) => setRows(inFolder(r)))
        .catch(() => {});
    });
    return () => {
      void stop.then((off) => off());
    };
  }, []);

  // The reply is only on the wire log, so while a read runs it is polled. A
  // request from before this read started is not this read's reply.
  const runningId = progress?.running?.session_id ?? null;
  const runningSince = progress?.running ? Date.parse(progress.running.started_at) : null;
  useEffect(() => {
    if (runningId === null) {
      setWire(null);
      return;
    }
    let live = true;
    const poll = () =>
      void wireLog()
        .then((w) => {
          if (!live) return;
          const r = w.request;
          setWire(r && (runningSince === null || r.started_ms >= runningSince - 2000) ? r : null);
        })
        .catch(() => {});
    poll();
    const id = window.setInterval(poll, 700);
    return () => {
      live = false;
      window.clearInterval(id);
    };
  }, [runningId, runningSince]);

  const cycle = useCallback((id: number) => {
    setDepth((d) => {
      const next = (((d[id] ?? 0) + 1) % 3) as Depth;
      if (next === 2) {
        setFull((f) => {
          if (f[id]) return f;
          conversationView(id)
            .then((v) => setFull((g) => ({ ...g, [id]: v })))
            .catch((e) => {
              setError(String(e));
              setFull((g) => {
                const { [id]: _, ...rest } = g;
                return rest;
              });
            });
          return { ...f, [id]: "loading" };
        });
      }
      return { ...d, [id]: next };
    });
  }, []);

  const archive = useCallback(
    (id: number) =>
      void setSessionArchived(id, true)
        .then(refresh)
        .then(onChanged)
        .catch((e) => setError(String(e))),
    [refresh, onChanged],
  );

  const failed = useMemo(() => new Map(trouble.map((t) => [t.session_id, t])), [trouble]);
  // The one being read goes first, then the rest in the order the queue reads
  // them — which puts the ones that failed last. They stay in this list: a
  // failed read is still waiting, and will be tried again. Taking them out
  // left a queue that said "Read (3)" over an empty list, with the three
  // folded away under "Would not read" as if they were done with.
  // The one being read is not part of the queue any more — it is what the
  // page is about while it runs. It is lifted out into its own box above the
  // list rather than sitting at the top of it, where it was one row among
  // hundreds and could be folded, opened out, or scrolled past.
  const reading = useMemo(
    () => (rows ?? []).find((s) => s.id === runningId) ?? null,
    [rows, runningId],
  );
  const shown = useMemo(
    () => (rows ?? []).filter((s) => s.id !== runningId),
    [rows, runningId],
  );
  // Split so queued re-reads get their own heading. They are already-read
  // conversations, and reading down the list a person should be able to tell
  // which is which.
  const firstReads = useMemo(() => shown.filter((s) => !s.reread_queued), [shown]);
  const rereads = useMemo(() => shown.filter((s) => s.reread_queued), [shown]);

  /* The sheet's own scroller, which the windowed list measures against. */
  const scroller = useRef<HTMLDivElement | null>(null);
  /* A row opened out is taller than a folded one, and the window is drawn on
     the assumption that every row is the same height. One opening is rare and
     deliberate, so the whole list comes back for as long as it is open. */
  const anyOpen = useMemo(() => Object.values(depth).some((d) => d > 0), [depth]);

  const row = (s: SessionSummary) => (
    <li key={s.id} className="queue-item">
      <Row
        s={s}
        depth={depth[s.id] ?? 0}
        conv={full[s.id]}
        failed={failed.get(s.id)}
        onCycle={cycle}
        onArchive={archive}
        onShowErrors={setErrorsOpen}
      />
    </li>
  );

  return (
    <Sheet onClose={onClose}>
      <div className="pane-inner" ref={scroller}>
        <header className="head">
          <button className="btn" onClick={onClose}>
            {t("back")}
          </button>
          <h1>Waiting to be read</h1>
          <span className="muted">
            {rows === null ? t("queue_loading") : t("queue_count", { n: rows.length })}
          </span>
          {empty.length > 0 && (
            <button
              className="rail-toggle rail-clear"
              data-tip={t("rail_no_ideas_tip")}
              onClick={() => setEmptyOpen(true)}
            >
              {t("rail_no_ideas", { n: empty.length })}
            </button>
          )}
          {/* Top right, where the eye ends up after reading down the header —
              not under a list that may be longer than the window. */}
          {/* While a read runs, this is where it is stopped. The Read button
              in the rail brings you here rather than stopping on the spot:
              the thing you press to start should not also be the thing that
              throws away two minutes of a model's work in one slip. */}
          {progress?.running ? (
            <button
              className="btn danger head-end"
              disabled={progress.stopping}
              data-tip="Reading stops after the conversation it is on — never halfway through one"
              onClick={() => void stopDigest().catch((e) => setError(String(e)))}
            >
              {progress.stopping ? t("queue_stopping") : t("queue_stop")}
            </button>
          ) : (
            rows !== null &&
            rows.length > 0 && (
              <button
                className="btn btn-send head-end"
                onClick={() => {
                  if (rows.length >= MANY && !warnMany) {
                    setWarnMany(true);
                    return;
                  }
                  onDigest();
                  onClose();
                }}
              >
                <IconBook />
                Read these now
              </button>
            )
          )}
        </header>

        {error && <p className="error">{error}</p>}

        {warnMany && rows !== null && (
          <ManyWarning
            count={rows.length}
            models={models}
            onRead={() => {
              onDigest();
              onClose();
            }}
            onPickModel={
              onPickModel &&
              (() => {
                setWarnMany(false);
                onPickModel();
              })
            }
            onCancel={() => setWarnMany(false)}
          />
        )}

        {/* What is happening, in the place people come to when it looks
            like nothing is. Reading stops between conversations, backs
            off after a failure, and both are invisible from the button. */}
        {!progress?.running && (
          <div className="state-panel">
            {progress?.last ? (
              <p className="blurb">
                Not reading anything. Last read{" "}
                {progress.last.error === STOPPED_READ ? "ran" : "took"} {progress.last.seconds}s
                {progress.last.error === STOPPED_READ ? (
                  <> and was stopped. It is back in the queue.</>
                ) : progress.last.error ? (
                  /* That it failed is said on the status bar when it happens,
                     and why is said below under "Would not read" — a third
                     copy here only repeats the bad news without the reason. */
                  <>.</>
                ) : (
                  <>
                    {" "}
                    and found {progress.last.ideas}{" "}
                    {progress.last.ideas === 1 ? "idea" : "ideas"}
                    {progress.last.wrote_per_second != null &&
                      ` · ${Math.round(progress.last.wrote_per_second)} tok/s`}
                    .
                  </>
                )}
              </p>
            ) : (
              <p className="blurb">{t("queue_idle")}</p>
            )}
          </div>
        )}

        {/* Static on purpose: no chevron to fold it, no opening to cycle
            through, nothing to set aside. While a conversation is being read
            there is nothing useful to do to it, and a control that only ever
            says no is worse than no control. It shows what is being read and
            what the model has found so far, and that is all. */}
        {reading && progress?.running && (
          <section className="queue-reading" aria-live="polite">
            <div className="queue-reading-line">
              <span className="queue-reading-label">{t("queue_reading_now")}</span>
              <span className="queue-title">{titleOf(reading)}</span>
              <span className="row-meta">
                {reading.started_at ? longDate(reading.started_at) : ""} ·{" "}
                {reading.turn_count} turns
              </span>
            </div>
            {reading.opening.trim() && (
              <p className="queue-opening">{reading.opening.trim()}</p>
            )}
            <LivePanel wire={wire} progress={progress} />
          </section>
        )}

        {rows !== null && shown.length === 0 && trouble.length === 0 && !reading ? (
          <p className="empty">{t("queue_empty")}</p>
        ) : (
          <>
            {firstReads.length > 0 && (
              <>
                <h2 className="queue-subhead">
                  Read for the first time · {firstReads.length}
                </h2>
                <WindowedList scroller={scroller} className="queue-list" list={firstReads} off={anyOpen}>
                  {(s) => row(s)}
                </WindowedList>
              </>
            )}
            {rereads.length > 0 && (
              <>
                <h2 className="queue-subhead">
                  Read again · {rereads.length}
                  <span className="queue-subhead-note">keeps what they found until the new read lands</span>
                </h2>
                <WindowedList scroller={scroller} className="queue-list" list={rereads} off={anyOpen}>
                  {(s) => row(s)}
                </WindowedList>
              </>
            )}
          </>
        )}

        {/* At the bottom, where the queue puts them: a conversation that
            failed is read after everything that has not. Folded and greyed,
            so one stubborn conversation does not take over the page. */}
        {trouble.length > 0 && (
          <section className={errorsOpen ? "queue-errors open" : "queue-errors"}>
            <button
              className="rail-section-head"
              aria-expanded={errorsOpen}
              onClick={() => setErrorsOpen((o) => !o)}
            >
              <IconChevron className={errorsOpen ? "queue-chevron d1" : "queue-chevron d0"} />
              Would not read · {trouble.length}
            </button>
            {errorsOpen && (
              <ul className="queue-list">
                {trouble.map((t) => (
                  <li key={t.session_id} className="queue-item failed">
                    <div className="queue-body">
                      <div className="queue-line">
                        <span className="queue-title">{t.title || `Conversation ${t.session_id}`}</span>
                        <span className="row-meta">
                          {t.retry_in_minutes !== null
                            ? `trying again in ${t.retry_in_minutes} min`
                            : "read last"}
                          {t.attempts > 1 && ` · ${t.attempts} attempts`}
                        </span>
                      </div>
                      {/* The whole message, not a summary of it. This is the one
                          place the actual reason is available, and an abridged
                          error is a reason nobody can act on. */}
                      <p className="path">{t.error}</p>
                      <button
                        className="btn subtle"
                        onClick={() => {
                          void navigator.clipboard.writeText(
                            `${t.title || `Conversation ${t.session_id}`}: ${t.error}`,
                          );
                          setCopied(t.session_id);
                          window.setTimeout(() => setCopied(null), 1400);
                        }}
                      >
                        {copied === t.session_id ? "Copied" : "Copy the reason"}
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </section>
        )}
      </div>
      {emptyOpen && (
        <NoIdeas
          sessions={empty}
          archived={false}
          onOpen={(id) => {
            setEmptyOpen(false);
            setOpenFile(id);
          }}
          onChanged={() => {
            refreshEmpty();
            onChanged();
          }}
          onClose={() => setEmptyOpen(false)}
        />
      )}
      {openFile !== null && (
        <Sheet onClose={() => setOpenFile(null)}>
          <ConversationFile sessionId={openFile} onClose={() => setOpenFile(null)} />
        </Sheet>
      )}
    </Sheet>
  );
}

/**
 * One waiting conversation. Memoised: while a read runs, the page is redrawn
 * twice a second, and a queue of a few hundred conversations — some of them
 * opened out in full — cannot be rebuilt that often and stay usable.
 */
const Row = memo(function Row({
  s,
  depth,
  conv,
  failed,
  onCycle,
  onArchive,
  onShowErrors,
}: {
  s: SessionSummary;
  depth: Depth;
  conv: ConversationView | "loading" | undefined;
  /** Why it would not read, when it would not. Absent on the one being read. */
  failed?: Stalled;
  onCycle: (id: number) => void;
  /** Absent while this one is being read: it is too late to set it aside. */
  onArchive?: (id: number) => void;
  onShowErrors: (open: boolean) => void;
}) {
  const d = depth;
  const opening = s.opening.trim();
  return (
    <div className="queue-body">
      <div className="queue-line">
        <button
          className="queue-toggle"
          aria-expanded={d > 0}
          data-tip={DEPTH_TIP[d]}
          onClick={() => onCycle(s.id)}
        >
          <IconChevron className={`queue-chevron d${d}`} />
          <span className="queue-title">{titleOf(s)}</span>
          <span className="row-meta">
            {s.started_at ? longDate(s.started_at) : ""} · {s.turn_count} turns
          </span>
        </button>
        {failed && (
          <span className="tag warn" data-tip={failed.error} onClick={() => onShowErrors(true)}>
            {failed.retry_in_minutes
              ? `failed · again in ${failed.retry_in_minutes} min`
              : "failed last time"}
          </span>
        )}
        {onArchive && (
          <span className="chat-actions">
            <ArmedButton tip="Set it aside without reading it" onFire={() => onArchive(s.id)}>
              <IconArchive />
            </ArmedButton>
          </span>
        )}
      </div>
      {d === 1 && opening && <p className="queue-opening">{opening}</p>}
      {d === 2 &&
        (conv === undefined || conv === "loading" ? (
          <p className="queue-opening full">{opening || "Loading…"}</p>
        ) : (
          <div className="queue-full">
            {conv.turns.map((turn) => (
              <p key={turn.id} className={`queue-turn ${turn.role}`}>
                <span className="queue-role">{turn.role === "user" ? "You" : "AI"}</span>
                {turn.segments.map((g) => g.text).join("")}
              </p>
            ))}
          </div>
        ))}
    </div>
  );
});

/**
 * Beside the conversation being read: what the model has written so far,
 * already parsed into the ideas it will become.
 */
function LivePanel({ wire, progress }: { wire: WireRequest | null; progress: ExtractionProgress }) {
  const r = progress.running!;
  const found = parseLiveRead(wire?.output ?? "");
  const thinking = wire && !wire.output.trim() && wire.thinking.trim();
  return (
    <aside className="live-read" aria-live="polite">
      <div className="live-head">
        <span className="spinner" aria-hidden="true" />
        <span>
          {r.total > 1 && `${r.index} of ${r.total} · `}
          {r.phase}
          {pace(r) && ` · ${pace(r)}`}
          {progress.stopping && " · stopping"}
        </span>
      </div>
      {found.title && (
        <p className="live-title">
          <span className="live-label">Title</span> {found.title}
        </p>
      )}
      {found.ideas.length > 0 ? (
        <ol className="live-ideas">
          {found.ideas.map((i, n) => (
            <li key={n}>
              {i.title && <strong>{i.title}</strong>}
              {i.claim && <span>{i.claim}</span>}
              {i.tag && <span className="tag">{i.tag}</span>}
            </li>
          ))}
        </ol>
      ) : thinking ? (
        <p className="live-thinking">Thinking… {thinking.slice(-240)}</p>
      ) : (
        <p className="live-thinking">
          {wire ? "Waiting for the model's first words…" : "Waiting for the model…"}
        </p>
      )}
      {found.definitions.length > 0 && (
        <p className="live-defs">
          <span className="live-label">Definitions</span>{" "}
          {found.definitions.map((d) => d.term).join(", ")}
        </p>
      )}
    </aside>
  );
}

/**
 * Said once before a read of a hundred or more starts.
 *
 * Every conversation is at least one request. On a cloud model that many in a
 * row hits rate limits and spends real credit; a local or cheap model reads
 * the same backlog for nothing, only slower.
 */
function ManyWarning({
  count,
  models,
  onRead,
  onPickModel,
  onCancel,
}: {
  count: number;
  models: ActiveModels | null;
  onRead: () => void;
  onPickModel?: () => void;
  onCancel: () => void;
}) {
  const reader = models?.extraction ?? models?.chat ?? null;
  const local = reader !== null && LOCAL_LABELS.includes(reader.label);
  return (
    <div className="many-warning" role="alert">
      <p>
        <strong>That is {count} conversations to read.</strong> Each one is at least one request to
        the model.
      </p>
      {local ? (
        <p className="muted">
          {reader!.model} runs on this machine, so it costs no credit — but expect it to take a
          long while.
        </p>
      ) : (
        <p className="muted">
          {reader ? `${reader.model} (${reader.label})` : "A cloud model"} may hit rate limits
          partway through and will spend credit on every one. For a backlog this size, a cheap
          model or a local one (Ollama, LM Studio, or one run in the app) is the better pick.
        </p>
      )}
      <div className="row many-warning-actions">
        {onPickModel && !local && (
          <button className="btn btn-send" onClick={onPickModel}>
            Pick a cheaper or local model
          </button>
        )}
        <button className={local || !onPickModel ? "btn btn-send" : "btn"} onClick={onRead}>
          Read all {count} anyway
        </button>
        <button className="btn subtle" onClick={onCancel}>
          Not now
        </button>
      </div>
    </div>
  );
}
