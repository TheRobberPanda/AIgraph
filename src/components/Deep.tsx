import { markWords, repeatedSentences } from "../lib/similarity";
import { useRememberedText } from "../lib/remembered";
import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import Markdown from "./Markdown";
import RecallHighlight from "./RecallHighlight";
import { recallSentences } from "../lib/recall";
import SpeakInto from "./SpeakInto";
import { useUndoable } from "../lib/undo";
import Sheet from "./Sheet";
import Resolve from "./Resolve";
import Addenda from "./Addenda";
import { IconChevron, IconSend } from "./Icons";
import { dateTime, plainDate } from "../lib/format";
import { labelColor } from "../lib/labels";
import { listSessions } from "../lib/chat";
import { getSettings, onSettingsChanged, type ChatStance } from "../lib/settings";
import {
  answerDispute,
  answerSessionDispute,
  conversationView,
  digestDisputeAnswer,
  ideaDeepDive,
  ideaView,
  unresolveRelation,
  type ConversationView,
  type DisputeAnswer,
  type Segment,
  type SessionDisputeAnswer,
  type IdeaView,
} from "../lib/views";
import { isImportConversation } from "../lib/import";
import ImportNote from "./ImportNote";
import { onCategoriesChanged, categoryOf } from "../lib/categories";
import {
  extractionProgress,
  extractSession,
  onExtractionProgress,
} from "../lib/ideas";

/**
 * Group a turn's runs into paragraphs.
 *
 * A long turn was one block with newlines preserved by CSS, which is to say a
 * wall — and a wall is not reread. The breaks come from the record rather than
 * from the text, so grouping is the only thing left to do here: everything
 * that decided *where* they go has already happened, and was verified against
 * the words themselves.
 */
function paragraphs(segments: Segment[]): Segment[][] {
  const out: Segment[][] = [];
  for (const seg of segments) {
    if (out.length === 0 || seg.paragraph_start) out.push([]);
    out[out.length - 1].push(seg);
  }
  return out;
}

/**
 * Where `quote` sits in `text`, as a [start, end) range of `text`.
 *
 * Matched on letters and digits only: the verifier lets a quote through with
 * small differences in punctuation and spacing, so an exact search would miss
 * words it has already vouched for.
 */
export function locate(text: string, quote: string): [number, number] | null {
  const keep = /[\p{L}\p{N}]/u;
  const at: number[] = [];
  let flat = "";
  for (let i = 0; i < text.length; i++) {
    if (keep.test(text[i])) {
      flat += text[i].toLowerCase();
      at.push(i);
    }
  }
  const q = [...quote].filter((c) => keep.test(c)).join("").toLowerCase();
  if (!q) return null;
  const s = flat.indexOf(q);
  return s === -1 ? null : [at[s], at[s + q.length - 1] + 1];
}

/** A segment's text, with the part inside `hit` wrapped so it can be flashed.
 *  `from` is where the segment starts in its turn. */
function withHit(text: string, from: number, hit: [number, number] | null): React.ReactNode {
  if (!hit) return text;
  const a = Math.max(hit[0] - from, 0);
  const b = Math.min(hit[1] - from, text.length);
  if (a >= b) return text;
  return (
    <>
      {text.slice(0, a)}
      <span className="quote-hit">{text.slice(a, b)}</span>
      {text.slice(b)}
    </>
  );
}

/**
 * One of the AI's notes, and its own small conversation.
 *
 * The notes were the end of the conversation: the app said "no measurement is
 * offered" and there was nothing to do about it — an observation you cannot
 * reply to is a verdict. So each one is a chat now: the note, the replies
 * already made under it, and a box that is simply there, waiting — "answer
 * this" greyed out in it, the way a typebox says what it is for.
 *
 * The answer is saved first and read back second. Reading back is a model
 * call; on a local model that is tens of seconds, and an answer lost because
 * the machine was busy would be the worst thing this could do to somebody who
 * had just written one.
 */
/**
 * A note's words, and under them in grey the words of the person's it is
 * about — a doubt read away from its conversation otherwise says nothing of
 * what it is a doubt of.
 */
function NoteText({ text, quote }: { text: string; quote?: string }) {
  return (
    <span>
      {text}
      {quote && <span className="note-context">“{quote}”</span>}
    </span>
  );
}

