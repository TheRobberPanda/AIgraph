import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { LocalKind, Selected } from "./chat";

export type Theme = "auto" | "dark" | "light" | "ember" | "ink" | "slate" | "paper";

export interface ModelChoice {
  kind: LocalKind;
  host: string;
  model: string;
}

/** Accent colours on offer, one swatch each. */
export const ACCENTS: { id: string; label: string; hex: string }[] = [
  { id: "", label: "Theme default", hex: "" },
  { id: "coral", label: "Coral", hex: "#e08659" },
  { id: "gold", label: "Gold", hex: "#dba53f" },
  { id: "verdant", label: "Verdant", hex: "#7ead6f" },
  { id: "haze", label: "Haze", hex: "#9fb8d4" },
  { id: "rose", label: "Rose", hex: "#c9899f" },
  { id: "iris", label: "Iris", hex: "#a396c4" },
];

export interface Settings {
  theme: Theme;
  ui_scale: number;
  /** File a conversation by itself once it has gone quiet. Off. */
  auto_file: boolean;
  /** Minutes of quiet before that happens, when it is switched on. */
  idle_minutes: number;
  transcripts_dir: string;
  chat: ModelChoice | null;
  extraction: ModelChoice | null;
  /** Short answers, read aloud — for talking rather than reading. */
  call_mode: boolean;
  voice: Voice;
  /** Which downloaded voice reads replies aloud, by id. */
  voice_id: string;
  /** Hand the chat the titles of ideas already recorded. */
  recall: boolean;
  /** Let the model think out loud before answering. */
  reasoning: boolean;
  /** Reasoning was switched on by the app for a model that needed it, not by
   *  the person. Picking another model switches it back off. */
  reasoning_auto?: boolean;
  /** The language everything is written in. "auto" follows the text. */
  language: Language;
  /** Whether the chat pushes back on what's said, or just helps lay it out. */
  chat_stance: ChatStance;
  /** Seconds of quiet in a call before what you said is sent. */
  call_silence_seconds: number;
  /** Seconds of open microphone with nothing said before dictation stops
   *  itself outside a call. 0 means never. */
  mic_timeout_seconds: number;
  runtime: Runtime;
  layout: Layout;
  /** Say so on the next launch if the last one closed unexpectedly. */
  show_crash_notice: boolean;
  /** The folder the app opens in — the last one used, remembered across restarts. */
  current_folder: number;
  /** Whether explanations sit on the page or wait under a hint. */
  show_explanations: boolean;
  /** Whether an idea's notes are followed by a question about them. */
  ask_why: boolean;
  map_style: MapStyle;
  /** A hidden extra for the galaxy: nodes drawn as textured worlds. */
  secret_galaxy: boolean;
  /** A hidden extra for the forest: mixed species instead of one fir. */
  secret_trees: boolean;
  /** The inverse workflow: read a document back into ideas and a map. */
  learning_mode: boolean;
  /** How hard the map's nodes push each other apart. */
  map_spread: MapSpread;
  /** Whether the map's nodes can be dragged out of place. */
  map_lock_nodes: boolean;
  /** Advanced layout order: conversations left, Make right. */
  advanced_swap: boolean;
  /** Show how long each reply took, and where the time went. */
  show_timing: boolean;
  /** Offer one quick change to how the AI behaves on some new chats. */
  quick_tune: boolean;
  /** Bubik, the helper tree. On. */
  helper: boolean;
  /** The digest reads the talks with Bubik too. Off. */
  digest_talks: boolean;
  /** Extra ways of answering, on top of how it responds. */
  answer_styles: AnswerStyle[];
  /** The accent colour id. Empty means the theme's own. */
  accent: string;
  /** The one-click instructions on the Make tab, yours to edit. */
  presets: Preset[];
  /** Which OpenRouter provider each model goes through, by model id: an
   *  endpoint tag, or "sort:price" / "sort:throughput" / "sort:latency". */
  router_routes: Record<string, string>;
  /** The one-click questions on the Ask tab. `format` is ignored there. */
  ask_presets: Preset[];
}

/** A named instruction, one button on the Make tab. */
export interface Preset {
  /** Stable across renames, so editing the label does not orphan the entry. */
  id: string;
  name: string;
  prompt: string;
  /** What pressing it is meant to produce. The model is told the shape to
   *  write in, and saving the answer writes that kind of file. */
  format: OutputFormat;
}

