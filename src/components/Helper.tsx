import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  describeAction,
  findPointable,
  hasPersonalMemories,
  helperSend,
  helperSuggest,
  helperSystem,
  helperWarm,
  isDangerous,
  isSilent,
  nudge,
  onHelperToken,
  onNudge,
  onPoint,
  parseReply,
  runAction,
  type HelperAction,
  type HelperMessage,
} from "../lib/helper";
import { onEscapeLayer } from "../lib/escape";
import { onExtractionProgress } from "../lib/ideas";
import { getSettings, onSettingsChanged } from "../lib/settings";
import Markdown from "./Markdown";

/** The app's own fir, with a face. Eyes shut in concentration while it thinks. */
function Tree({ mood }: { mood: "idle" | "thinking" | "talking" }) {
  return (
    <svg className="helper-tree-svg" viewBox="0 0 40 52" aria-hidden="true">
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
          <g className="helper-eyes">
            <circle cx="16" cy="26" r="1.7" fill="#1d1d1b" />
            <circle cx="24" cy="26" r="1.7" fill="#1d1d1b" />
          </g>
          <path
            className={mood === "talking" ? "helper-mouth talking" : "helper-mouth"}
            d="M17.5 31 Q20 33.4 22.5 31"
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

/** Said for him when he is opened knowing nothing personal yet: he starts. */
const OPENER =
  "(The person just opened you and has not said anything. You know nothing personal about them yet. " +
  "Start the conversation yourself: pick one of their own ideas from the state and ask them one plain, " +
  "curious question about it — what they meant, why it matters to them, where it came from. " +
  "One or two short sentences, no preamble, no actions.)";

/** Added to his instructions for the reply to the answer of his opening question. */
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

const actionBlock = (a: HelperAction) => "```action\n" + JSON.stringify(a) + "\n```";

/**
 * Bubik, the helper: the app's icon at the top left. Click him and he talks
 * in a speech bubble; he also pops out by himself after big moments.
 */
export default function Helper() {
  const [enabled, setEnabled] = useState(true);
  const [open, setOpen] = useState(false);
  const [messages, setMessages] = useState<HelperMessage[]>([]);
  /** Per assistant message index: its action cards. */
  const [cards, setCards] = useState<Record<number, Card[]>>({});
  const [live, setLive] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  /** Ghost text for the next message; Tab takes it. */
  const [suggestion, setSuggestion] = useState("");
  const [error, setError] = useState<string | null>(null);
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
  const writing = live !== null;
  // Thinking until the first word arrives; only then does he bounce.
  const mood = live === null ? "idle" : live === "" ? "thinking" : "talking";

  useEffect(() => {
    void getSettings()
      .then((s) => setEnabled(s.helper !== false))
      .catch(() => {});
    const un = onSettingsChanged((s) => setEnabled(s.helper !== false));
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

  // Opened knowing nothing about the person: he asks first.
  useEffect(() => {
    if (!open || opened.current || messages.length || writing || hasPersonalMemories()) return;
    opened.current = true;
    // Only half the time, so it stays a surprise and not a routine.
    if (Math.random() < 0.5) return;
    void reply([{ role: "user", content: OPENER }], { quiet: true });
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

  async function reply(history: HelperMessage[], opts: { quiet?: boolean; depth?: number; note?: string } = {}): Promise<boolean> {
    let more: string | null = null;
    let next: HelperMessage[] = history;
    setError(null);
    setMessages(history);
    setLive("");
    stuck.current = true;
    const un = await onHelperToken((t) => setLive((l) => (l ?? "") + t));
    try {
      const text = await prepare(false);
      system.current = null; // Whatever happens next may change the state.
      const answer = await helperSend(opts.note ? `${text}\n\n${opts.note}` : text, history);
      next = [...history, { role: "assistant" as const, content: answer }];
      const { actions } = parseReply(answer);
      const at = next.length - 1;
      const shown = actions.filter((a) => !isSilent(a));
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
      if (opts.quiet) setMessages([]);
      else setError(String(e));
      return false;
    } finally {
      un();
      setLive(null);
    }
    if (more) return reply([...next, { role: "user", content: more }], { depth: (opts.depth ?? 0) + 1 });
    return true;
  }

  async function suggest(history: HelperMessage[]) {
    setSuggestion("");
    try {
      const text = await prepare(false);
      const s = (await helperSuggest(text, history)).trim();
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
      const r = await runAction(card.action, { key: card.input });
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
    if (!card?.undoId) return;
    try {
      const r = await runAction({ do: "undo", undo_id: card.undoId });
      patch(at, i, { state: "undone", note: r.note });
      system.current = null;
      setMessages((m) => [...m, { role: "user", content: `(Undone: ${describeAction(card.action)})` }]);
    } catch (e) {
      patch(at, i, { note: String(e) });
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

  return (
    <span
      ref={anchor}
      className={`helper-anchor top${open && !pointing ? " open" : ""}${mood !== "idle" ? ` ${mood}` : ""}${pointing ? " away" : ""}`}
    >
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
          if (!open) void prepare(true);
          setOpen((o) => !o);
        }}
      >
        <Tree mood={mood} />
      </button>

      {open && !pointing && (
        <div className="helper-bubble" role="dialog" aria-label="Bubik">
          <div className="helper-name">Bubik</div>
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
                <div key={at} className="helper-say">
                  <Markdown>{parseReply(m.content).prose || "Here:"}</Markdown>
                  {cards[at]?.map((c, i) => (
                    <div key={i} className={`helper-card ${c.state}`}>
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
                          <button
                            className={isDangerous(c.action) ? "btn danger" : "btn btn-send"}
                            disabled={c.state === "running"}
                            onClick={() => void press(at, i)}
                          >
                            {c.state === "running" ? "Doing it…" : "Do it"}
                          </button>
                        </span>
                      )}
                    </div>
                  ))}
                </div>
              ),
            )}
            {live !== null && (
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
            <Tree mood={mood} />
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
