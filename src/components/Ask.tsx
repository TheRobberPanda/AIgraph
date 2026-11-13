import { useRememberedText } from "../lib/remembered";
import { memo, useCallback, useEffect, useRef, useState } from "react";
import { askClear, askLoad, askSend, onAskReasoning, onAskToken } from "../lib/ask";
import { STALL_MS } from "../lib/waiting";
import { stopGeneration, type Packed } from "../lib/compose";
import { getSettings, onSettingsChanged, saveSettings, type Preset } from "../lib/settings";
import { REASONING_REFUSED, wantsReasoning } from "../lib/chat";
import { enableReasoningFor } from "../lib/notice";
import { listFolders, type Folder } from "../lib/folders";
import { useUndoable } from "../lib/undo";
import Markdown from "./Markdown";
import Select from "./Select";
import { longDate } from "../lib/format";
import { IconCheck, IconChevron, IconClose, IconFolder, IconPencil, IconPlus, IconRepeat, IconSend, IconStop } from "./Icons";
import "../styles/workbench.css";
import "../styles/ask.css";

interface Turn {
  asked: string;
  answer: string;
}

/** A question that was answered, kept for the rail. */
interface Asked {
  id: string;
  asked: string;
  answer: string;
  /** Which folder it was asked of; null is every folder. */
  folder: number | null;
  at: string;
}

/**
 * Where past questions are kept. The backend's ask conversation is cleared
 * whenever the folder changes, so this is the only record of what was asked.
 */
const ASKED_KEY = "aigraph-asked";
const ASKED_MAX = 200;

function loadAsked(): Asked[] {
  try {
    const raw = JSON.parse(localStorage.getItem(ASKED_KEY) ?? "[]");
    return Array.isArray(raw) ? raw : [];
  } catch {
    return [];
  }
}

function storeAsked(list: Asked[]) {
  try {
    localStorage.setItem(ASKED_KEY, JSON.stringify(list.slice(0, ASKED_MAX)));
  } catch {
    // Full or blocked: the rail just forgets on restart.
  }
}

/**
 * What the page is in the middle of, kept outside it. Leaving for another tab
 * unmounts the page; a question still being answered carries on, and coming
 * back shows it where it was rather than an empty page.
 */
const kept = new Map<string, unknown>();
const watchers = new Map<string, Set<() => void>>();

function useKept<T>(key: string, init: () => T): [T, (v: T | ((prev: T) => T)) => void] {
  if (!kept.has(key)) kept.set(key, init());
  const [, redraw] = useState(0);
  useEffect(() => {
    const again = () => redraw((n) => n + 1);
    let set = watchers.get(key);
    if (!set) watchers.set(key, (set = new Set()));
    set.add(again);
    return () => {
      set.delete(again);
    };
  }, [key]);
  const put = useCallback(
    (v: T | ((prev: T) => T)) => {
      const next = typeof v === "function" ? (v as (prev: T) => T)(kept.get(key) as T) : v;
      kept.set(key, next);
      watchers.get(key)?.forEach((f) => f());
    },
    [key],
  );
  return [kept.get(key) as T, put];
}

/** When anything last came back, for noticing a model that has gone quiet. */
const lastChunk = { current: 0 };
/** Whether this question has had anything back yet. A local model reading a
 *  long folder sends nothing for minutes while it prefills, and is not stalled. */
const firstChunk = { current: false };
/** Bumped per question, and on giving up — a request let go of can still
 *  settle later, and must not touch the page when it does. */
const exchange = { current: 0 };
/** Which folder the kept thread and material belong to. */
const loadedFor: { current: number | null | undefined } = { current: undefined };

/** Streamed text lands in the kept thread whether or not the page is shown,
 *  so the listener is started once and never let go. */
let listening = false;
function listenForTokens() {
  if (listening) return;
  listening = true;
  void onAskToken((text) => {
    lastChunk.current = Date.now();
    firstChunk.current = true;
    const t = (kept.get("thread") as Turn[] | undefined) ?? [];
    if (t.length === 0) return;
    const next = [...t];
    next[next.length - 1] = { ...next[next.length - 1], answer: next[next.length - 1].answer + text };
    kept.set("thread", next);
    watchers.get("thread")?.forEach((f) => f());
  });
  void onAskReasoning(() => {
    lastChunk.current = Date.now();
    firstChunk.current = true;
  });
}

