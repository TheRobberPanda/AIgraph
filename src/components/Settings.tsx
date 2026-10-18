import { useEffect, useState, type ReactNode } from "react";
import ImportBatches from "./ImportBatches";
import { rememberImport } from "../lib/imports";
import ArmedButton from "./ArmedButton";
import CategoryManager from "./CategoryManager";
import { onOpenCategoryManager, takeCategoryManagerRequest } from "../lib/categories";
import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { useNoWheel } from "../lib/noWheel";
import Engine from "./Engine";
import {
  ANSWER_STYLES,
  ACCENTS,
  applyAccent,
  applyTheme,
  applyUiScale,
  getSettings,
  installVoice,
  onServerDownload,
  onVoiceDownload,
  saveSettings,
  embeddedStatus,
  transcriptsDir,
  setTranscriptsDir,
  resetPresets,
  reextractAll,
  voiceList,
  LANGUAGES,
  type EmbeddedStatus,
  type Settings as S,
  type Theme,
  type VoiceEntry,
  OUTPUT_FORMATS,
} from "../lib/settings";
import Confirm from "./Confirm";
import { IconTrash } from "./Icons";
import { learnDocument } from "../lib/import";
import { Mark, Section, useInlineExplanations } from "./Hint";
import {
  categoriesInRows,
  onCategoriesInRowsChanged,
  setCategoriesInRows,
} from "../lib/railView";

import {
  downloadSpeechModel,
  onDownloadProgress,
  speechModelStatus,
  type DownloadProgress,
} from "../lib/dictation";

const THEMES: { value: Theme; label: string }[] = [
  { value: "auto", label: "System" },
  { value: "dark", label: "Dark" },
  { value: "ember", label: "Ember" },
  { value: "ink", label: "Ink" },
  { value: "purpura", label: "Purpura" },
  { value: "volcanic", label: "Volcanic rock" },
  { value: "slate", label: "Slate" },
  { value: "conifer", label: "Coniferous forest" },
  { value: "light", label: "Light" },
  { value: "paper", label: "Paper" },
];

const STANCES: { value: S["chat_stance"]; label: string }[] = [
  { value: "neutral", label: "Default" },
  { value: "challenge", label: "Push back" },
  // Renamed in the interface only. The stored value stays "organize" — it is
  // in everyone's settings file already.
  { value: "organize", label: "Lay it out" },
  { value: "connect", label: "Connect" },
];

type Category =
  | "conversation"
  | "appearance"
  | "layout"
  | "voice"
  | "engine"
  | "make"
  | "categories"
  | "files"
  | "general"
  | "about";

/**
 * Settings, sorted by the question you arrive with.
 *
 * One list of categories on the left, one pane at a time on the right. Every
 * setting is a row: its name and a brief description on the left, its control
 * on the right — a switch for anything that is simply on or off, a small
 * segmented choice where there are a few answers. The control never carries
 * the label, so the eye reads down one edge for names and one edge for
 * switches.
 */