/**
 * What an instruction is asking the model to make.
 *
 * Not a save-time choice, a write-time one. A deck and an essay are not the
 * same text in two wrappers — one is a sequence of slides with a title and
 * four bullets each, the other is prose with headings — so the format has to
 * reach the model, not just the file writer. That is why it lives on the
 * preset beside the wording rather than on the Save button.
 */
export type OutputFormat = "markdown" | "pdf" | "docx" | "pptx";

export const OUTPUT_FORMATS: {
  value: OutputFormat;
  label: string;
  /** What the file ends in, and what the save dialog offers. */
  ext: string;
  blurb: string;
}[] = [
  {
    value: "markdown",
    label: "Markdown",
    ext: "md",
    blurb: "Plain text with headings. Opens anywhere, and stays readable in fifty years.",
  },
  {
    value: "pdf",
    label: "PDF",
    ext: "pdf",
    blurb: "Typeset for reading and printing. Nobody can edit it, which is sometimes the point.",
  },
  {
    value: "docx",
    label: "Word",
    ext: "docx",
    blurb: "A document to be edited by somebody else, in Word or anything that reads it.",
  },
  {
    value: "pptx",
    label: "Slides",
    ext: "pptx",
    blurb: "A deck. The model writes in slides — a title and a few lines each — rather than prose.",
  },
];

export function formatLabel(f: OutputFormat): string {
  return OUTPUT_FORMATS.find((x) => x.value === f)?.label ?? "Markdown";
}

export function formatExt(f: OutputFormat): string {
  return OUTPUT_FORMATS.find((x) => x.value === f)?.ext ?? "md";
}

/** One place at a time, or everything around the conversation at once. */
export type Layout = "simple" | "advanced" | "classic";

/**
 * How the map arranges itself.
 *
 * Classic is the one on offer. The rest are archived: each still renders for
 * anyone who already chose it, but no picker offers them. Nothing is ever
 * hidden by one — a style that dropped nodes would be a filter wearing an
 * appearance setting's clothes.
 */
export type MapStyle = "nodes" | "forest" | "sunflower" | "galaxy" | "simplified";

/**
 * How widely the map's ideas are spaced apart.
 *
 * Separate from the arrangement, which decides *where* things go. This decides
 * the spacing between ideas once they are there — in every arrangement, not
 * just the force layout.
 */
export type MapSpread = "loose" | "balanced" | "tight";

export const MAP_SPREADS: { value: MapSpread; label: string; blurb: string }[] = [
  { value: "loose", label: "Roomy", blurb: "Wide spacing between ideas. The map gets large." },
  { value: "balanced", label: "Balanced", blurb: "The default spacing." },
  { value: "tight", label: "Close", blurb: "Ideas sit close together; the shape stays compact." },
];

/** `hidden` styles still render if already chosen, but no picker offers them. */
export const MAP_STYLES: { value: MapStyle; label: string; blurb: string; hidden?: true }[] = [
  {
    value: "simplified",
    // Renamed in the interface only; the stored value stays "simplified".
    label: "Classic",
    blurb: "Obsidian's graph view: grey dots sized by their links, names that fade in as you zoom, hover to light up what connects.",
  },
  {
    value: "forest",
    label: "Forest",
    // Archived: see TODO.md, "Archived arrangements".
    hidden: true,
    blurb: "A tree per conversation, side by side, with its ideas as the roots beneath it.",
  },
  {
    value: "sunflower",
    label: "Sunflower",
    // Archived: see TODO.md, "Archived arrangements".
    hidden: true,
    blurb: "A sunflower per conversation; its ideas are flowers in the grass around it, joined by drifting pollen.",
  },
  {
    value: "nodes",
    // Renamed in the interface only. The stored value stays "nodes" — it is
    // in everyone's settings file already, and a rename that reaches the disk
    // costs a migration to buy nothing.
    label: "Neuron",
    // Archived: see TODO.md, "Archived arrangements".
    hidden: true,
    blurb: "A force-directed graph. Everything is a peer; the shape comes from what connects to what.",
  },
  {
    value: "galaxy",
    label: "Galaxy",
    // Archived: see TODO.md, "Archived arrangements".
    hidden: true,
    blurb: "Ideas orbit the conversation they came from. Ideas linked to each other share a ring.",
  },
];
export type Voice = "off" | "system" | "neural";

/** Argue the substance, or just help lay it out. */
export type ChatStance = "neutral" | "challenge" | "organize" | "connect";

