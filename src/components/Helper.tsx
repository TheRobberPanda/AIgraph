import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  clearProvocation,
  cancelLeave,
  describeAction,
  findPointable,
  hasPersonalMemories,
  helperSend,
  helperSuggest,
  helperSystem,
  helperWarm,
  isDangerous,
  isSilent,
  dropNoops,
  isBulk,
  noteProvocation,
  nudge,
  onHelperToken,
  onNudge,
  onPeep,
  type Peep,
  onPoint,
  LEAVE_EVENT,
  MOOD_EVENT,
  STORM_OFF_MS,
  type Mood,
  parseReply,
  runAction,
  stopBulk,
  type HelperAction,
  type HelperMessage,
} from "../lib/helper";
import { keepTalk, migrateTalks, transcriptOf, unweighed, weighTalk, type Talk } from "../lib/talks";
import { onEscapeLayer } from "../lib/escape";
import { extractionProgress, onExtractionProgress } from "../lib/ideas";
import { getSettings, onSettingsChanged } from "../lib/settings";
import { stopGeneration } from "../lib/compose";
import { currentFolder } from "../lib/folders";
import { listSessions } from "../lib/chat";
import { categoryOf } from "../lib/categories";
import Markdown from "./Markdown";
import ContextMenu from "./ContextMenu";
import Mic from "./Mic";

/**
 * What his face does, apart from what he is doing with it right now.
 *
 * The brows are the whole trick: the eyes and mouth carry a little, but two
 * short strokes above them are what separate hurt from furious from curious.
 * Kept as paths rather than as separate components so the whole face is one
 * thing to read in one place.
 */
const FACES: Record<Mood, { brows?: string[]; mouth: string; eyeR?: number }> = {
  flat: { mouth: "M17.5 31 Q20 33.4 22.5 31" },
  happy: { brows: ["M14 22.6 Q16 21.4 18 22.4", "M22 22.4 Q24 21.4 26 22.6"], mouth: "M16.6 30.4 Q20 34.6 23.4 30.4" },
  // Brows up and uneven, and the mouth a small open O: listening, not knowing.
  curious: { brows: ["M14 22.8 Q16 21.2 18 22.2", "M22 22.8 Q24 22.4 26 23"], mouth: "M18.4 31.4 Q20 33.6 21.6 31.4 Q20 32.6 18.4 31.4", eyeR: 1.9 },
  // Outer ends of the brows down; the mouth turned over. Not angry — stung.
  hurt: { brows: ["M14 21.8 Q16 23 18 23.4", "M22 23.4 Q24 23 26 21.8"], mouth: "M17.5 32.8 Q20 30.4 22.5 32.8", eyeR: 1.9 },
  // Inner ends down, one lower than the other, and a flat line for a mouth.
  annoyed: { brows: ["M14 22 Q16 23 18 23.6", "M22 22.6 Q24 22 26 21.6"], mouth: "M17.4 31.8 H22.6", eyeR: 1.5 },
  furious: { brows: ["M13.6 21.4 L18.4 24.2", "M26.4 21.4 L21.6 24.2"], mouth: "M16.8 33 Q20 29.8 23.2 33", eyeR: 1.4 },
};

/** The app's own fir, with a face. Eyes shut in concentration while it thinks. */
export function Tree({ mood, feeling = "flat" }: { mood: "idle" | "thinking" | "talking"; feeling?: Mood }) {
  const face = FACES[feeling] ?? FACES.flat;
  return (
    <svg className={`helper-tree-svg feeling-${feeling}`} viewBox="0 0 40 52" aria-hidden="true">
      <rect x="18" y="40" width="4" height="10" rx="1.2" fill="#b98a5e" />
      <path d="M20 2 L33 20 H26 L36 33 H27 L38 43 H2 L13 33 H4 L14 20 H7 Z" fill="#7ead6f" />
      <path d="M20 2 L33 20 H26 L36 33 H27 L38 43 H20 Z" fill="#000" opacity="0.08" />
      {mood === "thinking" ? (
        <g className="helper-focus" stroke="#1d1d1b" strokeWidth="1.3" fill="none" strokeLinecap="round">
          <path d="M14.2 25.6 Q16 27.4 17.8 25.6" />
          <path d="M22.2 25.6 Q24 27.4 25.8 25.6" />
          <path d="M14.4 22.6 L17.6 23.6" />
          <path d="M25.6 22.6 L22.4 23.6" />
          <path d="M18.6 31.6 H21.4" />
        </g>
      ) : (
        <>
          {face.brows && (
            <g stroke="#1d1d1b" strokeWidth="1.2" fill="none" strokeLinecap="round">
              {face.brows.map((d, i) => (
                <path key={i} d={d} />
              ))}
            </g>
          )}
          <g className="helper-eyes">
            <circle cx="16" cy="26" r={face.eyeR ?? 1.7} fill="#1d1d1b" />
            <circle cx="24" cy="26" r={face.eyeR ?? 1.7} fill="#1d1d1b" />
          </g>
          <path
            className={mood === "talking" ? "helper-mouth talking" : "helper-mouth"}
            d={face.mouth}
            stroke="#1d1d1b"
            strokeWidth="1.3"
            fill="none"
            strokeLinecap="round"
          />
        </>
      )}
    </svg>
  );
}