function Dispute({
  ideaId,
  sessionId,
  challenge,
  quote,
  answers,
  startOpen,
  asked,
  onAnswered,
}: {
  ideaId?: number;
  /** Set when the note is on a whole conversation rather than one idea: the
   *  reply is filed against the session, and there is no claim to read back. */
  sessionId?: number;
  challenge: string;
  /** The person's words the note presses on, shown under it in grey. */
  quote?: string;
  /** Replies already recorded against this exact note. */
  answers: { id: number; answer: string; claim?: string }[];
  /** Set when this dispute is the one that was clicked to get here — the
   *  chat is scrolled to it, since a file several screens long does not show
   *  the bottom by default. */
  startOpen?: boolean;
  /** A question put to the reader rather than a doubt the model raised, so
   *  it is not dressed as one and carries no "AI" badge. */
  asked?: boolean;
  onAnswered: () => void;
}) {
  const [draft, setDraft] = useRememberedText(`draft.dispute.${ideaId ?? "s" + sessionId}.${challenge.length}.${challenge.slice(0, 40)}`);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const undo = useUndoable(draft, setDraft);
  const boxRef = useRef<HTMLTextAreaElement>(null);

  // Arriving from the map, at a dispute several screens down the page. Being
  // taken to the right page and left at the top of it is the same as not
  // being taken anywhere.
  useEffect(() => {
    if (!startOpen) return;
    boxRef.current?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [startOpen]);

  async function save() {
    const text = draft.trim();
    if (!text || busy) return;
    setBusy(true);
    setError(null);
    try {
      if (sessionId !== undefined) {
        await answerSessionDispute(sessionId, challenge, text);
        setDraft("");
        onAnswered();
        return;
      }
      if (ideaId === undefined) return;
      const id = await answerDispute(ideaId, challenge, text);
      setDraft("");
      onAnswered();
      // Reading it back is what makes it a moon. It can fail — no extraction
      // model, a model that returns nothing usable — and the answer is
      // already safe by then, so the failure is worth saying and not worth
      // undoing anything for.
      try {
        await digestDisputeAnswer(id);
      } catch (e) {
        setError(`Saved, but not read back yet: ${e}`);
      }
      onAnswered();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className={`dispute chat${asked ? " asked" : ""}`}>
      {asked ? (
        <p className="ask-why">{challenge}</p>
      ) : (
        <p className="note weak">
          <span className="badge">AI</span>
          <NoteText text={challenge} quote={quote} />
        </p>
      )}

      {answers.map((a) => (
        <p key={a.id} className="dispute-answered">
          <span className="badge you">You</span>
          {a.answer}
          {/* A conversation-level answer is never read back into a claim — it
              has no idea to hang from — so it is only the idea's answers that
              can be waiting on that. */}
          {ideaId !== undefined && !a.claim && <span className="tag">not read back yet</span>}
        </p>
      ))}

      {/* The chat's own box, always here. Nothing to open first: a reply
          that needs a click before it can be typed is a reply that mostly
          does not happen. */}
      <div className="dispute-box">
        <textarea
          ref={boxRef}
          className="field dispute-field"
          rows={2}
          placeholder={asked ? "answer this" : "answer this dispute"}
          value={draft}
          disabled={busy}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            undo(e);
            // Enter sends, as it does in the composer. A dispute is
            // answered in a sentence or two; a paragraph needs shift.
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void save();
            }
          }}
        />
        {/* Spoken rather than typed is the point of this box as much as
            the box is: an argument you make out loud comes out in your
            own words, and typing it invites editing it into something
            tidier than you think. */}
        <SpeakInto
          disabled={busy}
          onPhrase={(text) =>
            setDraft((d) => (d ? `${d.replace(/\s+$/, "")} ${text}` : text))
          }
        />
        <button
          className="btn btn-send dispute-send"
          disabled={busy || !draft.trim()}
          data-tip="Answer it"
          onClick={() => void save()}
        >
          {busy ? <span className="spinner" aria-hidden="true" /> : <IconSend />}
        </button>
      </div>

      {error && <p className="error">{error}</p>}
    </div>
  );
}

/**
 * Notes taken alongside an idea.
 *
 * Split under two headings rather than run together, and often absent entirely —
 * an idea with nothing left open is finished, and recording that is the right
 * outcome rather than a gap to fill.
 *
 * Which of the two you get follows the stance the conversation is set to,
 * because they are the same choice asked twice. Someone who set the chat to
 * push back is not asking for a summary of what held up; someone who set it
 * to lay things out is not asking to be argued with in the margin either.
 * The default shows both, which is what "default" has to mean.
 */
function Nudges({
  strong,
  weak,
  weakQuotes,
  ideaId,
  sessionId,
  answers,
  sessionAnswers,
  onAnswered,
}: {
  strong: string[];
  weak: string[];
  weakQuotes?: Record<string, string>;
  /** Set only in an idea's own file. On a conversation's file the notes are
   *  about the whole session, and there is no single idea to hang a moon
   *  from — so they are answered against the conversation instead. */
  ideaId?: number;
  /** Set only in a conversation's own file. */
  sessionId?: number;
  answers?: DisputeAnswer[];
  sessionAnswers?: SessionDisputeAnswer[];
  onAnswered?: () => void;
}) {
  const [stance, setStance] = useState<ChatStance>("neutral");
  useEffect(() => {
    let alive = true;
    const take = (s: { ask_why: boolean; chat_stance: ChatStance }) => {
      if (!alive) return;
      setStance(s.chat_stance);
    };
    void getSettings().then(take);
    const un = onSettingsChanged(take);
    return () => {
      alive = false;
      void un.then((f) => f());
    };
  }, []);

  // "Push back" wants the doubts; "lay it out" wants what held up, quietly.
  const showStrong = stance !== "challenge";
  const showWeak = stance !== "organize";
  const strongShown = showStrong ? strong : [];
  const weakShown = showWeak ? weak : [];

  if (!strongShown.length && !weakShown.length) return null;
  return (
    <div className="notes-panel">
      {strongShown.length > 0 && (
        <section>
          <h3 className="section">Noted alongside</h3>
          {/* Greyed back when it is the only thing here. Laying a thought out
              is not the same as endorsing it, and a lone column of green
              ticks reads as a verdict rather than as a summary. */}
          <div className={showWeak ? "notes" : "notes summary-only"}>
            {strongShown.map((t, i) => (
              <p key={i} className="note strong">
                <span className="badge">AI</span>
                {t}
              </p>
            ))}
          </div>
        </section>
      )}
      {weakShown.length > 0 && (
        <section>
          <div className="notes">
            {weakShown.map((t, i) => {
              // A doubt you can answer, against the idea it is about or the
              // conversation it was raised on. A box with a mic, either way —
              // an argument made out loud comes out in your own words.
              const recorded = sessionAnswers ?? answers ?? [];
              return (ideaId !== undefined || sessionId !== undefined) && onAnswered ? (
                <Dispute
                  key={i}
                  ideaId={ideaId}
                  sessionId={sessionId}
                  challenge={t}
                  quote={weakQuotes?.[t]}
                  answers={recorded.filter((a) => a.challenge === t)}
                  onAnswered={onAnswered}
                />
              ) : (
                <p key={i} className="note weak">
                  <span className="badge">AI</span>
                  <NoteText text={t} quote={weakQuotes?.[t]} />
                </p>
              );
            })}
          </div>
        </section>
      )}
    </div>
  );
}