/** Extra ways of answering. Each adds one fixed line to what the model is told. */
export type AnswerStyle = "brief" | "examples" | "questions" | "plain" | "steps" | "analogies";

export const ANSWER_STYLES: { id: AnswerStyle; label: string; hint: string }[] = [
  { id: "brief", label: "Brief", hint: "A few sentences unless more is asked for" },
  { id: "plain", label: "Plain words", hint: "Everyday language, no jargon" },
  { id: "examples", label: "With examples", hint: "A concrete example for anything abstract" },
  { id: "analogies", label: "Analogies", hint: "Explain through a comparison" },
  { id: "steps", label: "Step by step", hint: "Lay out reasoning as numbered steps" },
  { id: "questions", label: "End with a question", hint: "Close with one question that moves the thought on" },
];

export type Language = "auto" | "english" | "polish" | "spanish";

/** The languages on offer, and what to call them on screen. */
export const LANGUAGES: { value: Language; label: string }[] = [
  { value: "auto", label: "Follow what I write" },
  { value: "english", label: "English" },
  { value: "polish", label: "Polski" },
  { value: "spanish", label: "Espa\u00f1ol" },
];

/** How the model that runs inside the app is run. */
export interface Runtime {
  /** Layers handed to the GPU. 0 keeps everything on the CPU. */
  gpu_layers: number;
  context_length: number;
  kv_cache_on_gpu: boolean;
  keep_in_memory: boolean;
  /** 0 lets llama.cpp decide from the machine. */
  threads: number;
  parallel: number;
  batch_size: number;
  ubatch_size: number;
  kv_unified: boolean;
  flash_attention: boolean;
  mlock: boolean;
  temperature: number;
  top_p: number;
  top_k: number;
  repeat_penalty: number;
  /** Key/value cache storage; quantised needs flash attention. */
  kv_cache_type: "f16" | "q8_0" | "q4_0";
  /** Tokens of shared prefix worth shifting into place instead of rereading. 0 is off. */
  cache_reuse: number;
  /** GGUF file name of a small same-family model for speculative decoding. Empty is off. */
  draft_model: string;
  draft_max: number;
  /** Context Ollama allocates, the same on every request. */
  ollama_context: number;
}

export interface ActiveModels {
  chat: Selected | null;
  extraction: Selected | null;
}

export function getSettings(): Promise<Settings> {
  return invoke<Settings>("get_settings");
}

export function saveSettings(settings: Settings): Promise<Settings> {
  return invoke<Settings>("save_settings", { settings });
}

/** Put the Make tab's instructions back to what they shipped as. */
export function resetPresets(): Promise<Settings> {
  return invoke<Settings>("reset_presets");
}

/** A full Make instruction, written by the model from an example and a list of don'ts. */
export function writePresetPrompt(sample: string, avoid: string[]): Promise<string> {
  return invoke<string>("write_preset_prompt", { sample, avoid });
}

export function activeModels(): Promise<ActiveModels> {
  return invoke<ActiveModels>("active_models");
}

export function chooseModel(
  role: "chat" | "extraction",
  kind: LocalKind,
  host: string,
  model: string,
): Promise<void> {
  return invoke("choose_model", { role, kind, host, model });
}

export function transcriptsDir(): Promise<string> {
  return invoke<string>("transcripts_dir");
}

/** Move where transcripts are written from here on. "" means the default. */
export function setTranscriptsDir(path: string): Promise<string> {
  return invoke<string>("set_transcripts_dir", { path });
}

/** Re-read every conversation, or only those in one folder. */
export function reextractAll(folder?: number | null): Promise<number> {
  return invoke<number>("reextract_all", { folder: folder ?? null });
}

export function onSettingsChanged(cb: (s: Settings) => void): Promise<UnlistenFn> {
  return listen<Settings>("settings:changed", (e) => cb(e.payload));
}

/**
 * Apply the theme to the document.
 *
 * "auto" removes the attribute so the CSS falls back to the system preference;
 * an explicit choice sets it and wins over the media query.
 */
export function applyTheme(theme: Theme): void {
  const root = document.documentElement;
  if (theme === "auto") root.removeAttribute("data-theme");
  else root.setAttribute("data-theme", theme);
}

/**
 * Apply the accent choice. Empty string clears the attribute so the theme's
 * own accent shows through; anything else is a key into the stylesheet's
 * accent overrides, which carry a dark and a light tint per colour.
 */
