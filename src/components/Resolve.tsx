import { useRememberedText } from "../lib/remembered";
import { useEffect, useRef, useState } from "react";
import Sheet from "./Sheet";
import { nearEnd } from "./RecallHighlight";
import { amendIdea, deleteIdea, explainContradiction, resolveRelation } from "../lib/ideas";
import { ideaView } from "../lib/views";
import {
  onDictation,
  speechModelStatus,
  startDictation,
  stopDictation,
} from "../lib/dictation";
import { onEscapeLayer } from "../lib/escape";
import { useUndoable } from "../lib/undo";
import { IconMic, IconPencil, IconSend, IconTrash } from "./Icons";

/** One side of a contradiction, as the sheet needs it. */
export interface Side {
  idea_id: number;
  claim: string;
}

/** Where a claim was said, as the frame around it needs it. */
interface Where {
  before: string;
  quote: string;
  after: string;
}

/**
 * Push-to-speak, small: one button that turns dictation on for this answer
 * and appends what is heard to the box beside it. The composer's own mic runs
 * the same recognizer, so only one of these is ever on at a time — and the
 * words go where the listener is looking, which is here while this is open.
 */
function ResolveMic({
  onPhrase,
  disabled,
}: {
  onPhrase: (text: string) => void;
  disabled?: boolean;
}) {
  const [installed, setInstalled] = useState<boolean | null>(null);
  const [active, setActive] = useState(false);
  const [speaking, setSpeaking] = useState(false);
  const phraseRef = useRef(onPhrase);
  phraseRef.current = onPhrase;

  useEffect(() => {
    speechModelStatus()
      .then((s) => setInstalled(s.installed))
      .catch(() => setInstalled(false));
  }, []);

  useEffect(() => {
    const p = onDictation({
      phrase: (t) => phraseRef.current(t),
      speaking: setSpeaking,
      error: () => setActive(false),
    });
    return () => {
      void p.then((un) => un());
    };
  }, []);

  // The mic must not outlive the sheet it serves.
  useEffect(() => () => void stopDictation().catch(() => {}), []);

  async function toggle() {
    if (active) {
      setActive(false);
      await stopDictation().catch(() => {});
      return;
    }
    try {
      await startDictation();
      setActive(true);
    } catch {
      setActive(false);
    }
  }

  if (installed === null) return null;
  if (!installed) {
    return (
      <button
        className="resolve-mic"
        disabled
        data-tip="Dictation needs the speech model — install it on the Think tab"
      >
        <IconMic />
      </button>
    );
  }
  return (
    <button
      className={`resolve-mic${active ? " on" : ""}`}
      disabled={disabled}
      data-tip={active ? (speaking ? "Hearing you" : "Listening — speak") : "Dictate the answer"}
      aria-pressed={active}
      onClick={() => void toggle()}
    >
      <span className={speaking && active ? "mic-dot live" : "mic-dot"} aria-hidden="true" />
      <IconMic />
    </button>
  );
}

/**
 * Settling a contradiction.
 *
 * Reconciliation is good at noticing that two claims cannot both stand, and
 * has no way at all to know which one is still believed. So the window says
 * what the collision is, at the length that takes, and everything that can be
 * done about it is the person's: write what makes both hold, add something to
 * one side, or drop one.
 *
 * Both claims are shown the way a recalled quote is shown in the chat — the
 * words that produced the claim in focus, what surrounded them blurred behind.
 * A claim on its own is the one sentence you cannot check the judgement
 * against: whether the two really collide usually turns on what each was said
 * about, and that is in the words either side, not in the claim.
 *
 * `docked` puts it on the map rather than over it, small and in the corner, so
 * the two lit nodes stay visible behind the thing asking about them.
 */