/**
 * A conversation's file.
 *
 * The transcript as it happened, with the words that produced ideas highlighted
 * in place — only ever the human's words. Hovering a highlight shows *why* the
 * model read those words as that claim, which is what makes the extraction
 * inspectable rather than something you have to take on faith.
 */
export function ConversationFile({
  sessionId,
  highlightIdea,
  flashQuote,
  onTrace,
  onClose,
  repeatWarning = false,
  unread = false,
  onRead,
  compareWith,
  sharedWords,
  onUserText,
  actions,
  titleMark,
  className,
}: {
  /** A mark after the title, such as the repeat tag when compared. */
  titleMark?: React.ReactNode;
  /** Extra class on the file's root. */
  className?: string;
  /** Read beside a conversation it likely repeats: the other one's words.
   *  Set, the file drops its idea marks, tag and extracted list, and marks
   *  instead the sentences said in both. */
  compareWith?: string;
  /** The words the repeat was flagged on, marked lightly wherever they sit. */
  sharedWords?: Set<string>;
  /** Told this conversation's own words once loaded, for the other side. */
  onUserText?: (text: string) => void;
  /** Buttons for the head, beside the title. */
  actions?: React.ReactNode;
  sessionId: number;
  /** Not read for ideas yet: its empty list is covered by a button that
   *  reads it, since "nothing was recorded" there would be a verdict nobody
   *  has reached. */
  unread?: boolean;
  /** Told once a read started from here has finished. */
  onRead?: () => void;
  /** An idea whose words to go straight to and flash — set when this file was
   *  opened by clicking that idea's quote somewhere else. A citation that
   *  drops you at the top of a transcript has not taken you anywhere. */
  highlightIdea?: number | null;
  /** Words to go to and flash that are not an idea's — a definition's quote,
   *  when the file was opened from the list of definitions. */
  flashQuote?: string;
  /** Pointing at one of these picks it out on the map behind the panel. */
  onTrace?: (ideaId: number | null) => void;
  /** Without it there is no Back button — the side by side view closes as one. */
  onClose?: () => void;
  /** Opened from the repeat warning: tint it, so it is clear this file is being
   *  shown as a suspected duplicate rather than as the one you picked. */
  repeatWarning?: boolean;
}) {
  const [view, setView] = useState<ConversationView | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Which recorded idea is being pointed at, so its source can be shown. */
  const [trace, setTrace] = useState<number | null>(null);
  const transcriptRef = useRef<HTMLDivElement>(null);
  /**
   * An idea opened over this file rather than instead of it.
   *
   * Reading an idea and reading the conversation it came from is one act, and
   * swapping the panel's contents made it two — you lost your place in the
   * transcript to look at something that was meant to sit beside it.
   */
  const [openIdea, setOpenIdea] = useState<number | null>(null);
  /** Read from here during this visit, so the cover can go. */
  const [readHere, setReadHere] = useState(false);
  /** Whichever conversation is being read right now, anywhere — reading is
   *  one at a time, so this one waits on it. */
  const [runningId, setRunningId] = useState<number | null>(null);
  const covered = unread && !readHere;
  const [category, setCategory] = useState(() => categoryOf(sessionId));
  useEffect(() => {
    setCategory(categoryOf(sessionId));
    return onCategoriesChanged(() => setCategory(categoryOf(sessionId)));
  }, [sessionId]);

  useEffect(() => {
    if (!covered) return;
    void extractionProgress()
      .then((p) => setRunningId(p.running?.session_id ?? null))
      .catch(() => {});
    const p = onExtractionProgress((pr) => setRunningId(pr.running?.session_id ?? null));
    return () => {
      void p.then((un) => un());
    };
  }, [covered]);

  function readNow() {
    setRunningId(sessionId);
    extractSession(sessionId)
      .then(() => {
        setReadHere(true);
        void load();
        onRead?.();
      })
      .catch((e) => setError(String(e)))
      .finally(() => setRunningId(null));
  }

  // One entry per idea, with the words it came from.
  const taken = (view?.turns ?? [])
    .flatMap((t) => t.segments)
    .filter((s) => s.idea_id !== null)
    .reduce<{ ideaId: number; title: string; quote: string; reasoning: string }[]>((acc, s) => {
      if (acc.some((a) => a.ideaId === s.idea_id)) return acc;
      acc.push({
        ideaId: s.idea_id!,
        title: s.title || s.claim || "",
        quote: s.text,
        reasoning: s.reasoning ?? "",
      });
      return acc;
    }, []);

  /**
   * Bring the words an idea came from into view, in the middle of the pane.
   *
   * Pointing at an entry is asking "where did this come from"; answering with
   * a highlight somewhere off-screen is not an answer. Centred rather than
   * merely scrolled into view, because a span that lands hard against the top
   * edge has no surrounding sentence to read it against — and the surrounding
   * sentence is the point.
   */
  function show(ideaId: number): HTMLElement | null {
    const box = transcriptRef.current;
    const mark = box?.querySelector<HTMLElement>(`mark[data-idea="${ideaId}"]`);
    return mark ? centre(mark) : null;
  }

  function centre(mark: HTMLElement): HTMLElement {
    // The transcript's own column is the scroller, not the whole file. It used
    // to be the pane: running the pointer down the list of extracted ideas
    // scrolled the entire page, so the list you were reading slid out from
    // under the pointer as each row answered it.
    const scroller = mark.closest<HTMLElement>(".deep-main");
    if (!scroller) return mark;
    const top =
      mark.getBoundingClientRect().top -
      scroller.getBoundingClientRect().top +
      scroller.scrollTop -
      scroller.clientHeight / 2;
    scroller.scrollTo({ top: Math.max(0, top), behavior: "smooth" });
    return mark;
  }

  /**
   * Go to an idea's words and flash them.
   *
   * Arriving from a citation, the highlight is already one of several on the
   * page and looks like all the others — so it pulses a few times, which is
   * the only thing on a page of static text that the eye goes to on its own.
   * The class is removed afterwards rather than left on: a permanent marker
   * would still be there the next time this file is opened for another
   * reason, pointing at something nobody asked about.
   */
  useEffect(() => {
    if (!view || highlightIdea === null || highlightIdea === undefined) return;
    // After paint: the marks do not exist until the transcript has rendered.
    const id = requestAnimationFrame(() => {
      const mark = show(highlightIdea);
      if (!mark) return;
      setTrace(highlightIdea);
      mark.classList.add("flashing");
      window.setTimeout(() => mark.classList.remove("flashing"), 2600);
    });
    return () => cancelAnimationFrame(id);
    // `show` closes over refs only, and re-running on every render would
    // restart the flash for as long as the file is open.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view, highlightIdea]);

  // A definition's words, found in whichever of the person's turns holds them.
  const quoteHit = useMemo(() => {
    if (!view || !flashQuote) return null;
    for (const turn of view.turns) {
      if (turn.role !== "user") continue;
      const range = locate(turn.segments.map((s) => s.text).join(""), flashQuote);
      if (range) return { turnId: turn.id, range };
    }
    return null;
  }, [view, flashQuote]);

  // Gone to and flashed the same way an idea's words are. The words can run
  // across several segments, so every piece of them flashes together.
  useEffect(() => {
    if (!quoteHit) return;
    const id = requestAnimationFrame(() => {
      const hits = transcriptRef.current?.querySelectorAll<HTMLElement>(".quote-hit");
      if (!hits?.length) return;
      centre(hits[0]);
      hits.forEach((h) => h.classList.add("flashing"));
      window.setTimeout(() => hits.forEach((h) => h.classList.remove("flashing")), 2600);
    });
    return () => cancelAnimationFrame(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [quoteHit]);

  const load = useCallback(
    () => conversationView(sessionId).then(setView).catch((e) => setError(String(e))),
    [sessionId],
  );

  useEffect(() => {
    setView(null);
    void load();
  }, [load]);

  const comparing = compareWith !== undefined;
  const userTextRef = useRef(onUserText);
  userTextRef.current = onUserText;
  useEffect(() => {
    if (!view) return;
    userTextRef.current?.(
      view.turns
        .filter((t) => t.role === "user")
        .map((t) => t.segments.map((s) => s.text).join(""))
        .join("\n"),
    );
  }, [view]);

  // Read somewhere else while open — the queue, or a read started on an
  // earlier visit that was still going when this one began. The transcript
  // was loaded before any ideas existed, so it had no highlights to show and
  // never got them.
  const wasUnread = useRef(unread);
  useEffect(() => {
    if (wasUnread.current && !unread) void load();
    wasUnread.current = unread;
  }, [unread, load]);
  const lastRunning = useRef<number | null>(null);
  useEffect(() => {
    if (lastRunning.current === sessionId && runningId !== sessionId) void load();
    lastRunning.current = runningId;
  }, [runningId, sessionId, load]);

  // Closing the file must not leave a node lit on the map behind it. Held in a
  // ref because the caller passes an inline function: depending on it directly
  // would re-run this cleanup on every render and clear the highlight the
  // moment it was set.
  const traceRef = useRef(onTrace);
  traceRef.current = onTrace;
  useEffect(() => () => traceRef.current?.(null), []);

  // The list of what was taken from this one. Shared by the transcript view and
  // the document view — an import is read back as a document, but what came out
  // of it is the same list either way.
  const aside = view && (
    <aside className={covered ? "deep-aside covered" : "deep-aside"}>
      <h2 className="taken-head">Extracted ideas</h2>
      {covered && (
        <div className="read-cover">
          <button
            className="read-now"
            disabled={runningId !== null}
            onClick={readNow}
          >
            {runningId === sessionId
              ? "Reading…"
              : runningId !== null
                ? "Another is being read…"
                : "Read for ideas"}
          </button>
          <span className="read-cover-note">Not read yet — nothing has been taken from it.</span>
        </div>
      )}
      {taken.length === 0 ? (
        <p className="blurb">
          {covered ? "Not read for ideas yet." : "Nothing was recorded from this one."}
        </p>
      ) : (
        <ul className="list" onMouseLeave={() => onTrace?.(null)}>
          {taken.map((t) => (
            <li key={t.ideaId}>
              <button
                className="row-btn"
                onClick={() => setOpenIdea(t.ideaId)}
                onMouseEnter={() => {
                  setTrace(t.ideaId);
                  onTrace?.(t.ideaId);
                  show(t.ideaId);
                }}
                onMouseLeave={() => {
                  setTrace(null);
                  onTrace?.(null);
                }}
              >
                <span className="dot" />
                <span className="row-main">
                  {t.title}
                  {trace === t.ideaId && (
                    <span className="trace">
                      {/* The quote alone rarely says why it was recorded —
                          the crystallisation is the part that does. Two
                          blocks, not two inline spans: run together on one
                          line the words that were said read as the tail of
                          the sentence explaining them. */}
                      {t.reasoning && <em className="trace-why">{t.reasoning}</em>}
                      <span className="trace-quote">“{t.quote}”</span>
                    </span>
                  )}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}

      <Nudges
        strong={view.strong}
        weak={view.weak}
        weakQuotes={view.weak_quotes}
        sessionId={sessionId}
        sessionAnswers={view.answers}
        onAnswered={() => void load()}
      />
    </aside>
  );

  return (
    // Its own scroll regions rather than one for the whole file: the
    // transcript and the list of what came out of it are two things read
    // against each other, and moving one must not move the other.
    <div className={["pane-inner deep-file", repeatWarning && "repeat-file", className].filter(Boolean).join(" ")}>
      <header className="head">
        {onClose && <button className="btn" onClick={onClose}>← Back</button>}
        {view && (
          <span className="deep-title">
            {/* The same marks the rail gives it, so it reads as the same thing. */}
            {isImportConversation(view.model) && <ImportNote />}
            <span className="muted">{view.title || dateTime(view.started_at)}</span>
            {/* The group rides as a dot in its colour, as in the rail — not a
                word chip. The dot names itself on hover. */}
            {category && !comparing && (
              <span className="group-dot" data-tip={category} aria-label={`Category: ${category}`}>
                <i style={{ background: labelColor(category) }} />
              </span>
            )}
            {titleMark}
          </span>
        )}
        {actions && <span className="deep-actions">{actions}</span>}
      </header>

      {error && <p className="error">{error}</p>}
      {!view ? (
        <p className="muted">Loading…</p>
      ) : isImportConversation(view.model) ? (
        // An import reads as the document it came from, not as a transcript of
        // a conversation that never happened — markdown, in one column, with
        // what was read out of it beside it.
        <div className="deep-split">
          <div className="deep-main">
            <div className="deep-doc">
              {view.turns.map((turn) => (
                <Markdown key={turn.id}>
                  {turn.segments.map((s) => s.text).join("")}
                </Markdown>
              ))}
            </div>
          </div>
          {aside}
        </div>
      ) : (
        <>
          {/* The conversation first, as it happened. What was taken from it sits
              underneath — the record is the thing, and the notes are notes on
              it, not a replacement for it. */}
          <div className="deep-split">
          <div className="deep-main">
          <div className="deep-transcript" ref={transcriptRef}>
            {view.turns.map((turn) => {
              const hit = quoteHit?.turnId === turn.id ? quoteHit.range : null;
              let offset = 0;
              if (comparing && turn.role === "user")
                return (
                  <div key={turn.id} className="turn user">
                    <p className="turn-para">
                      {repeatedSentences(turn.segments.map((s) => s.text).join(""), compareWith).map((part, i) =>
                        part.repeated ? (
                          <mark key={i} className="repeated-part">{part.text}</mark>
                        ) : sharedWords?.size ? (
                          <span key={i}>
                            {markWords(part.text, sharedWords).map((w, j) =>
                              w.hit ? <mark key={j} className="repeated-word">{w.text}</mark> : w.text,
                            )}
                          </span>
                        ) : (
                          <span key={i}>{part.text}</span>
                        ),
                      )}
                    </p>
                  </div>
                );
              return turn.role === "user" ? (
                <div key={turn.id} className="turn user">
                  {paragraphs(turn.segments).map((para, p, all) => (
                  <p key={p} className="turn-para">
                    {/* Numbered only where there is more than one: a lone "1"
                        beside a single paragraph is a label for nothing. They
                        exist so a long turn can be pointed at — "the third
                        paragraph" — which is otherwise impossible in a wall
                        of text with no landmarks. */}
                    {all.length > 1 && <span className="para-n">{p + 1}</span>}
                  {para.map((seg, i) => {
                    const from = offset;
                    offset += seg.text.length;
                    return seg.idea_id === null ? (
                      <span key={i}>{withHit(seg.text, from, hit)}</span>
                    ) : (
                      <mark
                        key={i}
                        className={seg.idea_id === trace ? "extracted lit" : "extracted"}
                        data-idea={seg.idea_id ?? undefined}
                        style={
                          {
                            "--tag-color": labelColor(seg.tag ?? ""),
                          } as CSSProperties
                        }
                        onMouseEnter={(e) => {
                          // Whether the why-hint opens right or left is
                          // decided at the moment it is asked for: opening
                          // right from a mark near the transcript's edge
                          // would run the hint across the boundary where the
                          // extracted-ideas panel sits, and the transcript's
                          // scroll region cuts it off there.
                          const mark = e.currentTarget;
                          const column = mark.closest<HTMLElement>(".deep-main");
                          if (!column) return;
                          const m = mark.getBoundingClientRect();
                          const c = column.getBoundingClientRect();
                          const root =
                            parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
                          mark.classList.toggle("flip", m.left + root * 28 > c.right);
                        }}
                        onClick={() => seg.idea_id && setOpenIdea(seg.idea_id)}
                      >
                        {withHit(seg.text, from, hit)}
                        {seg.reasoning && (
                          <span className="why">
                            <em>{seg.reasoning}</em>
                          </span>
                        )}
                      </mark>
                    );
                  })}
                  </p>
                  ))}
                </div>
              ) : (
                <Reply
                  key={turn.id}
                  text={turn.segments.map((s) => s.text).join("")}
                  digest={turn.digest}
                  stance={STANCE_WORD[view.ai_profile.stance ?? ""]}
                />
              );
            })}
          </div>

          </div>

          {!comparing && aside}
          </div>
        </>
      )}

      {openIdea !== null && (
        // Stacked over this file, not in place of it — closing it puts you back
        // exactly where you were reading.
        <Sheet depth={1} onClose={() => setOpenIdea(null)}>
          <IdeaFile
            ideaId={openIdea}
            // Already reading the conversation this quote came from: going
            // "to" it means closing the idea and flashing the words, not
            // opening a second copy of the file underneath.
            onOpenConversation={(_id, ideaId) => {
              setOpenIdea(null);
              if (ideaId !== undefined) {
                const mark = show(ideaId);
                if (mark) {
                  setTrace(ideaId);
                  mark.classList.add("flashing");
                  window.setTimeout(() => mark.classList.remove("flashing"), 2600);
                }
              }
            }}
            onClose={() => setOpenIdea(null)}
          />
        </Sheet>
      )}
    </div>
  );
}

/**
 * One answer, shown short.
 *
 * Nothing is injected into the conversation to make the assistant terser — it
 * answers at whatever length it likes. The condensing happens afterwards, on the
 * record, and the answer itself is always one click below. Left in full, two or
 * three thousand characters of reply against a sentence of thinking turns the
 * page into somewhere the machine does all the talking.
 */
/**
 * Where a reply shown in part stops.
 *
 * A hard character count cut wherever it landed — usually a few words into
 * the next paragraph, which then sat there visible under the ellipsis,
 * looking like part of the thought it followed. So the cut looks for the last
 * paragraph break inside the budget and ends the preview there; a reply with
 * no paragraph in reach ends at the last whole sentence instead. What is
 * shown is always whole, and the ellipsis says what was left.
 */
function clipReply(text: string, limit = 420): { shown: string; clipped: boolean } {
  if (text.length <= limit) return { shown: text, clipped: false };
  const head = text.slice(0, limit);
  const paragraph = head.lastIndexOf("\n\n");
  if (paragraph > 0) return { shown: head.slice(0, paragraph), clipped: true };
  const sentence = Math.max(head.lastIndexOf(". "), head.lastIndexOf("! "), head.lastIndexOf("? "));
  if (sentence > 0) return { shown: head.slice(0, sentence + 1), clipped: true };
  return { shown: head.trimEnd(), clipped: true };
}

function Reply({
  text,
  digest,
  stance,
}: {
  text: string;
  digest: string | null;
  stance?: string;
}) {
  const [full, setFull] = useState(false);
  const clip = clipReply(text, 420);
  const long = clip.clipped;

  // The sentences that drew on something said before. The short version is
  // written afresh and carries no markers, so without these the recall the
  // chat showed was gone from the record of it.
  const recalls = recallSentences(text);
  const shownIds = new Set(recallSentences(clip.shown).map((r) => r.ideaId));
  const recallNote = (items: typeof recalls) =>
    items.length > 0 && (
      <div className="reply-recall">
        <span className="reply-recall-head">Drew on what you said before</span>
        {items.map((r, i) => (
          <p key={i}>
            <RecallHighlight ideaId={r.ideaId}>{r.sentence}</RecallHighlight>
          </p>
        ))}
      </div>
    );

  if (digest && !full) {
    return (
      <div className="turn assistant">
        {/* Which settings this answer was given under. Two conversations
            that read very differently otherwise look like the same thing
            happening twice, and by the time you are reading the short
            version there is nothing left to tell them apart. */}
        {stance && <span className="stance-tag">{stance}</span>}
        <div className="digest">{digest}</div>
        {recallNote(recalls)}
        <button className="icon-btn expand-toggle" data-tip="Read the answer in full" onClick={() => setFull(true)}>
          <IconChevron />
        </button>
      </div>
    );
  }

  return (
    <div className={`turn assistant${!digest && long && !full ? " clipped" : ""}`}>
      <Markdown>{!digest && long && !full ? `${clip.shown}…` : text}</Markdown>
      {/* Cut short, a recalled sentence past the cut would go unseen. */}
      {!digest && long && !full && recallNote(recalls.filter((r) => !shownIds.has(r.ideaId)))}
      {(digest || long) && (
        <button
          className={`icon-btn expand-toggle${digest || full ? " flip" : ""}`}
          data-tip={digest ? "Show the short version" : full ? "Show less" : `Show all ${text.length} characters`}
          onClick={() => setFull(!full && !digest ? true : false)}
        >
          <IconChevron />
        </button>
      )}
    </div>
  );
}

/**
 * How a recorded AI setting reads on screen.
 *
 * Keyed off whatever the profile happens to hold rather than a fixed set, so
 * a setting added later shows up as soon as it is written — the record is an
 * open map for exactly that reason. An unknown value is simply not named,
 * which is better than inventing a label for it.
 */
const STANCE_WORD: Record<string, string | undefined> = {
  neutral: "default",
  challenge: "pushed back",
  organize: "laid out",
  connect: "connected",
};

/** An idea's file: everything supporting it, and how it has changed. */

/**
 * Whether a margin note says anything the claim does not.
 *
 * A local model asked to read an idea back will sometimes hand back the idea,
 * and a section headed "In the margin" containing the sentence directly above
 * it is worse than no section at all.
 */
function worthShowing(dive: string | null, claim: string): boolean {
  if (!dive || !dive.trim()) return false;
  const flatten = (t: string) =>
    t.toLowerCase().replace(/[^\p{L}\p{N} ]/gu, "").replace(/\s+/g, " ").trim();
  const [d, c] = [flatten(dive), flatten(claim)];
  return !(d === c || d.startsWith(c) || c.startsWith(d));
}

export function IdeaFile({
  ideaId,
  onOpenConversation,
  onClose,
}: {
  ideaId: number;
  /** Go to the conversation a quote came from. The idea comes with it so the
   *  transcript can go straight to those words and flash them, rather than
   *  opening at the top and leaving them to be found. */
  onOpenConversation: (id: number, ideaId?: number) => void;
  onClose: () => void;
}) {
  const [view, setView] = useState<IdeaView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [dive, setDive] = useState<string | null>(null);
  /** A contradiction being settled, opened over this file. */
  const [settling, setSettling] = useState<{
    relationId: number;
    a: { idea_id: number; claim: string };
    b: { idea_id: number; claim: string };
    reasoning?: string;
    resolution?: string;
  } | null>(null);
  /** A settled contradiction being taken back, so the button says so once. */
  const [busyUnsettle, setBusyUnsettle] = useState<number | null>(null);

  const load = () => ideaView(ideaId).then(setView).catch((e) => setError(String(e)));

  // The cached copy only. Nothing here asks a model for one: the button that
  // used to is gone, and an open that quietly spent a model call would be a
  // worse version of the same thing.
  useEffect(() => {
    setDive(null);
    ideaDeepDive(ideaId, false, true).then(setDive).catch(() => {});
  }, [ideaId]);
  useEffect(() => {
    setView(null);
    void load();
  }, [ideaId]);
  /** The tags of the conversations this idea came from. */
  const [tags, setTags] = useState<string[]>([]);
  useEffect(() => {
    if (!view) return;
    const from = new Set(view.evidence.map((e) => e.session_id));
    listSessions(null)
      .then((all) => {
        const seen = new Set<string>();
        for (const s of all) if (from.has(s.id)) for (const t of s.tags) seen.add(t);
        setTags([...seen].sort());
      })
      .catch(() => setTags([]));
  }, [view]);

  return (
    <div className="pane-inner">
      <header className="head">
        <button className="btn" onClick={onClose}>← Back</button>
        {tags.length > 0 && (
          <span className="chat-tags idea-tags">
            {tags.map((t) => (
              <span
                key={t}
                className="tag"
                style={{ color: labelColor(t), borderColor: "currentColor" }}
              >
                {t}
              </span>
            ))}
          </span>
        )}
        {view && view.evidence.length > 1 && (
          <span className="muted">
            across {new Set(view.evidence.map((e) => e.session_id)).size} conversations
          </span>
        )}
      </header>

      {error && <p className="error">{error}</p>}
      {!view ? (
        <p className="muted">Loading…</p>
      ) : (
        <>
          {/* The title, and nothing under it. The claim used to sit here as a
              second line, and it is the same sentence said at greater length —
              two headings for one idea, the second of which reads like a
              quotation and is not one. The claim is still what the notes and
              the question below are written about; it just no longer opens
              the page by repeating its own name. */}
          <h2 className="deep-claim">
            {view.title}
            {/* What settling a contradiction added. Beside the title rather
                than inside the claim: the claim is what the quotes below were
                checked against, and editing it to end an argument would make
                the two disagree. */}
            <Addenda addenda={view.addenda} />
          </h2>

          {/* The words this rests on, first. They used to be at the very
              bottom, under the notes and the reading — which put the model's
              opinion of the idea above the person's own sentence, on the one
              page where the sentence is the evidence for everything else on
              it. Each is the whole citation: what was said, when, and in
              which conversation, and clicking it goes there. */}
          {view.evidence.map((e) => (
            <div key={e.id} className="quote-source">
              {/* Only the quote goes anywhere. The whole card used to be one
                  button, so reading the date — or moving the pointer across
                  on the way to something else — lit up as though the words
                  were about to be left behind. */}
              <blockquote
                role="link"
                tabIndex={0}
                data-tip="Go to this in the conversation"
                onClick={() => onOpenConversation(e.session_id, view.id)}
                onKeyDown={(ev) => {
                  if (ev.key === "Enter" || ev.key === " ") {
                    ev.preventDefault();
                    onOpenConversation(e.session_id, view.id);
                  }
                }}
              >
                {/* The words either side, smaller and dimmer. A quote on its
                    own is the one sentence the model chose, which is exactly
                    the sentence you cannot check it against — whether it
                    means what the claim says depends on what surrounded it.
                    Set back rather than beside: the quote has to stay the
                    thing being read. */}
                {e.before && <span className="quote-context">{e.before}</span>}
                <span className="quote-said">“{e.quote}”</span>
                {e.after && <span className="quote-context">{e.after}</span>}
              </blockquote>
              {/* The footing of the citation: when on the left, where on the
                  right. The conversation's name was the one thing a citation
                  needs and did not have — a date alone does not tell you
                  which piece of thinking this came out of. The loose-match
                  mark sits here too rather than inside the quotation, where
                  it read as a word somebody had said. */}
              <div className="quote-foot">
                <span className="quote-date">{plainDate(e.started_at)}</span>
                {e.normalized && (
                  <span className="tag" data-tip="The words were found with small differences — punctuation or a substituted word.">
                    loose match
                  </span>
                )}
                {e.session_title && <span className="quote-where">{e.session_title}</span>}
              </div>
            </div>
          ))}

          {view.evidence.map((e) => (
            <div key={e.id} className="evidence">
              {e.reasoning && <p className="why-inline">{e.reasoning}</p>}
            </div>
          ))}

          {/* A reading already made for this idea, if there is one. There is
              no button to make one any more: it sat under every idea offering
              the model's opinion of a claim whose own words are three lines
              above, and pressing it was a model call spent on being told what
              you had just read. What is shown here now is only what was
              generated before that button went. */}
          {worthShowing(dive, view.claim) && (
            <section className="dive">
              {/* Through the markdown renderer, not raw paragraphs — the model
                  writes emphasis, lists and occasional headings, and showing
                  its asterisks verbatim reads as broken. */}
              <div className="dive-text">
                <Markdown>{dive!}</Markdown>
              </div>
            </section>
          )}

          {/* Reconciliation has recorded these since it started judging pairs,
              and the map has drawn them — but the idea's own file, the one
              place somebody reads the idea properly, never mentioned them.
              Here, and actionable, because a tension you cannot act on is
              just a complaint. Settled ones stay listed below the open ones:
              a decision you cannot see is a decision you cannot take back. */}
          {view.contradictions
            .filter((c) => !c.resolved)
            .map((c) => (
              <div key={c.relation_id} className="at-odds">
                <p className="at-odds-head">This sits badly with</p>
                <p className="at-odds-claim">{c.other_claim}</p>
                {c.reasoning && <p className="blurb">{c.reasoning}</p>}
                <button
                  className="btn subtle"
                  onClick={() =>
                    setSettling({
                      relationId: c.relation_id,
                      a: { idea_id: view.id, claim: view.claim },
                      b: { idea_id: c.other_id, claim: c.other_claim },
                      reasoning: c.reasoning ?? undefined,
                      resolution: c.resolution ?? undefined,
                    })
                  }
                >
                  Resolve it
                </button>
              </div>
            ))}

          {/* And the ones already dealt with. Quieter, and the action is
              undoing: "both can stand" decided in haste, or a reword made in
              the wrong direction, can be argued with again from here. */}
          {view.contradictions
            .filter((c) => c.resolved)
            .map((c) => (
              <div key={c.relation_id} className="at-odds settled">
                <p className="at-odds-head">Settled with</p>
                <p className="at-odds-claim">{c.other_claim}</p>
                {c.resolution && (
                  <p className="at-odds-stand">
                    <span className="muted">Both stand because </span>
                    {c.resolution}
                  </p>
                )}
                <button
                  className="btn subtle"
                  disabled={busyUnsettle === c.relation_id}
                  data-tip="Argue it again — the line comes back on the map"
                  onClick={() => {
                    setBusyUnsettle(c.relation_id);
                    void unresolveRelation(c.relation_id)
                      .then(load)
                      .catch((e) => setError(String(e)))
                      .finally(() => setBusyUnsettle(null));
                  }}
                >
                  Resolve it again
                </button>
              </div>
            ))}

          {/* The model's notes on the idea, and the small conversations that
              answer them — at the foot of the page, where an answer belongs:
              after the claim, the words it rests on, the reading and the
              tensions, not crowded in among them. */}
          <Nudges
            strong={view.strong}
            weak={view.weak}
            weakQuotes={view.weak_quotes}
            ideaId={view.id}
            answers={view.answers}
            onAnswered={load}
          />

        </>
      )}

      {settling && (
        <Resolve
          a={settling.a}
          b={settling.b}
          relationId={settling.relationId}
          reasoning={settling.reasoning}
          resolution={settling.resolution}
          onClose={() => setSettling(null)}
          onChanged={load}
        />
      )}
    </div>
  );
}