export function applyAccent(accent: string): void {
  const root = document.documentElement;
  if (accent) root.setAttribute("data-accent", accent);
  else root.removeAttribute("data-accent");
}

/**
 * Scale the whole interface, not just its text.
 *
 * Set on the root font-size, since every dimension in the stylesheet is in rem —
 * a control that only enlarged type would leave the buttons and spacing behind,
 * which reads as broken rather than as bigger.
 *
 * The topbar degrades with the *effective* width — the window's width at the
 * reference scale — because how much room its contents take scales with the
 * interface while the window does not. At 135% on the same monitor, five
 * labelled tabs are a third again as wide and no fixed pixel breakpoint can
 * decide for every scale.
 */
const TOPBAR_ROOMY = 1048;
const TOPBAR_ICONS = 952;
/**
 * 100% used to be 15px, and nearly everyone turned it up. What was 125% is now
 * the default, so the breakpoints above came down by the same quarter: they are
 * effective widths at the reference scale, and the reference moved.
 */
const REFERENCE_FONT = 18.75;

let topbarResizeInstalled = false;

/**
 * Whether the tabs run under the model chip.
 *
 * Edges, not scroll widths: the left group is sized to its content
 * (`justify-self: start`), so it never scrolls — it just grows past its grid
 * column and under the chip, which is exactly what has to be caught.
 */
function topbarOverflows(): boolean {
  const left = document.querySelector<HTMLElement>(".topbar-left");
  const center = document.querySelector<HTMLElement>(".topbar-center");
  if (!left || !center) return false;
  return left.getBoundingClientRect().right > center.getBoundingClientRect().left - 6;
}

function applyTopbarClasses(): void {
  const root = document.documentElement;
  const scale = parseFloat(root.style.fontSize) / REFERENCE_FONT || 1;
  const effective = window.innerWidth / scale;
  const icons = effective < TOPBAR_ICONS;
  root.classList.toggle("topbar-icons", icons);
  root.classList.toggle("topbar-tight", !icons && effective < TOPBAR_ROOMY);
  // The breakpoints are a first guess; what is on screen decides. They were
  // tuned for five tabs, and a sixth and seventh (and a longer language's
  // labels) ran the row under the model chip — so step down until it fits.
  if (!icons && topbarOverflows()) {
    root.classList.add("topbar-tight");
    if (topbarOverflows()) {
      root.classList.remove("topbar-tight");
      root.classList.add("topbar-icons");
    }
  }
}

/** Re-fit the top bar after its contents change: layout, tabs, language. */
export function fitTopbar(): void {
  requestAnimationFrame(applyTopbarClasses);
}

export function applyUiScale(percent: number): void {
  document.documentElement.style.fontSize = `${(percent / 100) * REFERENCE_FONT}px`;
  applyTopbarClasses();
  if (!topbarResizeInstalled) {
    topbarResizeInstalled = true;
    window.addEventListener("resize", applyTopbarClasses);
  }
}

export interface KeyStatus {
  anthropic: boolean;
  claude_cli: boolean;
  openrouter: boolean;
}

export function keyStatus(): Promise<KeyStatus> {
  return invoke<KeyStatus>("key_status");
}

/**
 * Store an Anthropic key. Validated against the API before it is saved.
 * Without `remember` it lasts until the app quits.
 */
export function setAnthropicKey(key: string, remember = false): Promise<string[]> {
  return invoke<string[]>("set_anthropic_key", { key, remember });
}

export function clearAnthropicKey(): Promise<void> {
  return invoke("clear_anthropic_key");
}

/** Checked against OpenRouter before it is saved, so a typo fails here. */
export function setOpenRouterKey(key: string, remember = false): Promise<string[]> {
  return invoke<string[]>("set_openrouter_key", { key, remember });
}

export function clearOpenRouterKey(): Promise<void> {
  return invoke("clear_openrouter_key");
}

/** What one model-versus-provider check came to. */
export interface ModelTest {
  ok: boolean;
  /** The round trip, in milliseconds. */
  ms: number;
  reply: string;
  error: string | null;
}

/**
 * A tiny real request to the named model, through its own provider.
 *
 * A list says what a server has; only an answer says the model works. This is
 * the check to run when a pick "saves fine" and then sits there.
 */
export function testModel(kind: LocalKind, host: string, model: string): Promise<ModelTest> {
  return invoke<ModelTest>("test_model", { kind, host, model });
}