export default function Settings() {
  const scaleRef = useNoWheel<HTMLInputElement>();
  const silenceRef = useNoWheel<HTMLInputElement>();
  const [s, setS] = useState<S | null>(null);
  const [dir, setDir] = useState("");
  const [offerRedigest, setOfferRedigest] = useState<string | null>(null);
  const [redigesting, setRedigesting] = useState(false);
  const [redigestNote, setRedigestNote] = useState<string | null>(null);
  const [dirError, setDirError] = useState("");
  // The rail's category picker sends the person here for New and Edit. Each
  // request opens the table fresh, so Edit never finds a stale add row.
  const [category, setCategory] = useState<Category>("conversation");
  const [catOpen, setCatOpen] = useState({ adding: false, n: 0 });
  useEffect(() => {
    const open = (adding: boolean) => {
      setCategory("categories");
      setCatOpen((o) => ({ adding, n: o.n + 1 }));
    };
    // A request made before this pane mounted — the usual case, since the app
    // switches here in answer to it.
    const pending = takeCategoryManagerRequest();
    if (pending) open(pending.adding);
    return onOpenCategoryManager((adding) => {
      takeCategoryManagerRequest();
      open(adding);
    });
  }, []);
  /** A document being read in from the Import page, and how it went. */
  const [importing, setImporting] = useState(false);
  const [importNote, setImportNote] = useState<string | null>(null);
  /** Whether the rail draws a category as a word or a dot. */
  const [catInRows, setCatInRows] = useState(categoriesInRows);
  useEffect(() => onCategoriesInRowsChanged(() => setCatInRows(categoriesInRows())), []);

  /** Ask the OS for a folder, and only keep it if it can actually be used. */
  async function chooseDir() {
    setDirError("");
    const picked = await pickFolder({ directory: true, multiple: false, defaultPath: dir });
    if (typeof picked !== "string") return;
    await moveTranscripts(picked);
  }

  async function useDefaultDir() {
    setDirError("");
    await moveTranscripts("");
  }

  async function moveTranscripts(path: string) {
    try {
      setDir(await setTranscriptsDir(path));
    } catch (e) {
      setDirError(String(e));
    }
  }
  const [speech, setSpeech] = useState<{ installed: boolean; mb: number } | null>(null);
  const [voices, setVoices] = useState<VoiceEntry[] | null>(null);
  /** The voice being downloaded right now, so its own row can say so. */
  const [busyVoice, setBusyVoice] = useState<string | null>(null);
  /** The voice whose sample is playing, so its button can say so. */
  const [previewing, setPreviewing] = useState<string | null>(null);
  const [server, setServer] = useState<EmbeddedStatus | null>(null);
  const [fetching, setFetching] = useState<{ what: string; received: number; total: number } | null>(
    null,
  );
  const [downloading, setDownloading] = useState<DownloadProgress | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void getSettings().then(setS);
    void transcriptsDir().then(setDir);
    void speechModelStatus()
      .then((x) => setSpeech({ installed: x.installed, mb: x.download_mb }))
      .catch(() => {});
    void voiceList().then(setVoices).catch(() => {});
    void embeddedStatus().then(setServer).catch(() => {});
    const p = onDownloadProgress(setDownloading);
    const q = onServerDownload(setFetching);
    const r = onVoiceDownload(setFetching);
    return () => {
      void p.then((un) => un());
      void q.then((un) => un());
      void r.then((un) => un());
    };
  }, []);

  async function update(patch: Partial<S>) {
    if (!s) return;
    const next = { ...s, ...patch };
    setS(next);
    if (patch.theme) applyTheme(patch.theme);
    if (patch.ui_scale) applyUiScale(patch.ui_scale);
    if (patch.accent !== undefined) applyAccent(patch.accent);
    try {
      await saveSettings(next);
    } catch (e) {
      setError(String(e));
    }
  }

  /**
   * Add a finished document to the current folder and read the ideas back out.
   *
   * A document is archived as a conversation whose one speaker is the
   * document, then extracted like any other. PDFs go through a model that
   * accepts documents, and the backend says so plainly when this one cannot.
   */
  async function importDocument() {
    setImportNote(null);
    const picked = await pickFolder({
      multiple: false,
      title: "Choose a document to read",
      filters: [
        { name: "Documents", extensions: ["md", "markdown", "txt", "text", "rst", "org", "pdf"] },
      ],
    });
    if (typeof picked !== "string") return;
    setImporting(true);
    try {
      const id = await learnDocument(picked);
      rememberImport(picked.split(/[\\/]/).pop() ?? "a document", [id]);
      setImportNote("Imported. It waits in this folder's conversations until you press Read.");
    } catch (e) {
      setImportNote(String(e));
    } finally {
      setImporting(false);
    }
  }

  if (!s) return <div className="pane-inner" />;

  const voiceLabel = s.call_mode
    ? "Call mode"
    : s.voice === "off"
      ? "Silent"
      : s.voice === "neural"
        ? "Downloaded"
        : "System";

  // Core first: how the model answers, then how the app looks and is laid
  // out, then voice, then what runs the model, then what the app writes and
  // reads in, then the odds and ends, then the standing note on AI.
  const CATEGORIES: { id: Category; title: string; summary: string | null; blurb: string }[] = [
    {
      id: "conversation",
      title: "Conversation",
      summary: STANCES.find((x) => x.value === s.chat_stance)?.label ?? null,
      blurb: "How the model answers, and when a conversation ends.",
    },
    {
      id: "appearance",
      title: "Appearance",
      summary: THEMES.find((t) => t.value === s.theme)!.label,
      blurb: "Colours and size.",
    },
    {
      id: "layout",
      title: "Layout",
      summary: null,
      blurb: "The conversations rail and the map.",
    },
    {
      id: "voice",
      title: "Voice & dictation",
      summary: voiceLabel,
      blurb: "Replies read aloud, and speech typed for you.",
    },
    {
      id: "engine",
      title: "Engine",
      summary: server?.server_ready ? server.server_build ?? "Installed" : "Not installed",
      blurb: "What runs a model on this computer.",
    },
    {
      id: "make",
      title: "Make",
      summary: `${s.presets.length} button${s.presets.length === 1 ? "" : "s"}`,
      blurb: "Buttons on the Make page. Each sends its instruction to the model with the current folder.",
    },
    {
      id: "categories",
      title: "Categories",
      summary: null,
      blurb: "What your talks are filed under. The model only files a talk under one of these.",
    },
    {
      id: "files",
      title: "Files & import",
      summary: importing ? "Importing…" : null,
      blurb: "Where transcripts are saved, and documents brought in.",
    },
    {
      id: "general",
      title: "General",
      summary: null,
      blurb: "The helper, hints, and diagnostics.",
    },
    {
      id: "about",
      title: "How this app uses AI",
      summary: null,
      blurb: "What the model does, and what leaves this computer.",
    },
  ];
  const active = CATEGORIES.find((c) => c.id === category) ?? CATEGORIES[0];

  return (
    <div className="pane-inner settings-wrap">
      <nav className="settings-nav" aria-label="Settings sections">
        <div className="settings-nav-head">Settings</div>
        {CATEGORIES.map((c) => (
          <button
            key={c.id}
            className={category === c.id ? "settings-cat on" : "settings-cat"}
            aria-current={category === c.id || undefined}
            onClick={() => setCategory(c.id)}
          >
            <span className="settings-cat-title">{c.title}</span>
            {c.summary && <span className="settings-cat-summary">{c.summary}</span>}
          </button>
        ))}
      </nav>

      <div className="settings-pane">
        <header className="settings-pane-head">
          <h1>{active.title}</h1>
          <p>{active.blurb}</p>
        </header>
        {error && <p className="error">{error}</p>}

        {category === "conversation" && (
          <>
            <SetRow
              name="Language"
              desc="What the model replies in and what new notes and ideas are written in. Past ideas are not rewritten."
            >
              <Seg
                value={s.language}
                options={LANGUAGES}
                onChange={(v) => {
                  // Nothing already read gets rewritten on its own — the switch
                  // changes what happens from here forward, and whether to go
                  // back and redo the rest is a real question, not a side
                  // effect of picking a language.
                  const was = s.language;
                  void update({ language: v }).then(() => {
                    if (v !== was)
                      setOfferRedigest(LANGUAGES.find((l) => l.value === v)?.label ?? "");
                  });
                }}
              />
            </SetRow>

            <Section>Replies</Section>
            <SetRow
              name="Stance"
              desc="Push back: looks for the weak spot in what you said. Lay it out: sorts and clarifies without arguing. Connect: says how it relates to other things you've said. Default: just answers."
            >
              <Seg
                value={s.chat_stance}
                options={STANCES}
                onChange={(v) => void update({ chat_stance: v })}
              />
            </SetRow>
            <SetRow
              name="Also"
              desc="Extra instructions on top of the stance. Each is a fixed line of text sent to the model."
            >
              <div className="choice wrap">
                {ANSWER_STYLES.map((st) => {
                  const on = (s.answer_styles ?? []).includes(st.id);
                  return (
                    <button
                      key={st.id}
                      type="button"
                      className={on ? "choice-btn on" : "choice-btn"}
                      data-tip={st.hint}
                      aria-pressed={on}
                      onClick={() =>
                        void update({
                          answer_styles: on
                            ? (s.answer_styles ?? []).filter((x) => x !== st.id)
                            : [...(s.answer_styles ?? []), st.id],
                        })
                      }
                    >
                      {st.label}
                    </button>
                  );
                })}
              </div>
            </SetRow>
            <SwitchRow
              name="Recall earlier ideas"
              desc="Sends the titles of your closest recorded ideas with each message, so replies can link to them. Only titles, never quotes or transcripts."
              on={s.recall}
              onChange={(v) => void update({ recall: v })}
            />

            <Section>Ending</Section>
            <SwitchRow
              name="File when quiet"
              desc="Done always files a conversation. With this on, it also files itself after a stretch of silence."
              on={s.auto_file}
              onChange={(v) => void update({ auto_file: v })}
            />
            {s.auto_file && (
              <SetRow name="Quiet for">
                <Seg
                  value={s.idle_minutes}
                  options={[
                    { value: 10, label: "10 min" },
                    { value: 30, label: "30 min" },
                    { value: 60, label: "1 hr" },
                    { value: 120, label: "2 hr" },
                  ]}
                  onChange={(v) => void update({ idle_minutes: v })}
                />
              </SetRow>
            )}
          </>
        )}

        {category === "appearance" && (
          <>
            <SetRow name="Theme" desc="System follows your computer's light or dark setting.">
              <Seg value={s.theme} options={THEMES} onChange={(v) => void update({ theme: v })} />
            </SetRow>
            <SetRow name="Accent" desc="The highlight colour for links, selections and the current model.">
              <div className="row accent-row">
                {ACCENTS.map((a) => (
                  <button
                    key={a.id || "default"}
                    className={s.accent === a.id ? "accent-swatch on" : "accent-swatch"}
                    data-tip={a.label}
                    aria-label={a.label}
                    onClick={() => void update({ accent: a.id })}
                    style={a.hex ? { ["--swatch" as string]: a.hex } : undefined}
                  />
                ))}
              </div>
            </SetRow>
            <SetRow name="Interface size" desc="Scales text and controls together. Applies when you let go.">
              <div className="row scale-row">
                <input
                  ref={scaleRef}
                  type="range"
                  className="scale-slider"
                  min={70}
                  max={130}
                  step={5}
                  value={s.ui_scale}
                  onChange={(e) => {
                    // The number moves with the hand; the interface does not.
                    // Rescaling the whole app on every step of the drag moves
                    // the slider out from under the cursor as you use it, which
                    // makes the setting fight the person changing it.
                    setS({ ...s, ui_scale: Number(e.target.value) });
                  }}
                  onMouseUp={() => {
                    applyUiScale(s.ui_scale);
                    void update({ ui_scale: s.ui_scale });
                  }}
                  onKeyUp={() => {
                    applyUiScale(s.ui_scale);
                    void update({ ui_scale: s.ui_scale });
                  }}
                />
                <span className="scale-value">{s.ui_scale}%</span>
                {s.ui_scale !== 100 && (
                  <button className="btn" onClick={() => void update({ ui_scale: 100 })}>
                    Reset
                  </button>
                )}
              </div>
            </SetRow>
          </>
        )}

        {category === "layout" && (
          <>
            <Section>Conversations rail</Section>
            {/* Nothing to choose in Simple, which has no side panels. */}
            {s.layout !== "simple" && (
              <SetRow name="Side" desc="Which side the rail sits on in the Tryptich layout. Make takes the other.">
                <Seg
                  value={s.advanced_swap}
                  options={[
                    { value: true, label: "Left" },
                    { value: false, label: "Right" },
                  ]}
                  onChange={(v) => void update({ advanced_swap: v })}
                />
              </SetRow>
            )}
            <SetRow name="Recently opened" desc="How many recent conversations to list at the top of the rail.">
              <Seg
                value={s.rail_recent_count}
                options={[
                  { value: 0, label: "Off" },
                  { value: 5, label: "5" },
                  { value: 8, label: "8" },
                  { value: 15, label: "15" },
                  { value: 25, label: "25" },
                ]}
                onChange={(v) => void update({ rail_recent_count: v })}
              />
            </SetRow>
            <SwitchRow
              name="Categories as words"
              desc="Off shows a coloured dot instead, with the word on hover."
              on={catInRows}
              onChange={setCategoriesInRows}
            />

            <Section>Map</Section>
            <SwitchRow
              name="Lock node positions"
              desc="Off lets you drag nodes around. Clicking still opens them."
              on={s.map_lock_nodes}
              onChange={(v) => void update({ map_lock_nodes: v })}
            />
          </>
        )}

        {category === "voice" && (
          <>
            <Section>Replies aloud</Section>
            <SetRow
              name="Voice"
              desc="System uses your computer's built-in voice. A downloaded voice sounds more natural and works offline."
            >
              <Seg
                value={s.voice}
                options={[
                  { value: "off", label: "Silent" },
                  { value: "system", label: "System" },
                  { value: "neural", label: "Downloaded", disabled: !(voices ?? []).some((v) => v.installed) },
                ]}
                onChange={(v) => void update({ voice: v })}
              />
            </SetRow>
            {/* Only a call sends on its own, so the pause means nothing
                outside call mode. */}
            {s.call_mode && (
              <SetRow
                name="Pause before sending"
                desc="In a call, how long after you stop talking before it sends. At zero, nothing sends until you press Send."
              >
                <div className="row scale-row">
                  <input
                    ref={silenceRef}
                    type="range"
                    className="scale-slider"
                    min={0}
                    max={5}
                    step={0.1}
                    value={s.call_silence_seconds}
                    onChange={(e) => setS({ ...s, call_silence_seconds: Number(e.target.value) })}
                    onMouseUp={() => void update({ call_silence_seconds: s.call_silence_seconds })}
                    onKeyUp={() => void update({ call_silence_seconds: s.call_silence_seconds })}
                  />
                  <span className="scale-value">
                    {s.call_silence_seconds > 0 ? `${s.call_silence_seconds.toFixed(1)}s` : "off"}
                  </span>
                </div>
              </SetRow>
            )}

            <Section>Voices</Section>
            {(voices ?? []).map((v) => {
              const selected = s.voice_id === v.id;
              const busyHere = busyVoice === v.id;
              const pct =
                busyHere && fetching
                  ? Math.round((fetching.received / (fetching.total || 1)) * 100)
                  : null;
              return (
                <div key={v.id} className={selected ? "voice-row on" : "voice-row"}>
                  <button
                    type="button"
                    className="voice-pick"
                    disabled={!v.installed}
                    data-tip={v.installed ? "Use this voice" : "Download it first"}
                    onClick={() => void update({ voice_id: v.id })}
                  >
                    <span className="voice-name">{v.name}</span>
                    <span className="voice-meta">
                      {v.installed ? "Downloaded" : `${v.download_mb}MB`}
                      {selected ? " · in use" : ""}
                    </span>
                  </button>
                  <div className="voice-actions">
                    {/* A recorded sample (examples/voice-previews.rs), so a
                        voice can be heard before it is downloaded. */}
                    <button
                      className="btn"
                      disabled={previewing !== null}
                      data-tip="Hear a sample of this voice"
                      onClick={() => {
                        setPreviewing(v.id);
                        const a = new Audio(`/voices/${v.id}.wav`);
                        a.onended = a.onerror = () => setPreviewing(null);
                        a.play().catch(() => setPreviewing(null));
                      }}
                    >
                      {previewing === v.id ? "Playing…" : "Preview"}
                    </button>
                    {!v.installed && (
                      <button
                        className={busyHere ? "btn busy" : "btn"}
                        disabled={busyVoice !== null}
                        onClick={() => {
                          setBusyVoice(v.id);
                          setError(null);
                          installVoice(v.id)
                            .then(() => voiceList().then(setVoices))
                            .catch((e) => setError(String(e)))
                            .finally(() => setBusyVoice(null));
                        }}
                      >
                        {busyHere && <span className="spinner" aria-hidden="true" />}
                        {busyHere
                          ? pct !== null
                            ? `Downloading… ${pct}%`
                            : "Downloading…"
                          : "Download"}
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
            {voices === null && <p className="blurb">Loading voices…</p>}
            {voices?.length === 0 && <p className="blurb">No voices available.</p>}

            <Section>Dictation</Section>
            <SetRow
              name="Speech model"
              desc="Turns what you say into text, on this computer. Runs on the CPU, works offline."
            >
              {speech?.installed ? (
                <span className="set-desc">Installed</span>
              ) : downloading ? (
                <span className="set-desc">
                  Downloading… {Math.round((downloading.received / (downloading.total || 1)) * 100)}%
                </span>
              ) : (
                <button className="btn" onClick={() => void downloadSpeechModel()}>
                  Download · {speech?.mb ?? 488}MB
                </button>
              )}
            </SetRow>
          </>
        )}

        {category === "engine" && (
          <Engine onChanged={() => void embeddedStatus().then(setServer).catch(() => {})} />
        )}

        {category === "categories" && <CategoryManager key={catOpen.n} startAdding={catOpen.adding} />}

        {category === "make" && (
          <>
            {s.presets.map((preset, i) => (
              <div key={preset.id} className="preset">
                {/* The name and its way out on one line. "Remove" was a
                    full-width button under the wording, the same size and
                    weight as everything else on the page — the largest thing
                    in the block was the one that destroys it. */}
                <div className="preset-top">
                  <input
                    className="field preset-name"
                    value={preset.name}
                    onChange={(e) => {
                      const presets = [...s.presets];
                      presets[i] = { ...preset, name: e.target.value };
                      setS({ ...s, presets });
                    }}
                    onBlur={() => void update({ presets: s.presets })}
                  />
                  <ArmedButton
                    tip={`Remove “${preset.name}”`}
                    danger
                    onFire={() => {
                      const presets = s.presets.filter((x) => x.id !== preset.id);
                      setS({ ...s, presets });
                      void update({ presets });
                    }}
                  >
                    <IconTrash />
                  </ArmedButton>
                </div>
                <textarea
                  className="field preset-prompt"
                  rows={4}
                  value={preset.prompt}
                  onChange={(e) => {
                    const presets = [...s.presets];
                    presets[i] = { ...preset, prompt: e.target.value };
                    setS({ ...s, presets });
                  }}
                  // Saved on leaving the box rather than on every keystroke: this
                  // writes a file and emits to every window, and doing that per
                  // character would fight the person typing.
                  onBlur={() => void update({ presets: s.presets })}
                />
                {/* What it is asking to be made, beside the wording that asks
                    for it. The shape reaches the model — a deck and an essay
                    are not the same text in two wrappers — so it belongs with
                    the instruction rather than on the Save button. */}
                <div className="row preset-formats">
                  {OUTPUT_FORMATS.map((f) => (
                    <button
                      key={f.value}
                      className={(preset.format ?? "markdown") === f.value ? "btn on" : "btn"}
                      data-tip={f.blurb}
                      onClick={() => {
                        const presets = [...s.presets];
                        presets[i] = { ...preset, format: f.value };
                        setS({ ...s, presets });
                        void update({ presets });
                      }}
                    >
                      {f.label}
                    </button>
                  ))}
                </div>
              </div>
            ))}
            <div className="row">
              <button
                className="btn"
                onClick={() => resetPresets().then(setS).catch((e) => setError(String(e)))}
              >
                Restore defaults
              </button>
              <span className="set-desc">Brings back the built-in buttons. Yours are kept.</span>
            </div>
          </>
        )}

        {category === "files" && (
          <>
            <Section>Transcripts</Section>
            <SetRow
              name="Markdown folder"
              desc="Every conversation is also saved here as a plain Markdown file, so you keep it even without this app."
            >
              <div className="path-col">
                <p className="path">{dir}</p>
                {dirError && <p className="blurb warn">{dirError}</p>}
                <div className="row">
                  <button className="btn" onClick={() => void chooseDir()}>
                    Choose…
                  </button>
                  <button className="btn" onClick={() => void useDefaultDir()}>
                    Use default
                  </button>
                </div>
              </div>
            </SetRow>

            <Section>Import</Section>
            <SetRow
              name="Import a document"
              desc="Notes, an essay or a PDF. It is added to the current folder like a conversation, then read for ideas."
            >
              <button className="btn" disabled={importing} onClick={() => void importDocument()}>
                {importing && <span className="spinner" aria-hidden="true" />}
                {importing ? "Reading…" : "Choose…"}
              </button>
            </SetRow>
            {importNote && <p className="blurb">{importNote}</p>}
            <Section hint="Each import is its own batch, so you can move it to another folder later.">
              Past imports
            </Section>
            <ImportBatches />
          </>
        )}

        {category === "general" && (
          <>
            <Section>Helper</Section>
            <SwitchRow
              name="Bubik"
              desc="The tree at the top left. Answers questions and does small jobs in the app."
              on={s.helper !== false}
              onChange={(v) => void update({ helper: v })}
            />
            {s.helper !== false && (
              <SwitchRow
                name="Bubik asks first"
                desc="Sometimes, when you open him, he starts with a question about one of your ideas."
                on={s.helper_asks_first !== false}
                onChange={(v) => void update({ helper_asks_first: v })}
              />
            )}
            {/* Only meaningful while Bubik is on: nothing else makes a talk
                with him for the digest to read. */}
            {s.helper !== false && (
              <SwitchRow
                name="Read talks with Bubik for ideas"
                desc="Off keeps chats with the helper out of the digest."
                on={s.digest_talks}
                onChange={(v) => void update({ digest_talks: v })}
              />
            )}

            <Section>Hints</Section>
            <SwitchRow
              name="Show explanations"
              desc="Show these descriptions under each setting instead of behind the ?."
              on={s.show_explanations}
              onChange={(v) => void update({ show_explanations: v })}
            />
            <SwitchRow
              name="Quick suggestions"
              desc="Every other new chat, offer one quick change to how the model replies."
              on={s.quick_tune}
              onChange={(v) => void update({ quick_tune: v })}
            />

            <Section>Diagnostics</Section>
            <SwitchRow
              name="Reply timing"
              desc="A line under each reply showing time spent on recall, reading the prompt, and writing."
              on={s.show_timing}
              onChange={(v) => void update({ show_timing: v })}
            />
            <SwitchRow
              name="Crash notice"
              desc="After a crash, say so on the next launch and offer to open the transcripts folder."
              on={s.show_crash_notice !== false}
              onChange={(v) => void update({ show_crash_notice: v })}
            />
          </>
        )}

        {category === "about" && (
          <>
            {/* Stated in the app, not only in a README. Someone using this to think
                through something that matters deserves to know what is machine-made
                without going looking for it. */}
            <ul className="plain-list">
              <li>Ideas are pulled out by a model. It can misread, so every idea links to the exact words it came from.</li>
              <li>If the model can't quote where an idea came from, the idea is dropped. The Ideas page shows how often.</li>
              <li>Margin notes are the model's, marked <b>AI</b>. They never become ideas.</li>
              <li>The chat gets one fixed instruction, set by the stance in <i>Conversation</i>. It is the same for every model. The app adds nothing else.</li>
              <li>With Recall on, the chat also gets the <i>titles</i> of ideas in the current folder. Nothing else of yours.</li>
              <li>Nothing leaves this computer unless you choose a cloud model.</li>
            </ul>
          </>
        )}

        {redigesting && <p className="blurb">Queuing conversations…</p>}
        {redigestNote && <p className="blurb">{redigestNote}</p>}
      </div>

      {offerRedigest && (
        <Confirm
          title={`Queue all conversations to be read again in ${offerRedigest}? Existing ideas stay as they are. Nothing runs until you press Read.`}
          onCancel={() => setOfferRedigest(null)}
          onConfirm={() => {
            setOfferRedigest(null);
            setRedigesting(true);
            setRedigestNote(null);
            reextractAll()
              .then((n) =>
                setRedigestNote(
                  n > 0
                    ? `Queued ${n} conversation${n === 1 ? "" : "s"}. Press Read to start.`
                    : "Nothing to queue.",
                ),
              )
              .catch((e) => setRedigestNote(String(e)))
              .finally(() => setRedigesting(false));
          }}
        />
      )}
    </div>
  );
}


/** One setting: what it is on the left, its control on the right. What it does
 *  sits under the ? beside the name — on the page instead, when explanations
 *  are turned on. The control carries no label of its own. */
function SetRow({
  name,
  desc,
  children,
}: {
  name: ReactNode;
  desc?: ReactNode;
  children: ReactNode;
}) {
  const inline = useInlineExplanations();
  return (
    <div className="set-row">
      <div className="set-text">
        <span className="set-name">
          {name}
          {desc && inline === false && <Mark>{desc}</Mark>}
        </span>
        {desc && inline === true && <span className="set-desc">{desc}</span>}
      </div>
      <div className="set-control">{children}</div>
    </div>
  );
}

/** An on/off switch, for the right of a setting row. */
function Toggle({
  on,
  onChange,
  disabled,
  label,
}: {
  on: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
  label: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label}
      disabled={disabled}
      className={on ? "switch on" : "switch"}
      onClick={() => onChange(!on)}
    >
      <span className="switch-knob" />
    </button>
  );
}

/** The common setting: a name, a brief description, and a switch. */
function SwitchRow({
  name,
  desc,
  on,
  onChange,
  disabled,
}: {
  name: string;
  desc?: ReactNode;
  on: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <SetRow name={name} desc={desc}>
      <Toggle on={on} onChange={onChange} disabled={disabled} label={name} />
    </SetRow>
  );
}

/** A row of small buttons where one answer is chosen. */
function Seg<T extends string | number | boolean>({
  value,
  options,
  onChange,
}: {
  value: T;
  options: { value: T; label: string; hint?: string; disabled?: boolean }[];
  onChange: (v: T) => void;
}) {
  return (
    <div className="choice">
      {options.map((o) => (
        <button
          key={String(o.value)}
          type="button"
          className={value === o.value ? "choice-btn on" : "choice-btn"}
          data-tip={o.hint}
          disabled={o.disabled}
          aria-pressed={value === o.value}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
