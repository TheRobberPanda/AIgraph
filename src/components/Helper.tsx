import { useEffect, useRef, useState } from "react";
import {
  describeAction,
  helperSend,
  helperSuggest,
  helperSystem,
  helperWarm,
  isDangerous,
  isSilent,
  nudge,
  onHelperToken,
  onNudge,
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
  /** Whether the log was at the bottom before the last change — only then follow. */
  const stuck = useRef(true);
  const system = useRef<{ at: number; text: Promise<string> } | null>(null);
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

  useEffect(() => (open ? onEscapeLayer(() => setOpen(false)) : undefined), [open]);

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

  async function reply(history: HelperMessage[]) {
    setError(null);
    setMessages(history);
    setLive("");
    stuck.current = true;
    const un = await onHelperToken((t) => setLive((l) => (l ?? "") + t));
    try {
      const text = await prepare(false);
      system.current = null; // Whatever happens next may change the state.
      const answer = await helperSend(text, history);
      const next = [...history, { role: "assistant" as const, content: answer }];
      const { actions } = parseReply(answer);
      const at = next.length - 1;
      const shown = actions.filter((a) => !isSilent(a));
      if (shown.length) {
        setCards((c) => ({ ...c, [at]: shown.map((action) => ({ action, state: "idle" })) }));
      }
      setMessages(next);
      void suggest(next);
      for (const a of actions.filter(isSilent)) void runAction(a).catch(() => {});
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      un();
      setLive(null);
    }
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
    const ok = await reply([...messages, { role: "user", content: q }]);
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

  if (!enabled) return null;

  // The rest of the guess, while what is typed still agrees with it.
  const ghost =
    !writing && suggestion && suggestion.toLowerCase().startsWith(draft.toLowerCase()) && draft.length < suggestion.length
      ? suggestion.slice(draft.length)
      : "";

  const greeting = "Hi, I'm Bubik. What do you need?";

  return (
    <span className={`helper-anchor top${open ? " open" : ""}${mood !== "idle" ? ` ${mood}` : ""}`}>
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

      {open && (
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
            <p className="helper-say">{greeting}</p>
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
          <form
            className="helper-input"
            onSubmit={(e) => {
              e.preventDefault();
              void ask(draft);
            }}
          >
            <span className="helper-field">
              {ghost && (
                <span className="helper-ghost" aria-hidden="true">
                  <span className="helper-ghost-typed">{draft}</span>
                  {ghost}
                  <kbd>Tab</kbd>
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