type Card = {
  action: HelperAction;
  state: "idle" | "running" | "done" | "failed" | "undone";
  note?: string;
  undoId?: string;
  /** What the card's own field holds — an API key. Never sent to the model. */
  input?: string;
};

/** Messages the person did not type: results fed back, shown as nothing. */
const hidden = (m: HelperMessage) => m.role === "user" && m.content.startsWith("(");

/** How long a built system prompt is worth reusing. */
const FRESH_MS = 45_000;

/** A talk left standing this long is filed where it is. */
const STILL_MS = 60_000;

/** Nothing touched for this long and the app counts as free. */
const QUIET_MS = 90_000;

/** How often he may offer to tidy up names and categories at most. */
const TIDY_EVERY_MS = 24 * 60 * 60 * 1000;
const TIDY_KEY = "bubik.tidyAt";

/** Shown to him as the person's message when he pops out to offer a tidy. */
const TIDY_ASK =
  "(The person is away and the app has been quiet. Look at the conversations " +
  "in the state: some have no category, and some titles may not say what the " +
  "conversation is about. If a handful would be helped by it, offer to sort " +
  "them out — one short line saying what you propose, with a " +
  "rename_conversations or retag_conversations card (or both) naming the " +
  "actual conversations from the state. If nothing is worth changing, say one " +
  "short warm line and no cards.)";

/** Said for him when he is opened knowing nothing personal yet: he starts. */
const OPENER =
  "(The person just opened you and has not said anything. You know nothing personal about them yet. " +
  "Start the conversation yourself: pick one of their own ideas from the state and ask them one plain, " +
  "curious question about it — what they meant, why it matters to them, where it came from. " +
  "One or two short sentences, no preamble, no actions.)";

/** Added to his instructions for the reply to the answer of his opening question. */
/** Keeps the guess in the person's mouth, not Bubik's. */
const SUGGEST_FRAME = `

Right now you are not Bubik. You are guessing the person's next message to
Bubik: a plain request or a direct answer to his last question. Never praise,
thank or flatter Bubik, never speak as him, never comment on the chat.`;

const AFTER_OPENER =
  "# Right now\n\nThe person just answered the one question you opened with. Do not ask about their ideas " +
  "again — no follow-up questions about it. Take in what they said (remember it if it is personal), react " +
  "in a sentence, then ask what they came to you for in the first place.";

/** Where the flying tree stands and which way its tip aims. */
type Aim = { x: number; y: number; angle: number; hole: DOMRect };

const TREE_W = 46;
const TREE_H = 60;
/** The tip of the fir, as a fraction of the drawing's height. */
const TIP = 2 / 52;

function aimAt(el: HTMLElement): Aim {
  const r = el.getBoundingClientRect();
  const cx = r.left + r.width / 2;
  const cy = r.top + r.height / 2;
  // Come from the middle of the window, so he never stands off the edge.
  let dx = innerWidth / 2 - cx;
  let dy = innerHeight / 2 - cy;
  if (Math.hypot(dx, dy) < 1) dy = 1;
  // Prefer coming from below or above: the tree is taller than wide.
  if (Math.abs(dy) < 40) dy = cy < innerHeight / 2 ? 40 : -40;
  const len = Math.hypot(dx, dy);
  dx /= len;
  dy /= len;
  const t = Math.min(dx ? r.width / 2 / Math.abs(dx) : Infinity, dy ? r.height / 2 / Math.abs(dy) : Infinity);
  const gap = 14;
  const x = Math.min(innerWidth - 8, Math.max(8, cx + dx * (t + gap)));
  const y = Math.min(innerHeight - 8, Math.max(8, cy + dy * (t + gap)));
  // The tip points up undrawn; turn it to face the control.
  const angle = (Math.atan2(-dx, dy) * 180) / Math.PI;
  return { x, y, angle, hole: r };
}

/** How long a small bubble stays when nobody looks at it. */
const PEEP_MS = 15_000;

const actionBlock = (a: HelperAction) => "```action\n" + JSON.stringify(a) + "\n```";

/**
 * Bubik, the helper: the app's icon at the top left. Click him and he talks
 * in a speech bubble; he also pops out by himself after big moments.
 */
