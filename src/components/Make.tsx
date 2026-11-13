import BookWriter from "./BookWriter";
import Boundary from "./Boundary";
import { memo, useCallback, useEffect, useRef, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import Sheet from "./Sheet";
import {
  composeClear,
  composeLoad,
  composeSelect,
  composeSelectable,
  composeSend,
  onComposeToken,
  saveDocument,
  stopGeneration,
  type ExportedFile,
  type Packed,
  type Selectable,
} from "../lib/compose";
import {
  OUTPUT_FORMATS,
  formatExt,
  formatLabel,
  getSettings,
  onSettingsChanged,
  saveSettings,
  type OutputFormat,
  type Preset,
} from "../lib/settings";
import { REASONING_REFUSED, wantsReasoning } from "../lib/chat";
import { enableReasoningFor } from "../lib/notice";
import PresetPreview from "./PresetPreview";
import PromptHelper from "./PromptHelper";
import { listFolders, ROOT_FOLDER, type Folder } from "../lib/folders";
import { composeSaveOutput, listMakeOutputs, type MakeOutput } from "../lib/outputs";
import { onMaking, setMaking, takeMakeOpenRequest } from "../lib/making";
import { useUndoable } from "../lib/undo";
import Markdown from "./Markdown";
import { DocThumb, ExportFiles, MakeOutputs, OutputFile } from "./Outputs";
import { IconSend, IconPlus, IconChevron, IconStop, IconBook } from "./Icons";
import { ideaThreads, type IdeaThread } from "../lib/book";
import Mic from "./Mic";
import { useRememberedText, useRememberedOpen } from "../lib/remembered";
import "../styles/workbench.css";
import "../styles/make.css";

/**
 * What each format asks the model to actually write.
 *
 * Appended to the instruction rather than put in the system prompt: the system
 * prompt is about the material and is the same for every question asked of a
 * folder, and this is about one question. Markdown in every case — it is the
 * one shape every model writes well — and the difference is what the markdown
 * is *of*. The file writer turns that into the format afterwards.
 */
const SHAPE: Record<OutputFormat, string> = {
  markdown: "",
  pdf:
    "\n\nWrite this as a document to be read on a page: a title on the first " +
    "line as `# Title`, then sections under `## ` headings, then paragraphs. " +
    "No slide breaks, no speaker notes, and no closing summary of what you " +
    "just wrote.",
  docx:
    "\n\nWrite this as a document somebody will edit afterwards: a title on " +
    "the first line as `# Title`, then `## ` headings, then paragraphs and " +
    "bulleted lists where a list is genuinely the right shape.",
  pptx:
    "\n\nWrite this as a deck, not as prose. The first line is `# ` and the " +
    "deck's title. Then one `## ` heading per slide, and under each of them " +
    "at most five short lines beginning with `- `. A line is a phrase, not a " +
    "paragraph — if a point needs a paragraph it needs its own slide. Nothing " +
    "outside that structure: no introduction, no notes, no conclusion slide " +
    "that only restates the titles.",
};

interface Exchange {
  asked: string;
  format: OutputFormat;
  /** The button it came from, for naming the file something recognisable. */
  name?: string;
  /**
   * The reply, streamed in whole but never shown here.
   *
   * A two-thousand-word document pasted into the conversation buried the next
   * instruction under it and made the thread unreadable. What is shown is the
   * archive card; the full text lives in the output, one click away.
   */
  answer: string;
  /** Set once the reply has been filed as an output. */
  output: MakeOutput | null;
  /** Files the reply's own export command wrote. */
  exports: ExportedFile[];
  /** Why one of those exports did not land, when it did not. */
  exportError?: string;
  /** Filing the output failed. The raw reply is shown rather than lost. */
  raw?: boolean;
}

/**
 * Making something out of a folder, rather than reading something out of it.
 *
 * The map and the ideas are what the app *took* from these conversations. This
 * is the conversations themselves, handed whole to a model, so they can become
 * something else — a book, a script, an essay, or whatever gets typed in.
 *
 * The buttons are only saved instructions. Pressing one puts its wording in
 * the box and sends it, so what happened is visible and arguable rather than
 * hidden behind a label — and the wording itself is editable in Settings.
 */
/** Not read for ideas yet, so it has none to offer however it is picked. */
function isUnread(c: { extract_state: string }): boolean {
  return c.extract_state === "pending" || c.extract_state === "extracting";
}

function Make({ folder, compact = false }: { folder: number | null; /** In the advanced layout's narrow panel the titles fold away; simple mode shows them. */ compact?: boolean }) {  const [packed, setPacked] = useState<Packed | null>(null);
  const [presets, setPresets] = useState<Preset[]>([]);
  const [folders, setFolders] = useState<Folder[]>([]);
  const [thread, setThread] = useState<Exchange[]>([]);
  /** Which page of the tab is on: asking, or what has been made. */
  const [page, setPage] = useState<"compose" | "outputs">("compose");
  /** The chat column is the book writer instead. The picker stays beside it. */
  const [bookMode, setBookMode] = useState(false);
  /** Lines of thought the folder keeps coming back to, offered for a book. */
  const [threads, setThreads] = useState<IdeaThread[]>([]);
  /** A document is open over the archive, so the page tabs step out of its way. */
  const [outputOpen, setOutputOpen] = useState(false);
  /** An output the nav bar asked this tab to open. */
  const [requestedOutput, setRequestedOutput] = useState<number | null>(null);
  const [draft, setDraft] = useRememberedText(`draft.make.${folder ?? "all"}`);
  const undoDraft = useUndoable(draft, setDraft);
  /** The chat's dictation timeout — one setting, shared by every mic. */
  const [micTimeout, setMicTimeout] = useState(0);
  useEffect(() => {
    void getSettings()
      .then((s) => setMicTimeout(s.mic_timeout_seconds))
      .catch(() => {});
  }, []);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // The ask that just failed, so an error that one switch fixes can also
  // ask it again.
  const failedAsk = useRef<{ text: string; format: OutputFormat; name?: string } | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  /** An output opened from an archive card, over this tab. */
  const [opening, setOpening] = useState<MakeOutput | null>(null);
  /** How much this folder has been made into — the number on the tab. */
  const [outputCount, setOutputCount] = useState(0);
  const takeCounts = useCallback(
    (c: { archived: number; current: number }) => {
      setOutputCount(c.current);
    },
    [],
  );

  useEffect(() => {
    void listMakeOutputs(folder)
      .then((os) => {
        setOutputCount(os.filter((o) => !o.archived).length);
      })
      .catch(() => {});
  }, [folder]);
  /** What there is to choose from, and what is ticked. */
  const [tree, setTree] = useState<Selectable[]>([]);
  const [pickedSessions, setPickedSessions] = useState<Set<number>>(new Set());
  const [pickedIdeas, setPickedIdeas] = useState<Set<number>>(new Set());
  const [expanded, setExpanded] = useState<Set<number>>(new Set());
  /**
   * Whether "the whole folder" is the deliberate answer.
   *
   * An empty selection is how the backend has always been told "use
   * everything", which made "nothing chosen" impossible to express and
   * "deselect all" a button that quietly selected everything: the ticks
   * emptied and the heading said "Everything in this folder" over them. So
   * the two are told apart here — emptying the ticks means nothing is chosen,
   * and there is a separate way to ask for the lot.
   */
  const [useAll, setUseAll] = useState(true);
  const [picking, setPicking] = useState(false);
  /** A preset whose wording is being read before it is sent. */
  const [previewing, setPreviewing] = useState<Preset | null>(null);
  /** Whether the picker's "Not read yet" group is unfolded. */
  const [unreadOpen, toggleUnreadOpen] = useRememberedOpen("make.unreadOpen");
  const [readOpen, toggleReadOpen] = useRememberedOpen("make.readOpen");
  /** Writing a new instruction to sit beside the others. */
  const [adding, setAdding] = useState(false);
  /** The prompt helper is open: an instruction written from an example. */
  const [aiWriting, setAiWriting] = useState(false);
  /** The "Preset" dropdown: the saved instructions hide behind it. */
  const [presetOpen, setPresetOpen] = useState(false);
  const presetRef = useRef<HTMLDivElement>(null);
  const [newName, setNewName] = useState("");
  const [newPrompt, setNewPrompt] = useRememberedText("draft.make.newPrompt");
  const [newFormat, setNewFormat] = useState<OutputFormat>("markdown");
  const endRef = useRef<HTMLDivElement>(null);

  const here = folders.find((f) => f.id === (folder ?? ROOT_FOLDER))?.name ?? "this folder";

  useEffect(() => {
    void listFolders().then(setFolders);
  }, []);

  // The bar can ask for an output to be opened — the result of a make that
  // finished while the person was looking at something else. The request is
  // taken now if it is already waiting, and on every change after that.
  useEffect(() => {
    const apply = () => {
      const id = takeMakeOpenRequest();
      if (id !== null) {
        setPage("outputs");
        setRequestedOutput(id);
      }
    };
    apply();
    return onMaking(apply);
  }, []);

  // The instructions are settings, so they follow edits made in the other tab
  // without needing this one reopened.
  useEffect(() => {
    void getSettings().then((s) => setPresets(s.presets));
    const p = onSettingsChanged((s) => setPresets(s.presets));
    return () => {
      void p.then((un) => un());
    };
  }, []);

  // Changing folder changes the material, so the thread it produced goes with
  // it — answers about one folder sitting under another folder's heading would
  // be worse than losing them.
  useEffect(() => {
    setPacked(null);
    setThread([]);
    setError(null);
    setPickedSessions(new Set());
    setPickedIdeas(new Set());
    setExpanded(new Set());
    setUseAll(true);
    composeLoad(folder)
      .then(setPacked)
      .catch((e) => setError(String(e)));
    composeSelectable(folder)
      .then((t) => {
        setTree(t);
        // Ticked on arrival, because everything is what gets used. The rows
        // used to sit empty under a label saying "Everything in Root", which
        // reads as nothing chosen and invites ticking things that were
        // already included.
        //
        // The ideas under them are ticked too. They were not, so expanding a
        // conversation that was plainly ticked showed a list of empty boxes —
        // the material was going in, and the screen said it was not.
        setPickedSessions(new Set(t.map((c) => c.session_id)));
        setPickedIdeas(new Set(t.flatMap((c) => c.ideas.map((i) => i.idea_id))));
      })
      .catch(() => setTree([]));
  }, [folder]);

  useEffect(() => {
    setThreads([]);
    ideaThreads(folder)
      .then(setThreads)
      .catch(() => setThreads([]));
  }, [folder]);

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

  useEffect(() => {
    const p = onComposeToken((text) =>
      setThread((t) => {
        if (t.length === 0) return t;
        const next = [...t];
        next[next.length - 1] = {
          ...next[next.length - 1],
          answer: next[next.length - 1].answer + text,
        };
        return next;
      }),
    );
    return () => {
      void p.then((un) => un());
    };
  }, []);

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [thread]);

  /**
   * The conversations this exchange is being made out of, for the record.
   *
   * Everything ticks by default, and "everything" means every conversation in
   * the tree; a narrowed selection is itself, plus the conversations of any
   * ideas ticked loose of their transcripts.
   */
  function sourceSessions(): number[] {
    if (useAll) return tree.map((c) => c.session_id);
    const ids = new Set(pickedSessions);
    for (const c of tree) {
      if (!pickedIdeas.size) break;
      if (c.ideas.some((i) => pickedIdeas.has(i.idea_id))) ids.add(c.session_id);
    }
    return [...ids];
  }

  const ask = useCallback(
    async (instruction: string, format: OutputFormat = "markdown", name?: string) => {
    const text = instruction.trim();
    if (!text) return;
    setError(null);
    setSaved(null);
    setBusy(true);
    setDraft("");
    const label = (name?.trim() || text).slice(0, 60);
    let retry = false;
    setMaking({ name: label, status: "working", outputId: null, error: null });
    setThread((t) => [
      ...t,
      { asked: text, answer: "", output: null, format, name, exports: [] },
    ]);
    try {
      // The shape reaches the model, not just the file writer. A deck and an
      // essay are not the same text in two wrappers, and asking for one and
      // then wrapping the other is how you get an essay cut into slides.
      const { reply, exports, export_error } = await composeSend(text + SHAPE[format]);
      // The model may have run its own export line; those files are the
      // answer's doing, shown under the card as soon as they land — or the
      // reason one of them did not, which is not a lost document.
      if (exports.length > 0 || export_error) {
        setThread((t) => {
          const next = [...t];
          next[next.length - 1] = {
            ...next[next.length - 1],
            exports,
            exportError: export_error ?? undefined,
          };
          return next;
        });
      }
      // Filed as an output the moment it lands — that is the point of the
      // tab. If the filing fails, the reply falls back to being shown here
      // in full, which is worse than a card but better than losing it.
      try {
        const output = await composeSaveOutput(reply, format, text, folder, sourceSessions());
        setOutputCount((n) => n + 1);
        setThread((t) => {
          const next = [...t];
          next[next.length - 1] = { ...next[next.length - 1], output };
          return next;
        });
        setMaking({ name: label, status: "done", outputId: output.id, error: null });
      } catch {
        setThread((t) => {
          const next = [...t];
          next[next.length - 1] = { ...next[next.length - 1], answer: reply, raw: true };
          return next;
        });
        setMaking({
          name: label,
          status: "failed",
          outputId: null,
          error: "It came back but could not be filed.",
        });
      }
    } catch (e) {
      // A model that will not answer with reasoning off: switched on, with a
      // notice, and asked again once this attempt has settled.
      retry = await enableReasoningFor(e).catch(() => false);
      if (!retry) {
        failedAsk.current = { text, format, name };
        setError(String(e));
        setMaking({ name: label, status: "failed", outputId: null, error: String(e) });
      }
      // The question goes too — it never reached the model, and leaving it on
      // screen under an error reads as an answer that failed rather than one
      // that was never asked.
      setThread((t) => t.slice(0, -1));
    } finally {
      setBusy(false);
    }
    if (retry) void ask(text, format, name);
  },
    // `sourceSessions` reads state that is current when the ask is made, not
    // when the callback was first built.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [folder, tree, pickedSessions, pickedIdeas, useAll],
  );

  /** Push the current ticks to the backend and take the new context back. */
  const apply = useCallback(
    async (sessions: Set<number>, ideas: Set<number>) => {
      setUseAll(false);
      // Nothing ticked is not something the backend can be told: empty lists
      // are how it is asked for the whole folder. So it is simply not asked —
      // there is nothing to pack, and asking anything is blocked until
      // something is chosen again.
      if (sessions.size === 0 && ideas.size === 0) return;
      try {
        setPacked(await composeSelect(folder, [...sessions], [...ideas]));
      } catch (e) {
        setError(String(e));
      }
    },
    [folder],
  );


  /** Ticking a conversation ticks everything in it: the transcript already
   *  carries those ideas, so the two cannot sensibly disagree. */
  function toggleSession(c: Selectable) {
    const sessions = new Set(pickedSessions);
    const ideas = new Set(pickedIdeas);
    if (sessions.delete(c.session_id)) {
      for (const i of c.ideas) ideas.delete(i.idea_id);
    } else {
      sessions.add(c.session_id);
      for (const i of c.ideas) ideas.add(i.idea_id);
    }
    setPickedSessions(sessions);
    setPickedIdeas(ideas);
    void apply(sessions, ideas);
  }

  function toggleIdea(c: Selectable, ideaId: number) {
    const ideas = new Set(pickedIdeas);
    const sessions = new Set(pickedSessions);
    // Untick one idea out of a whole conversation and what you meant is "all
    // of it except this" — so the rest of it becomes explicit as the
    // conversation stops being whole.
    if (sessions.has(c.session_id)) for (const i of c.ideas) ideas.add(i.idea_id);
    if (!ideas.delete(ideaId)) ideas.add(ideaId);
    // A conversation is only "whole" while every idea under it is ticked.
    const whole = c.ideas.length > 0 && c.ideas.every((i) => ideas.has(i.idea_id));
    if (whole) sessions.add(c.session_id);
    else sessions.delete(c.session_id);
    setPickedIdeas(ideas);
    setPickedSessions(sessions);
    void apply(sessions, ideas);
  }

  /** Tick exactly one thread's ideas. */
  function pickThread(t: IdeaThread) {
    const ideas = new Set(t.ideas.map((i) => i.id));
    const sessions = new Set<number>();
    setPickedSessions(sessions);
    setPickedIdeas(ideas);
    setExpanded(new Set(tree.filter((c) => c.ideas.some((i) => ideas.has(i.idea_id))).map((c) => c.session_id)));
    void apply(sessions, ideas);
  }

  async function addPreset() {
    const name = newName.trim();
    const prompt = newPrompt.trim();
    if (!name || !prompt) return;
    try {
      const current = await getSettings();
      const next = [
        ...current.presets,
        // Unique enough, and stable once written: the id is what survives a
        // rename, so it must not be derived from the name.
        { id: `own-${Date.now().toString(36)}`, name, prompt, format: newFormat },
      ];
      await saveSettings({ ...current, presets: next });
      setPresets(next);
      setAdding(false);
      setNewName("");
      setNewPrompt("");
    } catch (e) {
      setError(String(e));
    }
  }

  /** Keep an instruction the prompt helper wrote. */
  async function addWrittenPreset(p: Preset) {
    try {
      const current = await getSettings();
      const next = [...current.presets, p];
      await saveSettings({ ...current, presets: next });
      setPresets(next);
      setAiWriting(false);
    } catch (e) {
      setError(String(e));
    }
  }

  // Everything is what an empty selection means to the backend. It just never
  // looked like it: the rows sat unticked while the label said "Everything",
  // so the ticks read as "nothing chosen yet" rather than as the state they
  // describe. They are ticked now, and clearing them is one press.
  const everything = useAll && pickedSessions.size === 0 && pickedIdeas.size === 0;
  /** Ticks emptied on purpose. There is nothing to make anything out of. */
  const nothing = !useAll && pickedSessions.size === 0 && pickedIdeas.size === 0;
  // What the ticks say, not what an empty selection happens to mean. Folding
  // "nothing is ticked" into this made the button a switch that could only be
  // pressed one way: deselecting everything left it reading "Deselect all"
  // over an empty list, with no way back except the second button — which the
  // same condition had just removed from the row.
  const allOn = tree.length > 0 && pickedSessions.size === tree.length;
  /** What the book is written from: every idea the ticks reach, or the whole
   *  folder while nothing has been narrowed. */
  const bookIdeas: number[] | null =
    useAll || allOn
      ? null
      : [
          ...new Set([
            ...pickedIdeas,
            ...tree
              .filter((c) => pickedSessions.has(c.session_id))
              .flatMap((c) => c.ideas.map((i) => i.idea_id)),
          ]),
        ];

  async function keep(x: Exchange) {
    const format = (x.output?.format as OutputFormat) ?? x.format ?? "markdown";
    const chosen = OUTPUT_FORMATS.find((f) => f.value === format);
    const stem = `${here} — ${x.output?.title ?? x.name ?? "made"}`.replace(/[/\\?%*:|"<>]/g, "-");
    const path = await save({
      title: "Save this",
      defaultPath: `${stem}.${formatExt(format)}`,
      filters: chosen
        ? [{ name: chosen.label, extensions: [chosen.ext] }]
        : [{ name: "Markdown", extensions: ["md"] }],
    });
    if (!path) return;
    try {
      setSaved(
        `Saved to ${await saveDocument(
          path,
          x.output?.content ?? x.answer,
          format,
          x.output?.title ?? x.name ?? here,
        )}`,
      );
    } catch (e) {
      setError(String(e));
    }
  }

  // Make / Outputs, one switch with two faces: a segmented control in the head.
  const makeViews = (
    <span className="wb-seg" role="group" aria-label="Make or Outputs">
      <button
        className={page === "compose" ? "wb-seg-btn on" : "wb-seg-btn"}
        aria-pressed={page === "compose"}
        onClick={() => setPage("compose")}
      >
        Make
      </button>
      <button
        className={page === "outputs" ? "wb-seg-btn on" : "wb-seg-btn"}
        aria-pressed={page === "outputs"}
        data-tip="Everything this folder has been made into"
        onClick={() => setPage("outputs")}
      >
        Outputs{outputCount > 0 && ` · ${outputCount}`}
      </button>
    </span>
  );

  /** The side panel's open/closed state; only matters when it is folded away. */
  const [sideOpen, setSideOpen] = useState(false);
  const ideaTotal = tree.reduce((n, c) => n + c.ideas.length, 0);
  const selConvs = everything ? tree.length : pickedSessions.size;
  const selIdeas = bookIdeas ? bookIdeas.length : ideaTotal;
  const askDisabled = busy || !packed || nothing;

  return (
    <div className={compact ? "wb-shell wb-compact" : "wb-shell"}>
      {page === "outputs" ? (
        <div className="wb-grid wb-single">
          <section className="wb-main">
            {/* The tabs belong to the archive, not the document: opening one
                takes the page over. */}
            {!outputOpen && (
              <header className="wb-head">
                <div className="wb-scope">{makeViews}</div>
              </header>
            )}
            <div className="mk2-outputs-body">
              <MakeOutputs
                folder={folder}
                compact={compact}
                onOpenChange={setOutputOpen}
                openId={requestedOutput}
                onOpenConsumed={() => setRequestedOutput(null)}
                showArchived={false}
                onCounts={takeCounts}
                onRetry={(o) => {
                  // Ask the same instruction again, from the Make page, so the
                  // result is a fresh output rather than an overwrite.
                  setPage("compose");
                  void ask(o.prompt, o.format as OutputFormat, o.title);
                }}
              />
            </div>
          </section>
        </div>
      ) : (
        <div className={`wb-grid${tree.length === 0 ? " wb-single" : ""}${sideOpen ? " side-open" : ""}`}>
          <section className="wb-main">
            <header className="wb-head">
              <div className="wb-scope">
                {makeViews}
                <span className="row-meta">{here}</span>
              </div>
              <div className="wb-head-end">
                {/* The book is one more thing a folder can be made into: the
                    chat turns into the writer, and back, with the material
                    still chosen at the side. */}
                <button
                  className={bookMode ? "btn on make-book-toggle" : "btn make-book-toggle"}
                  aria-pressed={bookMode}
                  data-tip={
                    bookMode
                      ? "Back to asking for something"
                      : "Write this folder's ideas up as a book, a chapter at a time"
                  }
                  onClick={() => setBookMode((v) => !v)}
                >
                  <IconBook />
                  <span className="btn-label">Book</span>
                </button>
                {tree.length > 0 && (
                  <button
                    className="wb-sidebtn"
                    aria-expanded={sideOpen}
                    aria-label="What it is made from"
                    data-tip="What it is made from"
                    onClick={() => {
                      setSideOpen((o) => !o);
                      setPicking(true);
                    }}
                  >
                    <IconChevron className="wb-sidebtn-icon" />
                    {nothing
                      ? "Nothing chosen"
                      : `${selConvs} ${selConvs === 1 ? "conversation" : "conversations"} · ${selIdeas} ${selIdeas === 1 ? "idea" : "ideas"}`}
                  </button>
                )}
              </div>
            </header>

            {bookMode ? (
              <div className="wb-scroll">
                <div className="wb-column mk2-book">
                  {threads.length > 0 && (
                    <section className="mk2-threads">
                      <h3 className="section">Keeps coming back</h3>
                      <p className="muted mk2-threads-blurb">
                        Ideas brought up again and again, and together. Pick one to write the book from it.
                      </p>
                      <ul className="wb-rows">
                        {threads.map((t) => {
                          const ids = t.ideas.map((i) => i.id);
                          const on =
                            !useAll &&
                            pickedSessions.size === 0 &&
                            pickedIdeas.size === ids.length &&
                            ids.every((id) => pickedIdeas.has(id));
                          return (
                            <li key={ids.join("-")}>
                              <button
                                className={on ? "wb-row on" : "wb-row"}
                                data-tip={t.ideas.map((i) => `${i.title} (${i.mentions}×)`).join("\n")}
                                onClick={() => pickThread(t)}
                              >
                                <span className="wb-row-main">{t.title}</span>
                                <span className="wb-row-meta">
                                  {t.ideas.length} ideas · {t.sessions.length}{" "}
                                  {t.sessions.length === 1 ? "conversation" : "conversations"} · score{" "}
                                  {t.score.toFixed(1)}
                                </span>
                              </button>
                            </li>
                          );
                        })}
                      </ul>
                    </section>
                  )}
                  <Boundary what="The book writer">
                    <BookWriter folder={folder} ideas={bookIdeas} />
                  </Boundary>
                </div>
              </div>
            ) : (
              <>
                {/* The saved instructions, one chip each. Choosing one opens the
                    preview to argue over before anything is sent. */}
                <div className="wb-chips">
                  {presets.map((p) => (
                    <span key={p.id} className="wb-chip">
                      <button
                        className="wb-chip-main"
                        disabled={askDisabled}
                        data-tip={nothing ? "Nothing is chosen to make this out of" : p.prompt}
                        onClick={() => setPreviewing(p)}
                      >
                        <span className="wb-chip-label">{p.name}</span>
                        <span className="wb-chip-tag">{formatLabel(p.format ?? "markdown")}</span>
                      </button>
                    </span>
                  ))}
                  {/* One preset ships. This is how the rest arrive — written by
                      whoever is going to press them. */}
                  <span className={adding ? "wb-chip new on" : "wb-chip new"}>
                    <button
                      className="wb-chip-main"
                      title={presets.length === 0 ? "No saved instructions yet." : undefined}
                      aria-description={presets.length === 0 ? "No saved instructions yet." : undefined}
                      data-tip={adding ? "Cancel" : "Write another instruction"}
                      onClick={() => {
                        setAiWriting(false);
                        setAdding((v) => !v);
                      }}
                    >
                      <IconPlus />
                      <span className="wb-chip-label">Write an instruction</span>
                    </button>
                  </span>
                  {/* The same thing the other way round: show what you want back
                      and let the model write the instruction for it. */}
                  <span className={aiWriting ? "wb-chip new on" : "wb-chip new"}>
                    <button
                      className="wb-chip-main"
                      data-tip={aiWriting ? "Cancel" : "Have AI write an instruction from an example"}
                      onClick={() => {
                        setAdding(false);
                        setAiWriting((v) => !v);
                      }}
                    >
                      <span className="wb-chip-label">AI</span>
                    </button>
                  </span>
                </div>

                <div className="wb-column wb-top">
                  {aiWriting && (
                    <div className="wb-form">
                      <PromptHelper onAdd={(p) => void addWrittenPreset(p)} />
                    </div>
                  )}

                  {adding && (
                    <div className="wb-form">
                      <input
                        className="field"
                        placeholder="What the button says — “A talk”"
                        value={newName}
                        onChange={(e) => setNewName(e.target.value)}
                      />
                      <textarea
                        className="field preset-prompt"
                        rows={3}
                        placeholder="What it asks for. Write it as an instruction, in full — that is the part you will want to argue with later."
                        value={newPrompt}
                        onChange={(e) => setNewPrompt(e.target.value)}
                      />
                      <div className="wb-form-row">
                        <span className="wb-seg" role="group" aria-label="Format">
                          {OUTPUT_FORMATS.map((f) => (
                            <button
                              key={f.value}
                              className={newFormat === f.value ? "wb-seg-btn on" : "wb-seg-btn"}
                              aria-pressed={newFormat === f.value}
                              data-tip={f.blurb}
                              onClick={() => setNewFormat(f.value)}
                            >
                              {f.label}
                            </button>
                          ))}
                        </span>
                      </div>
                      <div className="wb-form-row">
                        <button className="btn" disabled={!newName.trim() || !newPrompt.trim()} onClick={() => void addPreset()}>
                          Keep it
                        </button>
                        <span className="row-meta">Editable afterwards in Settings, under Make.</span>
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
                            const again = failedAsk.current;
                            failedAsk.current = null;
                            try {
                              await saveSettings({ ...(await getSettings()), reasoning: true, reasoning_auto: false });
                            } catch (e) {
                              setError(String(e));
                              return;
                            }
                            setError(null);
                            if (again) void ask(again.text, again.format, again.name);
                          }}
                        >
                          {failedAsk.current ? "Turn reasoning on and ask again" : "Turn reasoning on"}
                        </button>
                      )}
                    </p>
                  )}
                  {saved && <p className="blurb">{saved}</p>}
                </div>

                <div className="wb-scroll">
                  <div className="wb-column">
                    {thread.length === 0 && packed && (
                      <div className="wb-empty">
                        <strong className="wb-empty-title">Ask for something.</strong>
                        <span className="wb-empty-sub">Everything said in {here} is in front of the model.</span>
                        {presets.length > 0 && (
                          <div className="wb-suggest">
                            {presets.slice(0, 4).map((p) => (
                              <button
                                key={p.id}
                                className="wb-suggest-card"
                                disabled={askDisabled}
                                data-tip={nothing ? "Nothing is chosen to make this out of" : p.prompt}
                                onClick={() => setPreviewing(p)}
                              >
                                {p.name}
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                    )}

                    {thread.map((x, i) => (
                      <div key={i} className="wb-turn">
                        <p className="wb-asked">{x.asked}</p>
                        {x.output ? (
                          // The archive card, not the text: a miniature of the
                          // document itself, the way the outputs page draws it.
                          <button
                            className="wb-output"
                            data-tip="Open it"
                            onClick={() => setOpening(x.output)}
                          >
                            <span className="wb-output-head">
                              <span className="wb-output-title">{x.output.title || "Made something"}</span>
                              <span className="wb-output-meta">
                                {formatLabel(x.output.format as OutputFormat)} · from{" "}
                                {x.output.sessions.length === 1
                                  ? "1 conversation"
                                  : `${x.output.sessions.length} conversations`}{" "}
                                · open
                              </span>
                            </span>
                            <DocThumb
                              content={x.output.content}
                              format={x.output.format as OutputFormat}
                              title={x.output.title || "Made something"}
                            />
                          </button>
                        ) : x.raw ? (
                          // Filing failed; the reply is shown rather than lost.
                          <div className="wb-answer">
                            <Markdown>{x.answer}</Markdown>
                          </div>
                        ) : (
                          <div className="wb-answer">
                            {x.answer ? (
                              <span className="muted">Filing what came back…</span>
                            ) : (
                              <span className="spinner" aria-hidden="true" />
                            )}
                          </div>
                        )}
                        {/* Files the model's own export command wrote. A file is
                            the point of the ask; it is named where it went. */}
                        {x.exportError && <p className="error">{x.exportError}</p>}
                        <ExportFiles files={x.exports} />
                        {x.output && !busy && (
                          <div className="wb-actions">
                            <button className="btn" onClick={() => void keep(x)}>
                              Save as {formatLabel(x.output.format as OutputFormat)}
                            </button>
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
                        placeholder={
                          nothing
                            ? "Nothing is chosen — tick something on the left"
                            : packed
                              ? "Or ask for something else"
                              : "Loading the folder…"
                        }
                        disabled={!packed || busy || nothing}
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
                        {/* As in the chat: what is heard goes into the box to be
                            edited, and nothing is sent until Ask is pressed. */}
                        <Mic
                          onPhrase={(text) => setDraft((d) => (d.trim() ? `${d.trimEnd()} ${text}` : text))}
                          disabled={!packed || busy || nothing}
                          timeoutSeconds={micTimeout}
                          onTimeoutChange={(secs) => {
                            setMicTimeout(secs);
                            void getSettings().then((s) => saveSettings({ ...s, mic_timeout_seconds: secs }));
                          }}
                        />
                        {thread.length > 0 && (
                          <button
                            className="btn"
                            disabled={busy}
                            data-tip="Forget this exchange and start again with the same folder"
                            onClick={() => {
                              void composeClear();
                              setThread([]);
                            }}
                          >
                            Start again
                          </button>
                        )}
                        {busy ? (
                          <button
                            className="btn grow wb-send"
                            data-tip="Stop writing and keep what has arrived"
                            onClick={() => void stopGeneration()}
                          >
                            <IconStop />
                            <span className="btn-label">Stop</span>
                          </button>
                        ) : (
                          <button
                            className="btn btn-send grow wb-send"
                            disabled={!draft.trim() || !packed || nothing}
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
              </>
            )}
          </section>

          {/* What the model will actually be reading. A count alone asks to be
              trusted; this says which, and lets any of it be dropped. Ticking a
              conversation takes it whole; ticking one idea takes that idea's own
              material and leaves the rest of the transcript behind. */}
          {tree.length > 0 && (
            <aside className="wb-side">
              <div className="wb-side-head">
                <button className="mk2-picker-btn" disabled={!compact} onClick={() => setPicking((v) => !v)}>
                  {compact && <IconChevron className={picking ? "flip" : undefined} />}
                  <span>
                    {nothing ? (
                      // Said plainly rather than left to be inferred from a row
                      // of empty boxes under a heading claiming the opposite.
                      <span className="warn">Nothing chosen</span>
                    ) : everything ? (
                      <>
                        Everything in {here}
                        {packed && ` — ${packed.conversations} ${packed.conversations === 1 ? "conversation" : "conversations"}`}
                      </>
                    ) : (
                      <>
                        {pickedSessions.size} {pickedSessions.size === 1 ? "conversation" : "conversations"}
                        {pickedIdeas.size > 0 && `, ${pickedIdeas.size} ideas`} chosen
                      </>
                    )}
                    {packed && packed.dropped > 0 && (
                      <span className="muted"> · {packed.dropped} too old to fit</span>
                    )}
                  </span>
                </button>
              </div>

              {(picking || !compact) && (
                <div className="wb-side-scroll">
                  <div className="row pick-all">
                    <button
                      className="link"
                      onClick={() => {
                        if (allOn) {
                          // Deselecting everything means choosing nothing, which
                          // is a real state — not the same as "use everything".
                          const none = new Set<number>();
                          setPickedSessions(none);
                          setPickedIdeas(none);
                          void apply(none, none);
                          return;
                        }
                        const all = new Set(tree.map((c) => c.session_id));
                        const everyIdea = new Set(tree.flatMap((c) => c.ideas.map((i) => i.idea_id)));
                        setPickedSessions(all);
                        setPickedIdeas(everyIdea);
                        void apply(all, everyIdea);
                      }}
                    >
                      {allOn ? "Deselect all" : "Select all"}
                    </button>
                  </div>
                  {([
                    ["Not read yet", tree.filter(isUnread)],
                    ["Read", tree.filter((c) => !isUnread(c))],
                  ] as const).map(([label, list], gi, groups) => {
                    if (list.length === 0) return null;
                    // Headings only when both groups are there: one heading over
                    // the whole list says nothing — and with no heading there is
                    // nothing to unfold it by, so it is always open.
                    const both = groups.every(([, l]) => l.length > 0);
                    const groupOpen = !both || (gi === 0 ? unreadOpen : readOpen);
                    return (
                      <div key={label} className="pick-group">
                        {both && (
                          <button
                            className="rail-section-head"
                            aria-expanded={groupOpen}
                            onClick={gi === 0 ? toggleUnreadOpen : toggleReadOpen}
                          >
                            <IconChevron className={groupOpen ? "flip" : undefined} />
                            {label} ({list.length})
                          </button>
                        )}
                        {groupOpen && (
                          <ul className="pick-tree">
                            {list.map((c) => {
                              const open = expanded.has(c.session_id);
                              const on = pickedSessions.has(c.session_id);
                              const some = c.ideas.some((i) => pickedIdeas.has(i.idea_id));
                              return (
                                <li key={c.session_id}>
                                  <div className="pick-row">
                                    <button
                                      className={on ? "tick on" : some ? "tick part" : "tick"}
                                      aria-pressed={on}
                                      onClick={() => toggleSession(c)}
                                    >
                                      {on ? "✓" : some ? "–" : ""}
                                    </button>
                                    <button
                                      className="pick-name"
                                      disabled={c.ideas.length === 0}
                                      onClick={() =>
                                        setExpanded((prev) => {
                                          const next = new Set(prev);
                                          if (!next.delete(c.session_id)) next.add(c.session_id);
                                          return next;
                                        })
                                      }
                                    >
                                      {c.ideas.length > 0 && (
                                        <IconChevron className={open ? "flip" : undefined} />
                                      )}
                                      <span className="row-main">
                                        {c.title || `Conversation ${c.session_id}`}
                                      </span>
                                      <span
                                        className={
                                          c.ideas.length === 0 ? "row-meta idea-count none" : "row-meta idea-count"
                                        }
                                      >
                                        {isUnread(c)
                                          ? "not read yet"
                                          : `${c.ideas.length} ${c.ideas.length === 1 ? "idea" : "ideas"}`}
                                      </span>
                                    </button>
                                  </div>

                                  {open && (
                                    <ul className="pick-ideas">
                                      {c.ideas.map((i) => {
                                        // Its conversation going in whole is what
                                        // puts it in — its transcript already
                                        // carries the idea.
                                        const ideaOn = on || pickedIdeas.has(i.idea_id);
                                        return (
                                          <li key={i.idea_id} className="pick-row">
                                            <button
                                              className={ideaOn ? "tick on" : "tick"}
                                              aria-pressed={ideaOn}
                                              onClick={() => toggleIdea(c, i.idea_id)}
                                            >
                                              {ideaOn ? "✓" : ""}
                                            </button>
                                            <span className="pick-idea-name">{i.title}</span>
                                          </li>
                                        );
                                      })}
                                    </ul>
                                  )}
                                </li>
                              );
                            })}
                          </ul>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </aside>
          )}
        </div>
      )}

      {previewing && (
        <PresetPreview
          preset={previewing}
          onClose={() => setPreviewing(null)}
          onStart={(prompt, format) => {
            const name = previewing.name;
            setPreviewing(null);
            void ask(prompt, format, name);
          }}
        />
      )}

      {opening && (
        <Sheet onClose={() => setOpening(null)}>
          <OutputFile
            output={opening}
            compact={compact}
            onClose={() => {
              setOpening(null);
              void listMakeOutputs(folder).then((os) => setOutputCount(os.filter((o) => !o.archived).length)).catch(() => {});
            }}
          />
        </Sheet>
      )}
    </div>
  );
}

// Memoised: its props are primitives, so it does not need to re-render on
// every App render (each keystroke and each streamed token).
export default memo(Make);