/** One model from OpenRouter's public listing, with what filters need. */
export interface OpenRouterModel {
  id: string;
  name: string;
  /** Context window, in tokens. */
  context: number;
  /** USD per million prompt tokens. */
  prompt_price: number;
  /** USD per million completion tokens. */
  completion_price: number;
  /** Unix seconds — the order OpenRouter itself ships newest-first in. */
  created: number;
  /** Input kinds the model takes: "text", and "image" where it sees. */
  modalities: string[];
  tools: boolean;
  reasoning: boolean;
  /** Reasoning cannot be switched off: every answer waits on the thinking. */
  reasoning_mandatory?: boolean;
  /** Takes a JSON schema and holds its answer to it. */
  structured?: boolean;
  /** No zero-data-retention endpoint: the provider may keep or train on prompts. */
  keeps_data?: boolean;
}

/**
 * OpenRouter's catalogue, with prices and windows.
 *
 * The plain model list the picker gets from startup() carries ids only, which
 * is enough to pick and useless to choose by. This is the same list with the
 * fields worth filtering by, fetched on its own and remembered briefly.
 */
export function openrouterCatalog(): Promise<OpenRouterModel[]> {
  return invoke<OpenRouterModel[]>("openrouter_catalog");
}

/** One provider serving a model through OpenRouter. Prices per million tokens. */
export interface RouterEndpoint {
  /** What a request names to be sent here — "novita/bf16". */
  tag: string;
  provider: string;
  quantization: string;
  context: number;
  max_output: number | null;
  prompt_price: number;
  completion_price: number;
  /** Share of requests answered over the last 30 minutes, 0–100. */
  uptime: number | null;
  /** OpenRouter's own figures, where it publishes them — mostly it does not. */
  latency_ms: number | null;
  throughput: number | null;
  tools: boolean;
  structured: boolean;
}

/** Every provider OpenRouter can send this model to. */
export function openrouterEndpoints(model: string): Promise<RouterEndpoint[]> {
  return invoke<RouterEndpoint[]>("openrouter_endpoints", { model });
}

/** How one provider did on a short request, timed from here. */
export interface RouteMeasure {
  ok: boolean;
  first_token_ms: number | null;
  tokens_per_s: number | null;
  error: string | null;
}

/** One short real request, sent to that provider and no other. */
export function measureRoute(model: string, tag: string): Promise<RouteMeasure> {
  return invoke<RouteMeasure>("openrouter_measure", { model, tag });
}

/** What the OpenRouter key has spent, in US dollars. */
export interface RouterCredits {
  used: number;
  /** Credit bought, or the key's own limit. Null where neither is set. */
  total: number | null;
  /** What this key spent today, this week and this month (UTC), where OpenRouter says. */
  daily: number | null;
  weekly: number | null;
  monthly: number | null;
  /** The key's own spending limit and what is left of it. Null without one. */
  limit: number | null;
  limit_remaining: number | null;
  /** What the app itself spent per model since it started, from each call's reported cost. */
  by_model: { model: string; usd: number; calls: number }[];
}

/** The account's credit. Null when no OpenRouter key is saved. */
export function openrouterCredits(): Promise<RouterCredits | null> {
  return invoke<RouterCredits | null>("openrouter_credits");
}

/** The model the app runs itself. */
export interface EmbeddedStatus {
  /** Which build we installed, if we installed it. */
  server_build?: string | null;
  /** The engine flavours with a working install, and the one that would run. */
  flavours?: string[];
  flavour?: string | null;
  /** Whether a vendor-neutral GPU build exists for this platform. */
  vulkan_available?: boolean;
  /** Whether a CUDA llama-server can be installed: a prebuilt archive on
   *  Windows, or — on Linux — a build from source when the toolkit is here. */
  cuda_available?: boolean;
  /** Linux with an Nvidia card and no toolkit: one button installs it and builds. */
  cuda_setup_available?: boolean;
  model_ready: boolean;
  server_ready: boolean;
  server_path: string | null;
  running: boolean;
  /** Every GGUF already on disk. */
  downloaded: string[];
  /** Bytes on disk for each of `downloaded`, in the same order. */
  downloaded_bytes?: number[];
  download_gb: number;
  host: string;
}

export function embeddedStatus(): Promise<EmbeddedStatus> {
  return invoke<EmbeddedStatus>("embedded_status");
}