/** The folder picker's value for "every folder at once". */
const ALL = "all";

/** A first guess at what to call a kept question, from the question itself:
 *  one line, no trailing punctuation, short enough to read on a button. */
function suggestPresetName(question: string): string {
  const clean = question.trim().replace(/\s+/g, " ").replace(/[?.!]+$/, "");
  const short = clean.length > 48 ? `${clean.slice(0, 45).trimEnd()}…` : clean;
  return short.charAt(0).toUpperCase() + short.slice(1);
}

/**
 * Asking a folder anything.
 *
 * The map and the ideas are what was taken out of the conversations; Make
 * turns them into a document. This is the plainer thing in between: a
 * question, answered from what was actually said, read here and not filed.
 * The folder is chosen on the page rather than taken from the one being
 * worked in, because the question is often about somewhere else.
 */
function Ask({ initialFolder, local }: { initialFolder: number; local: boolean }) {
  const [folder, setFolder] = useKept<number | null>("folder", () => initialFolder);
  const [folders, setFolders] = useState<Folder[]>([]);
  const [packed, setPacked] = useKept<Packed | null>("packed", () => null);
  const [presets, setPresets] = useState<Preset[]>([]);
  const [thread, setThread] = useKept<Turn[]>("thread", () => []);
  const [draft, setDraft] = useRememberedText("draft.ask");
  const undoDraft = useUndoable(draft, setDraft);
  const [busy, setBusy] = useKept("busy", () => false);
  const [error, setError] = useKept<string | null>("error", () => null);
  const failed = useRef<string | null>(null);
  /** Writing a new question to keep as a button, or removing old ones. */
  const [adding, setAdding] = useState(false);
  /** The preset being edited (its name and prompt), when one is. */
  const [editing, setEditing] = useState<Preset | null>(null);
  const [editName, setEditName] = useState("");
  const [editPrompt, setEditPrompt] = useState("");
  /** The "Preset" dropdown: which preset questions hide behind it. */
  const [presetOpen, setPresetOpen] = useState(false);
  const presetRef = useRef<HTMLDivElement>(null);
  /** The history panel, when the pane is too narrow to show it beside the chat. */
  const [sideOpen, setSideOpen] = useState(false);
  const [newName, setNewName] = useState("");
  const [newPrompt, setNewPrompt] = useRememberedText("draft.ask.newPrompt");
  const endRef = useRef<HTMLDivElement>(null);
  /** Every question answered here, newest first. */
  const [asked, setAsked] = useState<Asked[]>(loadAsked);
  /** A past question clicked in the rail of another folder, put back into
   *  the chat once that folder has loaded. */
  const restoring = useRef<Asked | null>(null);
  /** The folder, as the ask callback sees it when the answer lands. */
  const folderRef = useRef(folder);
  folderRef.current = folder;

  useEffect(() => {
    void listFolders().then(setFolders).catch(() => {});
    void getSettings().then((s) => setPresets(s.ask_presets ?? []));
    const p = onSettingsChanged((s) => setPresets(s.ask_presets ?? []));
    return () => {
      void p.then((un) => un());
    };
  }, []);

  useEffect(() => {
    if (!presetOpen) return;
    const onDown = (e: MouseEvent) => {
      if (presetRef.current && !presetRef.current.contains(e.target as Node)) setPresetOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setPresetOpen(false);
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [presetOpen]);

  // A different folder is different material, so the answers about the last
  // one go with it.
  useEffect(() => {
    // Back from another tab: the same folder, so what was there stays.
    if (loadedFor.current === folder) return;
    loadedFor.current = folder;
    setPacked(null);
    const back = restoring.current;
    restoring.current = null;
    setThread(back ? [{ asked: back.asked, answer: back.answer }] : []);
    setError(null);
    askLoad(folder)
      .then(setPacked)
      .catch((e) => setError(String(e)));
  }, [folder]);

  useEffect(listenForTokens, [setThread]);

  // A model that has gone silent — a local server that died, a request lost
  // on the way — would otherwise leave the page waiting with the box locked.
  useEffect(() => {
    if (!busy) return;
    const id = setInterval(() => {
      if (Date.now() - lastChunk.current < STALL_MS) return;
      if (local && !firstChunk.current) return;
      exchange.current++;
      void stopGeneration().catch(() => {});
      setBusy(false);
      setThread((t) => (t.length > 0 && !t[t.length - 1].answer ? t.slice(0, -1) : t));
      setError("The model stopped answering, so the wait was called off. Ask again to retry.");
    }, 1000);
    return () => clearInterval(id);
  }, [busy, local]);

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [thread]);

  const ask = useCallback(async (question: string) => {
    const text = question.trim();
    if (!text) return;
    const mine = ++exchange.current;
    lastChunk.current = Date.now();
    firstChunk.current = false;
    setError(null);
    setBusy(true);
    setDraft("");
    setThread((t) => [...t, { asked: text, answer: "" }]);
    let retry = false;
    try {
      const reply = await askSend(text);
      if (exchange.current !== mine) return;
      // The whole reply, in place of what streamed: a stop keeps what had
      // arrived, and this is that, exactly.
      setThread((t) => {
        const next = [...t];
        next[next.length - 1] = { ...next[next.length - 1], answer: reply };
        return next;
      });
      if (reply.trim()) {
        const entry: Asked = {
          id: `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`,
          asked: text,
          answer: reply,
          folder: folderRef.current,
          at: new Date().toISOString(),
        };
        setAsked((list) => {
          const next = [entry, ...list];
          storeAsked(next);
          return next;
        });
      }
    } catch (e) {
      if (exchange.current !== mine) return;
      retry = await enableReasoningFor(e).catch(() => false);
      if (!retry) {
        failed.current = text;
        setError(String(e));
      }
      setThread((t) => t.slice(0, -1));
    } finally {
      if (exchange.current === mine) setBusy(false);
    }
    if (retry) void ask(text);
  }, []);

  async function savePresets(next: Preset[]) {
    try {
      const current = await getSettings();
      await saveSettings({ ...current, ask_presets: next });
      setPresets(next);
    } catch (e) {
      setError(String(e));
    }
  }

  async function addPreset() {
    const name = newName.trim();
    const prompt = newPrompt.trim();
    if (!name || !prompt) return;
    await savePresets([
      ...presets,
      { id: `ask-own-${Date.now().toString(36)}`, name, prompt, format: "markdown" },
    ]);
    setAdding(false);
    setNewName("");
    setNewPrompt("");
  }

  async function saveEditPreset() {
    const name = editName.trim();
    const prompt = editPrompt.trim();
    if (!editing || !name || !prompt) return;
    await savePresets(
      presets.map((p) => (p.id === editing.id ? { ...p, name, prompt } : p)),
    );
    setEditing(null);
  }

  const options = [
    { value: ALL, label: "Every folder" },
    ...folders.map((f) => ({
      value: String(f.id),
      label: f.name,
      meta: `${f.session_count}`,
    })),
  ];
  const where =
    folder === null ? "every folder" : (folders.find((f) => f.id === folder)?.name ?? "this folder");
  const empty = packed !== null && packed.conversations === 0;

  const folderLabel = (id: number | null) =>
    id === null ? "Every folder" : (folders.find((f) => f.id === id)?.name ?? "A folder");

  /** Whether a question is already kept as a preset button. Compared on the
   *  wording itself, which is what a preset is. */
  const keptAsPreset = (question: string) =>
    presets.some((p) => p.prompt.trim() === question.trim());

  /** Open the "keep a new question" form with this question in it, so it can be
   *  named before it is saved. */
  const keepQuestion = (question: string) => {
    setEditing(null);
    setAdding(true);
    setNewName(suggestPresetName(question));
    setNewPrompt(question);
  };

  const askDisabled = busy || !packed || empty;
  const chipAsk = (p: Preset) => {
    setAdding(false);
    void ask(p.prompt);
  };

  return (
    <div className="wb-shell">
      <div className={sideOpen ? "wb-grid side-open" : "wb-grid"}>
        <section className="wb-main">
          <header className="wb-head">
            <div className="wb-scope">
              <Select
                value={folder === null ? ALL : String(folder)}
                options={options}
                icon={<IconFolder />}
                tip="Which conversations the question is asked of"
                onChange={(v) => setFolder(v === ALL ? null : Number(v))}
              />
              {packed && (
                <span className="row-meta">
                  {packed.conversations} {packed.conversations === 1 ? "conversation" : "conversations"}
                  {packed.dropped > 0 && ` · ${packed.dropped} too old to fit`}
                </span>
              )}
            </div>
            <div className="wb-head-end">
              <button
                className="wb-sidebtn"
                aria-expanded={sideOpen}
                aria-label="Questions asked before"
                data-tip="Questions asked before"
                onClick={() => setSideOpen((o) => !o)}
              >
                <IconChevron className="wb-sidebtn-icon" />
                {asked.length} asked
              </button>
            </div>
          </header>

          {/* The kept questions, one click each. Hovering one shows edit and
              remove. */}
          <div className="wb-chips">
            {presets.map((p) => (
              <span key={p.id} className="wb-chip">
                <button
                  className="wb-chip-main"
                  disabled={askDisabled}
                  data-tip={p.prompt}
                  onClick={() => chipAsk(p)}
                >
                  <span className="wb-chip-label">{p.name}</span>
                </button>
                <span className="wb-chip-actions">
                  <button
                    className="icon-btn"
                    data-tip="Edit this question"
                    aria-label={`Edit ${p.name}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      setAdding(false);
                      setEditing(p);
                      setEditName(p.name);
                      setEditPrompt(p.prompt);
                    }}
                  >
                    <IconPencil />
                  </button>
                  <button
                    className="icon-btn"
                    data-tip="Remove this question"
                    aria-label={`Remove ${p.name}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      void savePresets(presets.filter((x) => x.id !== p.id));
                    }}
                  >
                    <IconClose />
                  </button>
                </span>
              </span>
            ))}
            <span className={adding ? "wb-chip new on" : "wb-chip new"}>
              <button
                className="wb-chip-main"
                title={presets.length === 0 ? "No saved questions yet." : undefined}
                aria-description={presets.length === 0 ? "No saved questions yet." : undefined}
                onClick={() => {
                  setEditing(null);
                  setAdding((v) => !v);
                }}
              >
                <IconPlus />
                <span className="wb-chip-label">Keep a new question</span>
              </button>
            </span>
          </div>

          <div className="wb-column wb-top">
            {adding && (
              <div className="wb-form">
                <input
                  className="field"
                  autoFocus
                  placeholder="What the button says — “Who do I keep mentioning?”"
                  value={newName}
                  onChange={(e) => setNewName(e.target.value)}
                />
                <textarea
                  className="field preset-prompt"
                  rows={3}
                  placeholder="The question itself, in full."
                  value={newPrompt}
                  onChange={(e) => setNewPrompt(e.target.value)}
                />
                <div className="wb-form-row">
                  <button
                    className="btn"
                    disabled={!newName.trim() || !newPrompt.trim()}
                    onClick={() => void addPreset()}
                  >
                    Keep it
                  </button>
                </div>
              </div>
            )}

            {editing && (
              <div className="wb-form">
                <input
                  className="field"
                  placeholder="What the button says — “Who do I keep mentioning?”"
                  value={editName}
                  onChange={(e) => setEditName(e.target.value)}
                />
                <textarea
                  className="field preset-prompt"
                  rows={3}
                  placeholder="The question itself, in full."
                  value={editPrompt}
                  onChange={(e) => setEditPrompt(e.target.value)}
                />
                <div className="wb-form-row">
                  <button
                    className="btn"
                    disabled={!editName.trim() || !editPrompt.trim()}
                    onClick={() => void saveEditPreset()}
                  >
                    Save
                  </button>
                  <button className="btn subtle" onClick={() => setEditing(null)}>
                    Cancel
                  </button>
                </div>
              </div>
            )}

            {error && (
              <p className="error">
                {wantsReasoning(error) ? REASONING_REFUSED : error}
                {wantsReasoning(error) && (
                  <button
                    className="btn error-action"
                    onClick={async () => {
                      const again = failed.current;
                      failed.current = null;
                      try {
                        await saveSettings({ ...(await getSettings()), reasoning: true });
                      } catch (e) {
                        setError(String(e));
                        return;
                      }
                      setError(null);
                      if (again) void ask(again);
                    }}
                  >
                    Turn reasoning on and ask again
                  </button>
                )}
              </p>
            )}
          </div>

          <div className="wb-scroll">
            <div className="wb-column">
              {thread.length === 0 && packed && (
                <div className="wb-empty">
                  {empty ? (
                    <strong className="wb-empty-title">Nothing has been said in {where} yet.</strong>
                  ) : (
                    <>
                      <strong className="wb-empty-title">Ask anything.</strong>
                      <span className="wb-empty-sub">Everything said in {where} is in front of the model.</span>
                      {presets.length > 0 && (
                        <div className="wb-suggest">
                          {presets.slice(0, 4).map((p) => (
                            <button
                              key={p.id}
                              className="wb-suggest-card"
                              disabled={askDisabled}
                              data-tip={p.prompt}
                              onClick={() => chipAsk(p)}
                            >
                              {p.name}
                            </button>
                          ))}
                        </div>
                      )}
                    </>
                  )}
                </div>
              )}
              {thread.map((x, i) => (
                <div key={i} className="wb-turn">
                  <p className="wb-asked">{x.asked}</p>
                  <div className="wb-answer">
                    {x.answer ? <Markdown plain>{x.answer}</Markdown> : <span className="spinner" aria-hidden="true" />}
                  </div>
                  {/* Only under an answer: a turn still arriving has nothing to
                      repeat or keep yet. */}
                  {x.answer && (
                    <div className="wb-actions">
                      <button
                        className="btn subtle"
                        disabled={busy || !packed || empty}
                        data-tip="Ask this question again"
                        onClick={() => void ask(x.asked)}
                      >
                        <IconRepeat />
                        <span className="btn-label">Ask again</span>
                      </button>
                      {keptAsPreset(x.asked) ? (
                        <button
                          className="btn subtle"
                          disabled
                          data-tip="This question is already one of your presets"
                        >
                          <IconCheck />
                          <span className="btn-label">Already a preset</span>
                        </button>
                      ) : (
                        <button
                          className="btn subtle"
                          data-tip="Keep this question as a one-click preset"
                          onClick={() => keepQuestion(x.asked)}
                        >
                          <IconPlus />
                          <span className="btn-label">Add to preset</span>
                        </button>
                      )}
                    </div>
                  )}
                </div>
              ))}
              <div ref={endRef} />
            </div>
          </div>

          <div className="wb-dock">
            <div className="wb-column">
              <div className="wb-composer">
                <textarea
                  value={draft}
                  placeholder={packed ? `Ask ${where} something` : "Loading the folder…"}
                  disabled={!packed || busy || empty}
                  rows={2}
                  onChange={(e) => setDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (undoDraft(e)) return;
                    if (e.key === "Enter" && !e.shiftKey) {
                      e.preventDefault();
                      void ask(draft);
                    }
                  }}
                />
                <div className="wb-composer-bar">
                  {thread.length > 0 && (
                    <button
                      className="btn"
                      disabled={busy}
                      data-tip="Forget these questions and start again with the same folder"
                      onClick={() => {
                        void askClear();
                        setThread([]);
                      }}
                    >
                      Start again
                    </button>
                  )}
                  {busy ? (
                    <button
                      className="btn grow wb-send"
                      data-tip="Stop and keep what has arrived"
                      onClick={() => void stopGeneration()}
                    >
                      <IconStop />
                      <span className="btn-label">Stop</span>
                    </button>
                  ) : (
                    <button
                      className="btn btn-send grow wb-send"
                      disabled={!draft.trim() || !packed || empty}
                      onClick={() => void ask(draft)}
                    >
                      <IconSend />
                      <span className="btn-label">Ask</span>
                    </button>
                  )}
                </div>
              </div>
            </div>
          </div>
        </section>

        {/* What has been asked, so an answer is not lost with the thread. */}
        <aside className="wb-side">
          <div className="wb-side-head">
            <span className="wb-side-title">Asked before</span>
          </div>
          <div className="wb-side-scroll">
            {asked.length === 0 ? (
              <p className="muted wb-side-empty">Questions you ask appear here.</p>
            ) : (
              <ul className="wb-rows">
                {asked.map((a) => (
                  <li key={a.id}>
                    <button
                      className="wb-row"
                      disabled={busy}
                      data-tip="Bring this question back into the chat"
                      onClick={() => {
                        if (a.folder !== folder) {
                          restoring.current = a;
                          setFolder(a.folder);
                        } else {
                          setThread((t) => [...t, { asked: a.asked, answer: a.answer }]);
                        }
                      }}
                    >
                      <span className="wb-row-main">{a.asked}</span>
                      <span className="wb-row-meta">
                        {folderLabel(a.folder)} · {longDate(a.at)}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </aside>
      </div>
    </div>
  );
}

export default memo(Ask);