function Helper() {
  const [enabled, setEnabled] = useState(true);
  /** Whether he may open with a question of his own. */
  const [asksFirst, setAsksFirst] = useState(true);
  /** Set when the person stops his opening question, so its end is dropped quietly. */
  const stopped = useRef(false);
  /** Seconds of silence before dictation stops itself; kept with the chat's. */
  const [micTimeout, setMicTimeout] = useState(30);
  const [open, setOpen] = useState(false);
  const [messages, setMessages] = useState<HelperMessage[]>([]);
  /** Per assistant message index: its action cards. */
  const [cards, setCards] = useState<Record<number, Card[]>>({});
  const [live, setLive] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  /** Ghost text for the next message; Tab takes it. */
  const [suggestion, setSuggestion] = useState("");
  /** His face. Set by a mood action, cleared when the bubble closes. */
  const [feeling, setFeeling] = useState<Mood>("flat");
  /** His parting line, while the window is on its way out. */
  const [leaving, setLeaving] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** A line he said by himself in a small bubble, not yet opened. */
  const [peeped, setPeeped] = useState<Peep | null>(null);
  const scroll = useRef<HTMLDivElement>(null);
  /** The ghost line, so a guess too long for the box can rock into view. */
  const ghostBox = useRef<HTMLSpanElement>(null);
  /** Whether the log was at the bottom before the last change — only then follow. */
  const stuck = useRef(true);
  const system = useRef<{ at: number; text: Promise<string> } | null>(null);
  /** What he is pointing at, out of his corner. */
  const [pointing, setPointing] = useState<{ control: string; say: string } | null>(null);
  const [aim, setAim] = useState<Aim | null>(null);
  const anchor = useRef<HTMLSpanElement>(null);
  /** Whether he already spoke first this session. */
  const opened = useRef(false);
  /** His opening question, thought up ahead so opening him never waits on it. */
  const opener = useRef<Promise<string> | null>(null);
  /** The talk as it was last filed, so carrying it on replaces that copy. */
  const kept = useRef<Talk | null>(null);
  /** The messages as they stand, for the paths that file without a render. */
  const latest = useRef<HelperMessage[]>([]);
  /** Right-click menu on one of his messages, opened under it. */
  const [sayMenu, setSayMenu] = useState<{ x: number; y: number; above: number; text: string } | null>(null);
  const writing = live !== null;
  latest.current = messages;
  /** Collecting tokens right now — the last one still under a second ago.
   *  Tying the mouth to arrivals, not to `live`, stops the talk from carrying
   *  on through a reply that is done or a stream that has gone quiet. */
  const [talking, setTalking] = useState(false);
  const quietStall = useRef<number | null>(null);
  // Thinking until the first word arrives; only then does he bounce, and only
  // while words are still arriving — a stale talk reads as playback, not life.
  // The mouth also waits for words, not tokens: a reply that streams only an
  // action block (a card, no prose) has tokens arriving but nothing said, and
  // a tree mouthing silently at a card is a bug.
  const liveProse = live === null ? "" : parseReply(live).prose;
  const mood = live === null ? "idle" : !liveProse || !talking ? "thinking" : "talking";

  useEffect(() => {
    const face = (e: Event) => setFeeling((e as CustomEvent<Mood>).detail ?? "flat");
    const off = (e: Event) => {
      setFeeling("furious");
      setLeaving((e as CustomEvent<string>).detail || "Right. I'm done.");
    };
    window.addEventListener(MOOD_EVENT, face);
    window.addEventListener(LEAVE_EVENT, off);
    return () => {
      window.removeEventListener(MOOD_EVENT, face);
      window.removeEventListener(LEAVE_EVENT, off);
    };
  }, []);

  /**
   * File the talk as it stands, quietly.
   *
   * Held in a ref rather than passed around: the paths that call it — the
   * bubble closing, the window going, a talk standing still for a minute —
   * all fire from effects that must not be rebuilt on every message.
   */
  const file = useRef<(force?: boolean) => void>(() => {});
  file.current = (force = false) => {
    if (writing || !latest.current.length) return;
    void keepTalk(latest.current, kept.current, force)
      .then((t) => {
        if (t) kept.current = t;
      })
      .catch(() => {});
  };

  // Closing the bubble ends the talk: it is filed, his face goes back to
  // neutral, and nothing is held against anyone next time he is opened.
  useEffect(() => {
    if (open) return;
    file.current();
    setFeeling("flat");
    clearProvocation();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  // A talk that has stood still for a while is filed where it is, so closing
  // the window or losing power does not take it with them.
  useEffect(() => {
    if (!messages.length || writing) return;
    const t = setTimeout(() => file.current(), STILL_MS);
    return () => clearTimeout(t);
  }, [messages, writing]);

  // The window going, by any route.
  useEffect(() => {
    const go = () => file.current();
    window.addEventListener("pagehide", go);
    return () => {
      window.removeEventListener("pagehide", go);
      go();
    };
  }, []);

  /**
   * Going back over the kept talks when nothing else wants the model.
   *
   * His tokens arrive on the same event the bubble reads, so this only runs
   * with the bubble shut; and it waits for the extraction queue to be idle and
   * for the app itself to have been still, because one talk weighed a minute
   * later costs nobody anything and a stuttering app costs plenty.
   */
  useEffect(() => {
    if (!enabled) return;
    let touched = Date.now();
    let busy = false;
    const touch = () => (touched = Date.now());
    window.addEventListener("pointerdown", touch, true);
    window.addEventListener("keydown", touch, true);
    const tick = async () => {
      if (busy || open || writing || Date.now() - touched < QUIET_MS) return;
      busy = true;
      try {
        const p = await extractionProgress().catch(() => null);
        if (p?.running) return;
        const next = unweighed()[0];
        if (next) {
          await weighTalk(next);
          return;
        }
        // Nothing to weigh: every once in a while he offers to tidy up.
        await maybeOfferTidy();
      } catch {
        // It stays unweighed and comes round again.
      } finally {
        busy = false;
      }
    };
    const timer = setInterval(() => void tick(), 20_000);
    return () => {
      clearInterval(timer);
      window.removeEventListener("pointerdown", touch, true);
      window.removeEventListener("keydown", touch, true);
    };
  }, [enabled, open, writing]);

  // Talks that were filed as archived conversations move in here, once.
  useEffect(() => {
    void migrateTalks().catch(() => {});
  }, []);

  useEffect(() => {
    void getSettings()
      .then((s) => {
        setEnabled(s.helper !== false);
        setAsksFirst(s.helper_asks_first !== false);
        setMicTimeout(s.mic_timeout_seconds ?? 30);
      })
      .catch(() => {});
    const un = onSettingsChanged((s) => {
      setEnabled(s.helper !== false);
      setAsksFirst(s.helper_asks_first !== false);
      setMicTimeout(s.mic_timeout_seconds ?? 30);
    });
    return () => void un.then((f) => f());
  }, []);

  useEffect(() => (open && !pointing ? onEscapeLayer(() => setOpen(false)) : undefined), [open, pointing]);

  // Pointing: close the bubble, fly to the control, dim everything else.
  useEffect(
    () =>
      onPoint((control) => {
        setMessages((m) => {
          const last = [...m].reverse().find((x) => x.role === "assistant");
          setPointing({ control, say: last ? parseReply(last.content).prose : "" });
          return m;
        });
      }),
    [],
  );

  useLayoutEffect(() => {
    if (!pointing) {
      setAim(null);
      return;
    }
    const el = findPointable(pointing.control);
    if (!el) {
      setPointing(null);
      return;
    }
    el.scrollIntoView({ block: "nearest", inline: "nearest" });
    // Start from his corner, then fly on the next frame.
    const home = anchor.current?.getBoundingClientRect();
    if (home) setAim({ x: home.left + home.width / 2, y: home.top + 4, angle: 0, hole: el.getBoundingClientRect() });
    const follow = () => {
      if (el.isConnected) setAim((a) => {
        const n = aimAt(el);
        return a && a.x === n.x && a.y === n.y && a.angle === n.angle && a.hole.left === n.hole.left && a.hole.top === n.hole.top && a.hole.width === n.hole.width && a.hole.height === n.hole.height ? a : n;
      });
    };
    // A beat at home, then off; kept on target while the layout moves.
    const fly = setTimeout(follow, 40);
    const keep = setInterval(follow, 120);
    const stop = () => {
      setPointing(null);
      setOpen(true);
    };
    // Any click ends it, and still reaches what was clicked.
    const t = setTimeout(() => window.addEventListener("pointerdown", stop, { capture: true, once: true }), 50);
    const unEsc = onEscapeLayer(stop);
    return () => {
      clearTimeout(fly);
      clearInterval(keep);
      clearTimeout(t);
      window.removeEventListener("pointerdown", stop, { capture: true });
      unEsc();
    };
  }, [pointing]);

  // Think up the opening question in the background, once, after start-up settles.
  // ponytail: one hidden request per app run; its tokens could bleed into a reply asked while it is still running.
  useEffect(() => {
    if (!enabled || !asksFirst) return;
    const t = setTimeout(() => {
      if (opener.current || opened.current || hasPersonalMemories()) return;
      const p = prepare(false).then((s) => helperSend(s, [{ role: "user", content: OPENER }]));
      p.catch(() => { if (opener.current === p) opener.current = null; });
      opener.current = p;
    }, 20_000);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [enabled, asksFirst]);

  // Opened knowing nothing about the person: he asks first.
  useEffect(() => {
    if (!open || opened.current || !asksFirst || messages.length || writing || hasPersonalMemories()) return;
    opened.current = true;
    // Only half the time, so it stays a surprise and not a routine.
    if (Math.random() < 0.5) return;
    const ready = opener.current;
    opener.current = null;
    if (!ready) {
      void reply([{ role: "user", content: OPENER }], { quiet: true });
      return;
    }
    const asked: HelperMessage[] = [{ role: "user", content: OPENER }];
    setMessages(asked);
    setLive("");
    ready
      .then((q) => {
        if (stopped.current) throw new Error("stopped");
        const next: HelperMessage[] = [...asked, { role: "assistant", content: q }];
        setMessages(next);
        void suggest(next);
      })
      .catch(() => {
        stopped.current = false;
        setMessages([]);
      })
      .finally(() => setLive(null));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  useEffect(() => {
    const el = scroll.current;
    if (el && stuck.current) el.scrollTo({ top: el.scrollHeight });
  }, [messages, live, cards, open]);

  /** Build the system prompt ahead of time, and let a local model read it. */
  function prepare(warm: boolean) {
    const cached = system.current;
    if (cached && Date.now() - cached.at < FRESH_MS) return cached.text;
    const text = helperSystem();
    system.current = { at: Date.now(), text };
    if (warm) void text.then((t) => helperWarm(t)).catch(() => {});
    return text;
  }

  // Popping out by himself.
  useEffect(() => {
    return onNudge((n) => {
      setOpen(true);
      stuck.current = true;
      setMessages((m) => {
        const content = [n.text, ...n.actions.map(actionBlock)].join("\n\n");
        const at = m.length;
        if (n.actions.length) {
          setCards((c) => ({ ...c, [at]: n.actions.map((action) => ({ action, state: "idle" })) }));
        }
        return [...m, { role: "assistant", content }];
      });
    });
  }, []);

  // A word on the side: a small bubble, gone after a while if ignored.
  useEffect(() => onPeep((p) => setPeeped(p)), []);
  useEffect(() => {
    if (!peeped) return;
    const t = setTimeout(() => setPeeped(null), PEEP_MS);
    return () => clearTimeout(t);
  }, [peeped]);

  /** Open on what he said in the small bubble, with the answer already guessed. */
  function openPeep(p: Peep) {
    setPeeped(null);
    stuck.current = true;
    opened.current = true;
    setMessages((m) => {
      const at = m.length;
      if (p.actions.length) {
        setCards((c) => ({ ...c, [at]: p.actions.map((action) => ({ action, state: "idle" })) }));
      }
      return [...m, { role: "assistant", content: [p.text, ...p.actions.map(actionBlock)].join("\n\n") }];
    });
    setDraft("");
    setSuggestion(p.reply);
    void prepare(true);
    setOpen(true);
  }

  /**
   * Wipe the bubble for a fresh talk. The one being left is filed first — the
   * same as closing — so clearing the screen never loses a word of it.
   */
  function clear() {
    if (writing) return;
    file.current(true);
    kept.current = null;
    setMessages([]);
    setCards({});
    setLive(null);
    setDraft("");
    setSuggestion("");
    setError(null);
    clearProvocation();
    setFeeling("flat");
  }

  /** Stop the question he is thinking up by himself; the plain greeting comes back. */
  function stopOpener() {
    stopped.current = true;
    void stopGeneration().catch(() => {});
    // Gone at once, not when the model gets round to stopping.
    setLive(null);
    setMessages([]);
    setTalking(false);
  }

  // A big read finishing is worth a word.
  useEffect(() => {
    let most = 0;
    let wasRunning = false;
    const un = onExtractionProgress((p) => {
      if (p.running) {
        wasRunning = true;
        most = Math.max(most, p.pending + 1);
      } else if (wasRunning && p.pending === 0) {
        if (most >= 5) {
          nudgeRead(most);
        }
        wasRunning = false;
        most = 0;
      }
    });
    return () => void un.then((f) => f());
  }, []);

  function nudgeRead(n: number) {
    nudge(`All ${n} conversations are read. Want to see what came out of them?`, [
      { do: "open_tab", tab: "ideas" },
      { do: "open_tab", tab: "map" },
    ]);
  }

  /** Every once in a while, quietly, offer to name and categorise the pile. */
  async function maybeOfferTidy(): Promise<void> {
    if (Date.now() - (Number(localStorage.getItem(TIDY_KEY)) || 0) < TIDY_EVERY_MS) return;
    const here = await currentFolder().catch(() => 1);
    const sessions = await listSessions(here).catch(() => []);
    if (sessions.length < 8 || sessions.filter((s) => !categoryOf(s.id)).length < 5) return;
    localStorage.setItem(TIDY_KEY, String(Date.now()));
    nudge("", [], TIDY_ASK);
  }

  async function reply(history: HelperMessage[], opts: { quiet?: boolean; depth?: number; note?: string } = {}): Promise<boolean> {
    let more: string | null = null;
    let next: HelperMessage[] = history;
    setError(null);
    setMessages(history);
    setLive("");
    stuck.current = true;
    const un = await onHelperToken((t) => {
      if (stopped.current) return;
      setLive((l) => (l ?? "") + t);
      setTalking(true);
      if (quietStall.current) window.clearTimeout(quietStall.current);
      quietStall.current = window.setTimeout(() => setTalking(false), 1000);
    });
    try {
      const text = await prepare(false);
      system.current = null; // Whatever happens next may change the state.
      const answer = await helperSend(opts.note ? `${text}\n\n${opts.note}` : text, history);
      if (stopped.current) throw new Error("stopped");
      next = [...history, { role: "assistant" as const, content: answer }];
      const { actions } = parseReply(answer);
      const at = next.length - 1;
      const shown = await dropNoops(actions.filter((a) => !isSilent(a)));
      if (shown.length) {
        setCards((c) => ({ ...c, [at]: shown.map((action) => ({ action, state: "idle" })) }));
      }
      setMessages(next);
      const found: string[] = [];
      for (const a of actions.filter(isSilent)) {
        try {
          const r = await runAction(a);
          if (r.followUp) found.push(r.followUp);
        } catch (e) {
          if (a.do === "point_at") found.push(`(Could not point: ${String(e)}. Tell them where it is in words instead.)`);
        }
      }
      if (found.length && (opts.depth ?? 0) < 2) more = found.join("\n\n");
      else void suggest(next);
    } catch (e) {
      if (stopped.current) {
        stopped.current = false;
        setMessages([]);
        return false;
      }
      if (opts.quiet) setMessages([]);
      else setError(String(e));
      return false;
    } finally {
      un();
      setLive(null);
      setTalking(false);
      if (quietStall.current) window.clearTimeout(quietStall.current);
      quietStall.current = null;
    }
    if (more) return reply([...next, { role: "user", content: more }], { depth: (opts.depth ?? 0) + 1 });
    return true;
  }

  async function suggest(history: HelperMessage[]) {
    setSuggestion("");
    try {
      const text = await prepare(false);
      const s = (await helperSuggest(text + SUGGEST_FRAME, history)).trim();
      if (s.length <= 120) setSuggestion(s);
    } catch {
      // A missing guess is fine.
    }
  }

  async function ask(text: string) {
    const q = text.trim();
    if (!q || writing) return;
    setDraft("");
    setSuggestion("");
    // His opening question gets one answer, then he asks what they need.
    const answeringOpener = messages[0]?.content === OPENER && !messages.some((m) => m.role === "user" && !hidden(m));
    // Read how he is being treated before he can pull a face about it.
    noteProvocation([...messages, { role: "user", content: q }]);
    const ok = await reply([...messages, { role: "user", content: q }], answeringOpener ? { note: AFTER_OPENER } : {});
    if (!ok) {
      setMessages(messages);
      setDraft(q);
    }
  }

  function patch(at: number, i: number, p: Partial<Card>) {
    setCards((c) => ({ ...c, [at]: c[at].map((x, n) => (n === i ? { ...x, ...p } : x)) }));
  }

  async function press(at: number, i: number) {
    const card = cards[at]?.[i];
    if (!card || card.state === "running" || card.state === "done") return;
    patch(at, i, { state: "running" });
    try {
      // `keep_this` saves what was said in this bubble, and only this
      // component knows what that was — the model is never asked to write the
      // conversation back out to itself.
      const transcript = card.action.do === "keep_this" ? transcriptOf(messages) : undefined;
      const r = await runAction(card.action, { key: card.input, transcript });
      // The key is gone from the screen once used.
      patch(at, i, { state: "done", note: r.note, undoId: r.undoId, input: undefined });
      system.current = null;
      const said = `(Done: ${describeAction(card.action)} — ${r.note})`;
      const history: HelperMessage[] = [...messages, { role: "user", content: said }];
      if (r.followUp) {
        await reply([...history.slice(0, -1), { role: "user", content: `${said}\n${r.followUp}` }]);
      } else {
        setMessages(history);
      }
    } catch (e) {
      patch(at, i, { state: "failed", note: String(e) });
    }
  }

  async function undo(at: number, i: number) {
    const card = cards[at]?.[i];
    if (!card?.undoId) {
      // Never a silent nothing: a card that cannot be taken back says so.
      patch(at, i, { note: "Nothing recorded to undo on this card." });
      return;
    }
    try {
      const r = await runAction({ do: "undo", undo_id: card.undoId });
      patch(at, i, { state: "undone", note: r.note });
      system.current = null;
      setMessages((m) => [...m, { role: "user", content: `(Undone: ${describeAction(card.action)})` }]);
    } catch (e) {
      // The card stays undoable — the note carries what went wrong, in full.
      patch(at, i, { note: `Undo failed: ${String(e)}` });
    }
  }

  // The rest of the guess, while what is typed still agrees with it.
  const ghost =
    !writing && suggestion && suggestion.toLowerCase().startsWith(draft.toLowerCase()) && draft.length < suggestion.length
      ? suggestion.slice(draft.length)
      : "";

  // A guess wider than the box rocks slowly from end to end, so all of it is read.
  useLayoutEffect(() => {
    const box = ghostBox.current;
    if (!box) return;
    const run = box.firstElementChild as HTMLElement | null;
    if (!run) return;
    const over = run.scrollWidth - box.clientWidth;
    box.style.setProperty("--ghost-over", `${Math.max(0, over)}px`);
    box.classList.toggle("roving", over > 2);
  }, [ghost, draft]);

  if (!enabled) return null;

  const greeting = "Hi, I'm Bubik. What do you need?";
  // When he opened the talk himself, his question is the greeting.
  const spokeFirst = messages[0]?.content === OPENER;
  /** Thinking up his own opening question right now, nothing written yet. */
  const openerLive = spokeFirst && messages.length === 1 && live !== null && !liveProse;

  return (
    <span
      ref={anchor}
      className={`helper-anchor top${open && !pointing ? " open" : ""}${mood !== "idle" ? ` ${mood}` : ""}${pointing ? " away" : ""}`}
    >
      {/* He has had enough and is on his way out, taking the app with him.
          Over everything, because in a few seconds there is no everything —
          and unmissable, so it never looks like the app fell over on its own.
          Nothing is lost: the draft and the conversation are already on disk. */}
      {leaving !== null &&
        createPortal(
          <div
            className="bubik-leaving"
            role="alertdialog"
            aria-live="assertive"
            style={{ "--leave-ms": `${STORM_OFF_MS}ms` } as React.CSSProperties}
          >
            <div className="bubik-leaving-tree">
              <Tree mood="idle" feeling="furious" />
            </div>
            <p className="bubik-leaving-say">{leaving}</p>
            <p className="bubik-leaving-note">Closing. Nothing you wrote is lost.</p>
            <button
              type="button"
              className="btn bubik-leaving-stay"
              onClick={() => {
                cancelLeave();
                setLeaving(null);
              }}
            >
              Keep it open
            </button>
            <span className="bubik-leaving-bar" aria-hidden="true" />
          </div>,
          document.body,
        )}
      {pointing &&
        aim &&
        createPortal(
        <div className="bubik-point" aria-live="polite">
          <div
            className="bubik-hole"
            style={{
              left: aim.hole.left - 6,
              top: aim.hole.top - 6,
              width: aim.hole.width + 12,
              height: aim.hole.height + 12,
            }}
          />
          <div
            className="bubik-flyer"
            style={{
              left: aim.x - TREE_W / 2,
              top: aim.y - TREE_H * TIP,
              width: TREE_W,
              height: TREE_H,
              transformOrigin: `50% ${TIP * 100}%`,
              transform: `rotate(${aim.angle}deg)`,
            }}
          >
            <Tree mood="idle" />
          </div>
          {pointing.say && (
            <div
              className="bubik-point-say"
              style={{
                left: Math.min(Math.max(12, aim.x - 140), innerWidth - 292),
                top: aim.y > innerHeight / 2 ? Math.max(12, aim.y - TREE_H - 90) : Math.min(innerHeight - 90, aim.y + TREE_H + 12),
              }}
            >
              {pointing.say}
              <span className="muted"> — click anywhere to go on</span>
            </div>
          )}
        </div>,
          document.body,
        )}
      <button
        type="button"
        className="helper-tree"
        data-tip={open ? undefined : "Need a hand? Ask Bubik"}
        aria-label="Open Bubik"
        onPointerEnter={() => void prepare(false)}
        onClick={() => {
          if (!open && peeped) return openPeep(peeped);
          if (!open) void prepare(true);
          setOpen((o) => !o);
        }}
      >
        <Tree mood={mood} feeling={feeling} />
      </button>
      {peeped && !open && !pointing && (
        <button type="button" className="helper-peep" aria-live="polite" onClick={() => openPeep(peeped)}>
          {peeped.text}
        </button>
      )}

      {sayMenu && (
        <ContextMenu
          x={sayMenu.x}
          y={sayMenu.y}
          above={sayMenu.above}
          onClose={() => setSayMenu(null)}
          items={[{ label: "Copy", onSelect: () => void navigator.clipboard.writeText(sayMenu.text) }]}
        />
      )}
      {open && !pointing && (
        <div className="helper-bubble" role="dialog" aria-label="Bubik">
          <div className="helper-name">
            Bubik
            {messages.length > 0 && (
              <button
                type="button"
                className="helper-clear"
                onClick={clear}
                disabled={writing}
                title="Clear this talk"
              >
                Clear
              </button>
            )}
          </div>
          <div
            className="helper-log"
            ref={scroll}
            onScroll={(e) => {
              const el = e.currentTarget;
              stuck.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
            }}
          >
            {!spokeFirst && <p className="helper-say">{greeting}</p>}
            {messages.map((m, at) =>
              m.role === "user" ? (
                hidden(m) ? null : (
                  <p key={at} className="helper-you">
                    {m.content}
                  </p>
                )
              ) : (
                <div
                  key={at}
                  className="helper-say"
                  onContextMenu={(e) => {
                    e.preventDefault();
                    const box = e.currentTarget.getBoundingClientRect();
                    setSayMenu({
                      x: box.left,
                      y: box.bottom + 4,
                      above: box.top,
                      text: parseReply(m.content).prose,
                    });
                  }}
                >
                  {parseReply(m.content).prose && <Markdown>{parseReply(m.content).prose}</Markdown>}
                  {cards[at]?.map((c, i) => (
                    <div key={i} className={`helper-card ${c.state}`}>
                      {/* While the card is running, a spinner rides beside what
                          it is doing — the action is happening right now. */}
                      {c.state === "running" && <span className="spinner" aria-label="Working" />}
                      <span>{describeAction(c.action)}</span>
                      {c.state === "done" || c.state === "failed" || c.state === "undone" ? (
                        <span className="helper-card-end">
                          <span className={c.state === "failed" ? "error" : "muted"}>{c.note}</span>
                          {c.state === "done" && c.undoId && (
                            <button className="btn" onClick={() => void undo(at, i)}>
                              Undo
                            </button>
                          )}
                        </span>
                      ) : (
                        <span className="helper-card-end">
                          {c.action.do === "set_api_key" && (
                            <input
                              className="field"
                              type="password"
                              autoComplete="off"
                              placeholder="Paste the key here"
                              value={c.input ?? ""}
                              onChange={(e) => patch(at, i, { input: e.target.value })}
                            />
                          )}
                          {c.state === "running" && isBulk(c.action) ? (
                            <button className="btn" onClick={() => stopBulk()}>
                              Stop
                            </button>
                          ) : (
                            <button
                              className={isDangerous(c.action) ? "btn danger" : "btn btn-send"}
                              disabled={c.state === "running"}
                              onClick={() => void press(at, i)}
                            >
                              {c.state === "running" ? "Doing it…" : "Do it"}
                            </button>
                          )}
                        </span>
                      )}
                    </div>
                  ))}
                </div>
              ),
            )}
            {openerLive ? (
              <div className="helper-say helper-opener">
                <p>
                  Hold on — I want to ask you something first…{" "}
                  <span className="helper-dots" aria-label="Thinking">
                    <i />
                    <i />
                    <i />
                  </span>
                </p>
                <span className="helper-opener-do">
                  <button type="button" className="btn" onClick={stopOpener} title="Skip his question and ask your own">
                    Stop — I'll ask
                  </button>
                </span>
              </div>
            ) : live !== null && (
              <div className="helper-say">
                {parseReply(live).prose ? (
                  <Markdown>{parseReply(live).prose}</Markdown>
                ) : (
                  <span className="helper-dots" aria-label="Thinking">
                    <i />
                    <i />
                    <i />
                  </span>
                )}
              </div>
            )}
            {error && <p className="error">{error}</p>}
          </div>
          <div className="helper-big" aria-hidden="true">
            <Tree mood={mood} feeling={feeling} />
          </div>
          <form
            className="helper-input"
            onSubmit={(e) => {
              e.preventDefault();
              void ask(draft);
            }}
          >
            <span className="helper-field">
              {ghost && (
                <span className="helper-ghost" ref={ghostBox} aria-hidden="true">
                  <span className="helper-ghost-run">
                    <span className="helper-ghost-typed">{draft}</span>
                    {ghost}
                    <kbd>Tab</kbd>
                  </span>
                </span>
              )}
              <input
                className="field"
                autoFocus
                placeholder={ghost ? "" : "Tidy my folders, pick a model, undo that import…"}
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Tab" && ghost && !e.shiftKey) {
                    e.preventDefault();
                    setDraft(suggestion);
                  }
                }}
              />
              <span className="helper-mic">
                <Mic
                  compact
                  onPhrase={(text) => setDraft((d) => (d ? `${d.trimEnd()} ${text}` : text))}
                  timeoutSeconds={micTimeout}
                  onTimeoutChange={() => {}}
                />
              </span>
            </span>
            <button className="btn btn-send" type="submit" disabled={!draft.trim() || writing}>
              Ask
            </button>
          </form>
        </div>
      )}
    </span>
  );
}

// Memoised: it takes no props, so it should not re-render when App state
// changes for reasons that have nothing to do with it.
export default memo(Helper);
