import { useEffect, useState, type ReactNode } from "react";
import ImportBatches from "./ImportBatches";
import { rememberImport } from "../lib/imports";
import ArmedButton from "./ArmedButton";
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
  MAP_STYLES,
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
  { value: "auto", label: "Match the system" },
  { value: "dark", label: "Dark" },
  { value: "ember", label: "Ember" },
  { value: "ink", label: "Ink" },
  { value: "slate", label: "Slate" },
  { value: "light", label: "Light" },
  { value: "paper", label: "Paper" },
];

type Category =
  | "appearance"
  | "conversation"
  | "voice"
  | "engine"
  | "writing"
  | "import"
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
  const [category, setCategory] = useState<Category>("conversation");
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
      setImportNote("Imported. It is with the conversations in this folder, waiting to be read.");
    } catch (e) {
      setImportNote(String(e));
    } finally {
      setImporting(false);
    }
  }

  if (!s) return <div className="pane-inner" />;

  const themeLabel = THEMES.find((t) => t.value === s.theme)!.label;
  const voiceLabel = s.call_mode
    ? "call mode"
    : s.voice === "off"
      ? "silent"
      : s.voice === "neural"
        ? "downloaded voice"
        : "system voice";

  // Sorted core-first, the way the app is used: the conversation and how it
  // answers, then how it looks, then the voice, then what runs it, then the
  // files it writes, then what it reads in, then the standing note on AI.
  const CATEGORIES: { id: Category; title: string; summary: string | null; blurb: string }[] = [
    {
      id: "conversation",
      title: "Conversation",
      summary:
        s.chat_stance === "challenge"
          ? "pushes back"
          : s.chat_stance === "organize"
            ? "lays it out"
            : s.chat_stance === "connect"
              ? "makes connections"
              : "default",
      blurb: "How the model answers, what it remembers, and how a session ends.",
    },
    {
      id: "appearance",
      title: "Appearance",
      summary: themeLabel,
      blurb: "Theme, accent, type size, the map, and the conversations rail.",
    },
    {
      id: "voice",
      title: "Voice & dictation",
      summary: voiceLabel,
      blurb: "Speech in and speech out: call mode, dictation, and the voice that reads replies.",
    },
    {
      id: "engine",
      title: "Models & engine",
      summary: server?.server_ready ? server.server_build ?? "ready" : "none installed",
      blurb: "The models the app talks to, and the engine that runs one on this machine.",
    },
    {
      id: "writing",
      title: "Writing & files",
      summary: `${s.presets.length} instructions`,
      blurb: "The Make buttons, and where your Markdown copies are kept.",
    },
    {
      id: "import",
      title: "Import",
      summary: importing ? "reading…" : "documents",
      blurb: "Read a finished document back into ideas.",
    },
    {
      id: "about",
      title: "How this app uses AI",
      summary: null,
      blurb: "What leaves this machine, and what never does.",
    },
  ];
  const active = CATEGORIES.find((c) => c.id === category) ?? CATEGORIES[0];
  const mapChoices = MAP_STYLES.filter((m) => !m.hidden).map((m) => ({
    value: m.value,
    label: m.label,
    hint: m.blurb,
  }));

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

        {category === "appearance" && (
          <>
            <Section>Look</Section>
            <SwitchRow
              name="Explanations on the page"
              desc="Show each explanation on the page, as a line under the setting it belongs to. Leave this off and the words wait under the small ? beside each name — the page stays controls, and nothing is lost."
              on={s.show_explanations}
              onChange={(v) => void update({ show_explanations: v })}
            />
            <SetRow name="Theme" desc="The colours the whole app is drawn in. Pick one and it applies straight away; “Match the system” follows whatever your computer is set to, light or dark.">
              <Seg value={s.theme} options={THEMES} onChange={(v) => void update({ theme: v })} />
            </SetRow>
            <SetRow name="Accent" desc="The one bright colour used for links, highlights, the chosen model, and the line under a selected row. “Theme default” keeps whatever the theme already uses.">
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
            <SetRow name="Interface size" desc="Makes everything bigger or smaller at once — text, buttons and the gaps between them — so the layout keeps its proportions instead of breaking. Drag the slider and the change lands when you let go.">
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

            <Section>The map</Section>
            <SetRow name="Arrangement" desc="Where the ideas sit on the map. Classic lays each conversation and its ideas on a circle; Neuron is a force graph whose shape comes from what connects to what; Galaxy puts ideas in orbit around the conversation they came from. None of them hides anything — it is the same map, drawn differently.">
              <Seg
                value={s.map_style}
                options={mapChoices}
                onChange={(v) => void update({ map_style: v })}
              />
            </SetRow>
            {/* The galaxy's hidden layer. Offered here and nowhere else — the
                map's own arrange panel keeps the three arrangements it is for. */}
            {s.map_style === "galaxy" && (
              <SwitchRow
                name="Worlds, lit"
                desc="A quiet extra for the Galaxy arrangement: every node is drawn as a small world, lit from one side, with bands or craters. The colour is still the idea's own."
                on={s.secret_galaxy}
                onChange={(v) => void update({ secret_galaxy: v })}
              />
            )}
            {s.map_style === "forest" && (
              <SwitchRow
                name="Mixed woodland"
                desc="A quiet extra for the Forest arrangement: each conversation grows its own kind of tree — acacia, baobab, oak, birch — instead of all firs."
                on={s.secret_trees}
                onChange={(v) => void update({ secret_trees: v })}
              />
            )}
            <SwitchRow
              name="Lock node positions"
              desc="On, the map stays exactly as it is drawn. Off, you can drag a node out of the way and it stays where you put it. Clicking a node still opens it either way."
              on={s.map_lock_nodes}
              onChange={(v) => void update({ map_lock_nodes: v })}
            />

            <Section>The conversations rail</Section>
            <SwitchRow
              name="Show categories as words"
              desc="How a conversation's category shows in the rail. On, it is the word itself; off, it is a small coloured dot and the word appears when you hover. Either way it is the colour the map paints the group with."
              on={catInRows}
              onChange={setCategoriesInRows}
            />

            {/* Nothing to choose in Simple, which has no side panels — the
                heading goes with the row. */}
            {s.layout !== "simple" && (
              <>
                <Section>Layout</Section>
                <SetRow name="Conversations side" desc="In the Tryptich layout, which side the list of conversations sits on. Make takes the other side, and the thinking stays in the middle where you can see it.">
                  <Seg
                    value={s.advanced_swap}
                    options={[
                      { value: false, label: "Right" },
                      { value: true, label: "Left" },
                    ]}
                    onChange={(v) => void update({ advanced_swap: v })}
                  />
                </SetRow>
              </>
            )}
          </>
        )}

        {category === "conversation" && (
          <>
            <Section>Language</Section>
            <SetRow
              name="Language"
              desc="What the model replies in, and what your notes, titles and ideas are written in from here on. Changing it rewrites nothing already recorded — afterwards the app offers to re-read old conversations if you want everything in the new language."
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

            <Section>How it responds</Section>
            <SetRow
              name="Stance"
              desc="How the model treats what you say. “Push back” argues the substance, testing a thought by looking for its weak part. “Lay it out” sorts and clarifies without disagreeing. “Just make the connections” leaves the point alone and says how it relates to other things said or recorded. The default does none of that, and simply answers. It also shapes what the margin notes on an idea tend to say."
            >
              <Seg
                value={s.chat_stance}
                options={[
                  { value: "neutral", label: "Default" },
                  { value: "challenge", label: "Push back" },
                  // Renamed in the interface only. The stored value stays
                  // "organize" — it is in everyone's settings file already.
                  { value: "organize", label: "Lay it out" },
                  { value: "connect", label: "Just make the connections" },
                ]}
                onChange={(v) => void update({ chat_stance: v })}
              />
            </SetRow>
            <SetRow name="Also answer" desc="Extra instructions added on top of the stance above. Pick as many as you like; each one is a single fixed line handed to the model, never anything built from what you said.">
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

            <Section>Memory</Section>
            <SwitchRow
              name="Recall earlier ideas"
              desc="With this on, every message also carries the titles of the ideas already recorded in this folder that are closest to what you just said, so a reply can point out how the two connect. Titles only — never claims, quotes or transcripts. Turn it off and even those stop leaving."
              on={s.recall}
              onChange={(v) => void update({ recall: v })}
            />

            <Section>Replies</Section>
            <SwitchRow
              name="Generation timing"
              desc="A small line under each reply saying where the time went: choosing which earlier ideas to recall, the model reading the prompt, and the model writing."
              on={s.show_timing}
              onChange={(v) => void update({ show_timing: v })}
            />
            <SwitchRow
              name="Quick suggestions"
              desc="Every second new chat, one question appears under the call button offering a quick change to how the AI behaves — like having it push back, or keep its replies brief. It is how most people find these settings; this turns the offer off."
              on={s.quick_tune}
              onChange={(v) => void update({ quick_tune: v })}
            />

            <Section>The helper</Section>
            <SwitchRow
              name="Bubik"
              desc="The little tree at the top left. He answers questions, does small jobs in the app when you press his cards, and pops out after big moments like an import. Turn him off and he stays out of the way."
              on={s.helper !== false}
              onChange={(v) => void update({ helper: v })}
            />
            {/* Only meaningful while Bubik is on: nothing else makes a talk
                with him for the digest to read. */}
            {s.helper !== false && (
              <SwitchRow
                name="Read talks with Bubik"
                desc="The digest reads your conversations for ideas. With this on it reads your talks with Bubik too; with it off they stay out, because talking to the helper is not quite the same as thinking something through yourself."
                on={s.digest_talks}
                onChange={(v) => void update({ digest_talks: v })}
              />
            )}

            <Section>Ending a session</Section>
            <SwitchRow
              name="File automatically when quiet"
              desc="A conversation files itself when you press Done. With this on it also files after a stretch of silence — handy if you wander off mid-thought, though it does mean a conversation can end before you meant it to."
              on={s.auto_file}
              onChange={(v) => void update({ auto_file: v })}
            />
            {s.auto_file && (
              <SetRow name="Quiet for" desc="How long the app waits with nothing said before it files the conversation on its own.">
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

            <Section>Startup</Section>
            <SwitchRow
              name="Say when the app closed unexpectedly"
              desc="If the app is killed or crashes, the next launch says so and offers to open the folder where every conversation is kept as a plain file. Turn this off and it stays quiet. Nothing about what is saved changes either way."
              on={s.show_crash_notice !== false}
              onChange={(v) => void update({ show_crash_notice: v })}
            />
          </>
        )}

        {category === "voice" && (
          <>
            <Section>Replies aloud</Section>
            <SetRow name="Voice" desc="Which voice reads replies aloud. “This machine” uses the voice already set up on your computer and downloads nothing; a downloaded voice sounds more natural and works offline. Download one below.">
              <Seg
                value={s.voice}
                options={[
                  { value: "off", label: "Silent" },
                  { value: "system", label: "This machine" },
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
                desc="In a call, how long the app waits after you stop talking before it sends what you said. Thinking out loud has pauses in it, so a little room helps. At zero nothing sends itself — what you said waits for Send."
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
            <p className="set-desc" style={{ marginBottom: "0.7rem" }}>
              A downloaded voice sounds more natural than your computer's own and works with no
              network. Download any of these, then choose one above.
            </p>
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
                    data-tip={v.installed ? "Read replies in this voice" : "Download it first"}
                    onClick={() => void update({ voice_id: v.id })}
                  >
                    <span className="voice-name">{v.name}</span>
                    <span className="voice-meta">
                      {v.installed ? "Downloaded" : `${v.download_mb}MB`}
                      {selected ? " · in use" : ""}
                    </span>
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
              );
            })}
            {voices === null && <p className="blurb">Reading the list of voices…</p>}

            <Section>Dictation</Section>
            {speech?.installed ? (
              <p className="blurb">Installed, runs on the CPU.</p>
            ) : downloading ? (
              <p className="blurb">
                Downloading… {Math.round((downloading.received / (downloading.total || 1)) * 100)}%
              </p>
            ) : (
              <>
                <p className="blurb">About {speech?.mb ?? 488}MB, once, offline.</p>
                <button className="btn" onClick={() => void downloadSpeechModel()}>
                  Download the speech model
                </button>
              </>
            )}
          </>
        )}

        {category === "engine" && (
          <>
            <Section>The engine</Section>
            <Engine onChanged={() => void embeddedStatus().then(setServer).catch(() => {})} />
          </>
        )}

        {category === "writing" && (
          <>
            <Section>Make instructions</Section>
            <p className="set-desc" style={{ marginBottom: "0.7rem" }}>
              Each Make button sends the wording below, with the folder in front of the model.
            </p>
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
                Put them all back
              </button>
              <span className="set-desc">
                Restores the instructions the app ships with. Anything you wrote yourself is kept.
              </span>
            </div>

            <Section>Transcripts</Section>
            <SetRow
              name="Markdown folder"
              desc="Every conversation is also written out as a plain Markdown file, so the record is yours and outlives this app. This is the folder those copies go in; the default sits inside the app's own data folder, or choose anywhere you like."
            >
              <div className="path-col">
                <p className="path">{dir}</p>
                {dirError && <p className="blurb warn">{dirError}</p>}
                <div className="row">
                  <button className="btn" onClick={() => void chooseDir()}>
                    Choose a folder
                  </button>
                  <button className="btn" onClick={() => void useDefaultDir()}>
                    Back to the default
                  </button>
                </div>
              </div>
            </SetRow>
          </>
        )}

        {category === "import" && (
          <>
            <Section>Import a document</Section>
            <SetRow
              name="Read a finished document"
              desc="Bring in a finished piece of writing — notes, an essay, a PDF. It is filed in the current folder as if it were a conversation, then read for ideas like any other."
            >
              <button className="btn" disabled={importing} onClick={() => void importDocument()}>
                {importing && <span className="spinner" aria-hidden="true" />}
                {importing ? "Reading the document…" : "Choose a file…"}
              </button>
            </SetRow>
            {importNote && <p className="blurb">{importNote}</p>}
            <Section>Past imports</Section>
            <p className="set-desc" style={{ marginBottom: "0.7rem" }}>
              Each import is remembered on its own, so one export can be moved into a folder of its
              own long after it came in.
            </p>
            <ImportBatches />
          </>
        )}

        {category === "about" && (
          <>
            {/* Stated in the app, not only in a README. Someone using this to think
                through something that matters deserves to know what is machine-made
                without going looking for it. */}
            <ul className="plain-list">
              <li>Ideas are recorded by a model taking notes. It can misread, so every idea links back to the exact words it came from.</li>
              <li>An idea the model cannot quote is discarded rather than shown. The Ideas page reports how often that happens.</li>
              <li>Notes in the margin are the model's, marked <b>AI</b>, and never become recorded ideas.</li>
              <li>The chat runs on one of a few fixed instructions, chosen in <i>Conversation</i> — arguing the substance, organizing it without arguing, or leaving it alone and drawing the connections around it — the same one every time regardless of model. Nothing about this app or its extraction is added.</li>
              <li>With Recall on, the chat is also handed the <i>titles</i> of ideas already recorded in the folder you are in. Nothing else of yours reaches it, and turning Recall off removes even that.</li>
              <li>Nothing leaves this machine unless a remote model is chosen in Models.</li>
            </ul>
          </>
        )}

        {redigesting && <p className="blurb">Queuing conversations to be read again…</p>}
        {redigestNote && <p className="blurb">{redigestNote}</p>}
      </div>

      {offerRedigest && (
        <Confirm
          title={`Queue everything to be read again in ${offerRedigest}? Ideas already recorded keep the language they were written in — only conversations you re-read from now on come out in ${offerRedigest}. Nothing is read until you press Read.`}
          onCancel={() => setOfferRedigest(null)}
          onConfirm={() => {
            setOfferRedigest(null);
            setRedigesting(true);
            setRedigestNote(null);
            reextractAll()
              .then((n) =>
                setRedigestNote(
                  n > 0
                    ? `Queued ${n} conversation${n === 1 ? "" : "s"} to be read again in ${offerRedigest}. Press Read to start.`
                    : "Nothing to queue yet.",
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