export default function Resolve({
  a,
  b,
  relationId,
  reasoning,
  resolution,
  docked,
  onClose,
  onChanged,
}: {
  a: Side;
  b: Side;
  relationId: number;
  reasoning?: string;
  /** What was said the last time this was settled, if it was reopened. */
  resolution?: string;
  /** On the map, in its corner, instead of in a sheet over everything. */
  docked?: boolean;
  onClose: () => void;
  onChanged: () => void;
}) {
  /** Which claim is being added to, and what is in the box so far. */
  const [editing, setEditing] = useState<number | null>(null);
  const [draft, setDraft] = useRememberedText(`draft.resolve.${relationId}`);
  const undoDraft = useUndoable(draft, setDraft);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [stand, setStand] = useState(resolution ?? "");
  const undoStand = useUndoable(stand, setStand);
  /** Why these clash, at length. The recorded one-liner shows first, and is
   *  replaced when the longer account arrives. */
  const [why, setWhy] = useState<string | null>(reasoning?.trim() || null);
  const [asking, setAsking] = useState(true);
  /** Where each claim was said. Shown as the frame around it. */
  const [said, setSaid] = useState<Record<number, Where | "none">>({});
  /** The claim a bin is pointed at, so it can cross itself out as offered. */
  const [doomed, setDoomed] = useState<number | null>(null);

  // Docked on the map there is no wash to click, so Escape is the way out.
  useEffect(() => {
    if (!docked) return;
    return onEscapeLayer(onClose);
  }, [docked, onClose]);

  useEffect(() => {
    let live = true;
    setAsking(true);
    explainContradiction(relationId)
      .then((w) => live && w.trim() && setWhy(w.trim()))
      .catch(() => {})
      .finally(() => live && setAsking(false));
    return () => {
      live = false;
    };
  }, [relationId]);

  // The words each claim was taken from. Its own evidence, as the chat's
  // recall card uses: an idea merged or re-read since has none, and then the
  // claim stands on its own rather than in an empty frame.
  useEffect(() => {
    let live = true;
    for (const s of [a, b]) {
      void ideaView(s.idea_id)
        .then((view) => {
          if (!live) return;
          const ev = view.evidence[0];
          setSaid((m) => ({
            ...m,
            [s.idea_id]: ev
              ? {
                  before: nearEnd(ev.before, "before"),
                  quote: ev.quote,
                  after: nearEnd(ev.after, "after"),
                }
              : "none",
          }));
        })
        .catch(() => live && setSaid((m) => ({ ...m, [s.idea_id]: "none" })));
    }
    return () => {
      live = false;
    };
  }, [a.idea_id, b.idea_id]);

  const done = () => {
    onChanged();
    onClose();
  };

  const run = (work: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    void work()
      .then(done)
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  };

  const drop = (s: Side) =>
    run(async () => {
      await deleteIdea(s.idea_id);
      // Dropped to settle this, so it is settled.
      await resolveRelation(relationId);
    });

  // Added to, not written over: the claim keeps the words its quote was
  // checked against, and what is added shows after it in brackets.
  const amend = (s: Side) => run(() => amendIdea(s.idea_id, draft.trim(), relationId));

  const side = (s: Side) => {
    const isEditing = editing === s.idea_id;
    const dying = doomed === s.idea_id;
    const where = said[s.idea_id];
    return (
      <li
        key={s.idea_id}
        className={`resolve-side${dying ? " doomed" : ""}`}
        onMouseLeave={() => setDoomed((d) => (d === s.idea_id ? null : d))}
      >
        <p className="resolve-claim">{s.claim}</p>
        {/* The words it came from, framed like the chat's recall card: the
            quote lit, what surrounded it blurred and running off the edge. */}
        <div className="resolve-frame">
          {where === undefined ? (
            <span className="resolve-frame-loading" aria-hidden="true" />
          ) : where === "none" ? (
            <span className="muted">No quote kept for this one.</span>
          ) : (
            <>
              {where.before && <span className="recall-blur">{where.before} </span>}
              <span className="recall-focus">{where.quote}</span>
              {where.after && <span className="recall-blur"> {where.after}</span>}
            </>
          )}
        </div>
        {isEditing ? (
          <div className="resolve-reply">
            <textarea
              className="resolve-edit"
              value={draft}
              autoFocus
              rows={2}
              placeholder="Add what this really meant — kept in brackets after the claim"
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={(e) => {
                undoDraft(e);
                if (e.key === "Escape") setEditing(null);
                if (e.key === "Enter" && !e.shiftKey && draft.trim() && !busy) {
                  e.preventDefault();
                  void amend(s);
                }
              }}
            />
            <button
              className="resolve-send"
              data-tip="Add this to the claim, and settle the contradiction"
              disabled={busy || !draft.trim()}
              onClick={() => void amend(s)}
            >
              <IconSend />
            </button>
          </div>
        ) : (
          <div className="resolve-tools">
            <span className="spacer" />
            <button
              className="icon-btn"
              data-tip="Add to this claim — kept beside it, not written over it"
              disabled={busy}
              onClick={() => {
                setDraft("");
                setEditing(s.idea_id);
              }}
            >
              <IconPencil />
            </button>
            <button
              className="resolve-bin"
              data-tip="Drop this idea — it is deleted, and the tension ends"
              disabled={busy}
              onMouseEnter={() => setDoomed(s.idea_id)}
              onMouseLeave={() => setDoomed((d) => (d === s.idea_id ? null : d))}
              onClick={() => void drop(s)}
            >
              <IconTrash />
            </button>
          </div>
        )}
      </li>
    );
  };

  const inner = (
    <div className="resolve-inner">
      <header className="resolve-head">
        <h3 className="resolve-title">Contradiction</h3>
        {/* The only button. Everything else here is either a claim's own tool
            or the box at the foot: a window about two of your own sentences
            does not need a row of verbs under it. */}
        <button
          className="btn subtle resolve-dismiss"
          data-tip="Leave it as it is — the line stays on the map"
          onClick={onClose}
        >
          Dismiss
        </button>
      </header>

      {error && <p className="error">{error}</p>}

      {/* One next to the other, on purpose: the question this settles is
          which of the two to keep, and stacking them put one of them where
          a default answer would sit. */}
      <ul className="resolve-sides">{[side(a), side(b)]}</ul>

      <section className="resolve-clash">
        {/* The collision itself, at the length it takes to be worth reading.
            No heading over it: the window is already called Contradiction. */}
        {why ? (
          <p className="resolve-msg-text">
            {why}
            {asking && <span className="spinner resolve-more" aria-hidden="true" />}
          </p>
        ) : asking ? (
          <p className="resolve-waiting">
            <span className="spinner" aria-hidden="true" /> Working out where these collide…
          </p>
        ) : (
          <p className="muted resolve-msg-none">
            No reason was recorded for this link, and the model could not give one.
          </p>
        )}

        {/* Saying what makes both hold settles it, and leaves a third thought
            between the two on the map — it is a claim of its own, and usually
            the most considered one of the three. */}
        <div className="resolve-reply">
          <textarea
            className="resolve-edit"
            value={stand}
            rows={2}
            autoFocus={editing === null}
            placeholder="Say how both hold at once — different circumstances, a different sense of a word, one true of a part and the other of the whole…"
            onChange={(e) => setStand(e.target.value)}
            onKeyDown={(e) => {
              undoStand(e);
              if (e.key === "Enter" && !e.shiftKey && stand.trim() && !busy) {
                e.preventDefault();
                run(() => resolveRelation(relationId, stand.trim()));
              }
            }}
          />
          <ResolveMic
            onPhrase={(text) => setStand((s) => (s ? `${s.trimEnd()} ${text.trim()}` : text))}
          />
          <button
            className="resolve-send"
            data-tip="Settle it with this — it joins the map between the two"
            disabled={busy || !stand.trim()}
            onClick={() => run(() => resolveRelation(relationId, stand.trim()))}
          >
            <IconSend />
          </button>
        </div>
      </section>
    </div>
  );

  if (docked) {
    return (
      <div className="resolve-dock" onPointerDown={(e) => e.stopPropagation()}>
        {inner}
      </div>
    );
  }
  return (
    <Sheet onClose={onClose} size="mid">
      {inner}
    </Sheet>
  );
}