/** Run the installed engine of this flavour from now on. A running server is
 *  stopped, so the next start picks the new one up. */
export function setEngineFlavour(flavour: string): Promise<void> {
  return invoke("set_engine_flavour", { flavour });
}

export function downloadEmbeddedModel(): Promise<void> {
  return invoke("download_embedded_model");
}

/** Start it and wait until it answers. Returns the host it is on. */
export function startEmbedded(file?: string | null): Promise<string> {
  return invoke<string>("start_embedded", { file: file ?? null });
}

export function stopEmbedded(): Promise<void> {
  return invoke("stop_embedded");
}

/**
 * Progress while the bundled model downloads.
 *
 * Its own channel rather than the speech model's — they are different
 * downloads, they can overlap, and crossing them showed neither.
 */
export function onModelDownload(
  cb: (p: { what: string; received: number; total: number }) => void,
): Promise<UnlistenFn> {
  return listen<{ what: string; received: number; total: number }>("model:download", (e) =>
    cb(e.payload),
  );
}

export interface RemoteModel {
  id: string;
  downloads: number;
  likes: number;
  /** ISO time of the repository's last change. */
  last_modified?: string | null;
  /** Parameter count, as the GGUF header gives it. */
  params?: number | null;
  /** Longest context the weights were trained for. */
  context?: number | null;
  architecture?: string | null;
}

/** How Hugging Face orders a search. */
export type ModelSort = "downloads" | "trending" | "likes" | "updated";

export interface RemoteFile {
  path: string;
  size: number;
}

/** Search Hugging Face for GGUF models. Live, so it never goes stale. */
export function searchModels(query: string, sort: ModelSort = "downloads"): Promise<RemoteModel[]> {
  return invoke<RemoteModel[]>("search_models", { query, sort });
}

export function modelFiles(repo: string): Promise<RemoteFile[]> {
  return invoke<RemoteFile[]>("model_files", { repo });
}

export function downloadModelFile(repo: string, file: string, size: number): Promise<void> {
  return invoke("download_model_file", { repo, file, size });
}


/** Fetch a llama-server, so a model can run without one installed. */
export function installLlamaServer(flavour: "cpu" | "vulkan" | string = "cpu"): Promise<void> {
  return invoke("install_llama_server", { flavour });
}

/** Install the CUDA toolkit with the system package manager, then build CUDA llama.cpp. */
export function setupCuda(): Promise<void> {
  return invoke("setup_cuda");
}

export function onServerDownload(
  handler: (p: { what: string; received: number; total: number }) => void,
): Promise<UnlistenFn> {
  return listen<{ what: string; received: number; total: number }>("server:download", (e) =>
    handler(e.payload),
  );
}

export function voiceStatus(): Promise<{ installed: boolean; download_mb: number }> {
  return invoke("voice_status");
}

/** One downloadable voice, as the voices list offers it. */
export interface VoiceEntry {
  id: string;
  name: string;
  installed: boolean;
  download_mb: number;
}

/** Every voice that can be downloaded, each saying whether it is here yet. */
export function voiceList(): Promise<VoiceEntry[]> {
  return invoke<VoiceEntry[]>("voice_list");
}

export function installVoice(voiceId: string): Promise<void> {
  return invoke("install_voice", { voiceId });
}

export function onVoiceDownload(
  handler: (p: { what: string; received: number; total: number }) => void,
): Promise<UnlistenFn> {
  return listen<{ what: string; received: number; total: number }>("voice:download", (e) =>
    handler(e.payload),
  );
}

/** Read a reply out in the downloaded voice. */
export function speakNeural(text: string): Promise<void> {
  return invoke("speak", { text });
}

/** Load the downloaded voice before it is needed. */
export function warmVoice(): Promise<void> {
  return invoke("warm_voice");
}


/** What the embedded model is doing right now, from llama-server's own /slots. */
export interface RuntimeStatus {
  phase: "idle" | "reading" | "writing" | "";
  prompt_done: number;
  prompt_total: number;
  prompt_cached: number;
  /** Tokens written so far in this request. */
  decoded: number;
  context: number;
  reachable: boolean;
}

export function runtimeStatus(): Promise<RuntimeStatus> {
  return invoke<RuntimeStatus>("runtime_status");
}


/** Put the model's own settings back where they started. */
export function resetRuntime(): Promise<Settings> {
  return invoke<Settings>("reset_runtime");
}
