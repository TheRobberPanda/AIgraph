import { useRememberedText } from "../lib/remembered";
import { useEffect, useRef, useState } from "react";
import Sheet from "./Sheet";
import { nearEnd } from "./RecallHighlight";
import {
  amendIdea,
  deleteIdea,
  deepenContradiction,
  explainContradiction,
  resolveRelation,
} from "../lib/ideas";
import { helperSuggest, type HelperMessage } from "../lib/helper";
import { ideaView } from "../lib/views";
import { onEscapeLayer } from "../lib/escape";
import { useUndoable } from "../lib/undo";
import { IconClose, IconPencil, IconSend, IconTrash } from "./Icons";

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
  /** Asking for a fuller account of the same collision. */
  const [elaborating, setElaborating] = useState(false);
  /** A guess at what the person would write to settle this, as ghost text
   *  Tab takes — the same offer the chat makes after a reply. */
  const [suggestion, setSuggestion] = useState("");
  const suggestDropped = useRef(false);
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

  // A guess at what would settle this, offered once the clash itself is on
  // screen — after a reply lands is when the chat offers its guess, and here
  // the explanation landing is the same beat.
  useEffect(() => {
    setSuggestion("");
    if (!why || busy) return;
    let dropped = false;
    suggestDropped.current = false;
    const id = setTimeout(() => {
      const system = `
You are completing one sentence someone might write to settle a contradiction
between two of their own recorded ideas. Write how both could hold at once —
one short plain sentence, at most 120 characters, in the language of the
claims. Never write an instruction to an assistant, and never take a side. If
nothing plausible follows, reply with nothing at all.
`.trim();
      const messages: HelperMessage[] = [
        {
          role: "user",
          content: `First idea: ${a.claim}\nSecond idea: ${b.claim}\nWhy they clash: ${why}`,
        },
      ];
      void helperSuggest(system, messages)
        .then((g) => {
          const line = g.trim();
          if (!dropped && line && line.length <= 120) setSuggestion(line);
        })
        .catch(() => {});
    }, 1200);
    return () => {
      dropped = true;
      clearTimeout(id);
    };
    // The draft is deliberately not a dependency: the guess belongs to the
    // collision, not to however far it has been typed.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [why, a.claim, b.claim]);

  /** The fuller account, on request. Replaces the short one. */
  const elaborate = () => {
    if (elaborating) return;
    setElaborating(true);
    void deepenContradiction(relationId)
      .then((w) => {
        if (w.trim()) setWhy(w.trim());
      })
      .catch((e) => setError(String(e)))
      .finally(() => setElaborating(false));
  };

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

  /**
   * The rest of the guess, while what is typed still agrees with it — the
   * chat's own rule, so typing away from the guess drops it instead of
   * leaving a stale line hanging off a sentence that went somewhere else.
   */
  const ghost =
    !busy &&
    suggestion &&
    suggestion.toLowerCase().startsWith(stand.toLowerCase()) &&
    stand.length < suggestion.length
      ? suggestion.slice(stand.length)
      : "";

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
              spellCheck
              autoComplete="on"
              autoCorrect="on"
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
        {/* The only button, as the X every window carries: a window about two
            of your own sentences does not need a verb where its close is. */}
        <button
          className="icon-btn resolve-dismiss"
          data-tip="Close window"
          aria-label="Close window"
          onClick={onClose}
        >
          <IconClose />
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
          <>
            <p className="resolve-msg-text">
              {why}
              {asking && <span className="spinner resolve-more" aria-hidden="true" />}
            </p>
            <button
              className="resolve-elaborate"
              data-tip="Walk through it again, a little more fully"
              disabled={elaborating || asking}
              onClick={elaborate}
            >
              {elaborating ? "Explaining…" : "Explain more"}
            </button>
          </>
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
          {ghost && (
            <span className="resolve-ghost" aria-hidden="true">
              <span className="resolve-ghost-run">
                <span className="resolve-ghost-typed">{stand}</span>
                {ghost}
                <kbd>Tab</kbd>
              </span>
            </span>
          )}
          <textarea
            className="resolve-edit"
            spellCheck
            autoComplete="on"
            autoCorrect="on"
            value={stand}
            rows={2}
            autoFocus={editing === null}
            onChange={(e) => setStand(e.target.value)}
            onKeyDown={(e) => {
              undoStand(e);
              // Tab takes the guess; otherwise Tab is still Tab.
              if (e.key === "Tab" && ghost && !e.shiftKey) {
                e.preventDefault();
                setStand(suggestion);
                return;
              }
              if (e.key === "Enter" && !e.shiftKey && stand.trim() && !busy) {
                e.preventDefault();
                run(() => resolveRelation(relationId, stand.trim()));
              }
            }}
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
