import { fileTalksForDigest } from "./lib/talks";
import { useRememberedText } from "./lib/remembered";
import { markRead } from "./lib/recent";
import { Fragment, memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import {
  IconThink,
  IconMap,
  IconIdeas,
  IconDefinitions,
  IconAsk,
  IconPulse,
  IconDollar,
  IconChats,
  IconList,
  IconBook,
  IconModels,
  IconBrain,
  IconSettings,
  IconReturn,
  IconMinimize,
  IconMaximize,
  IconClose,
  IconLoading,
  IconSpeaker,
  IconWarning,
  IconStop,
  IconRemake,
  IconBranch,
  IconCall,
  IconChevron,
  IconArchive,
  IconReview,
  IconTrash,
  IconDownload,
  IconUpload,
  IconComputer,
  IconCloud,
  IconPlug,
} from "./components/Icons";
import DropImport from "./components/DropImport";
import ConvTag, { isShort } from "./components/ConvTag";
import { importConversation, isImportConversation, isNoModelConversation } from "./lib/import";
import { pickAndExport, pickAndImport } from "./lib/intake";
import ForkMap from "./components/ForkMap";
import {
  collectForks,
  graftForks,
  liveForks,
  pathMessages,
  setForks,
  switchVariant,
  type Variant,
} from "./lib/forks";
import Notice from "./components/Notice";
import { CONTENT_REFUSED, enableReasoningFor, notify, REASONING_TURNED_ON, warn } from "./lib/notice";
import { ConversationFile, IdeaFile } from "./components/Deep";
import { t as tr, useLang } from "./lib/i18n";
import { useUndoable } from "./lib/undo";
import { stopGeneration } from "./lib/compose";
import {
  clearMaking,
  getMaking,
  onMaking,
  requestOpenMakeOutput,
  type Making,
} from "./lib/making";
import Confirm from "./components/Confirm";
import CrashNotice from "./components/CrashNotice";
const Definitions = lazyPanel(() => import("./components/Definitions"));
import QuickTune, { nextChatNumber } from "./components/QuickTune";
import Sheet from "./components/Sheet";
const Call = lazyPanel(() => import("./components/Call"));
const Queue = lazyPanel(() => import("./components/Queue"));
const Archive = lazyPanel(() => import("./components/Archive"));
const Review = lazyPanel(() => import("./components/Review"));
const Trash = lazyPanel(() => import("./components/Trash"));
import Vitals from "./components/Vitals";
import FolderMark from "./components/FolderMark";
import ContextMenu from "./components/ContextMenu";
import Tooltip from "./components/Tooltip";
// Shown only on demand (a dialog, a one-time tour), so kept out of the first bundle.
const FolderPicker = lazyPanel(() => import("./components/FolderPicker"));
const FolderMismatch = lazyPanel(() => import("./components/FolderMismatch"));
import Graph from "./components/Graph";
import ConversationsRail from "./components/ConversationsRail";
const MoveTo = lazyPanel(() => import("./components/MoveTo"));
import { sessionMenuItems } from "./components/SessionMenu";
const Make = lazyPanel(() => import("./components/Make"));
import Ask from "./components/Ask";
import Ideas from "./components/Ideas";
import Models, { MODEL_PICKED, picksPending, sideOf } from "./components/Models";
const WireLog = lazyPanel(() => import("./components/WireLog"));
import Credits, { dollars } from "./components/Credits";
const ClassicTour = lazyPanel(() => import("./components/ClassicTour"));
import FirstRun, { firstRunPending, type Source as ModelSource } from "./components/FirstRun";
import Helper from "./components/Helper";
import { chatSuggest, onHelperUi, type HelperUi } from "./lib/helper";
import Boundary from "./components/Boundary";
const SettingsPanel = lazyPanel(() => import("./components/Settings"));
import {
  applyAccent,
  applyTheme,
  applyUiScale,
  fitTopbar,
  getSettings,
  installVoice,
  onVoiceDownload,
  saveSettings,
  voiceStatus,
} from "./lib/settings";
import Markdown from "./components/Markdown";
import { LOADING_STALL_MS, QUIET_MS, STALL_MS, thinkingMessage } from "./lib/waiting";
import {
  extractionProgress,
  extractNow,
  pace,
  extractionTrouble,
  keepProgress,
  onExtractionProgress,
  onIdeasChanged,
  type ExtractionProgress,
  type LastExtraction,
} from "./lib/ideas";
import { listReview, onReviewChanged } from "./lib/review";
import Mic from "./components/Mic";
import {
  currentFolder,
  folderColor,
  foreignRecallFolders,
  listFolders,
  setCurrentFolder,
  ROOT_FOLDER,
  type ForeignReference,
} from "./lib/folders";
import {
  onSpeakingChange,
  parseReply,
  speak,
  speakNext,
  stopSpeaking,
  isEcho,
  downloadedVoiceReady,
  takeSentences,
  visibleReply,
  askedToOpen,
  dropOpeningLine,
} from "./lib/voice";
import { autoName, longDate, modelName, timeOnly } from "./lib/format";
import { labelColor } from "./lib/labels";
import { activeModels, openrouterCredits, runtimeStatus, type Layout, type RouterCredits } from "./lib/settings";
import { sessionTurns } from "./lib/sessions";
import { startDictation, stopDictation } from "./lib/dictation";
import { OPEN_CONVERSATION_EVENT } from "./components/RecallHighlight";
import { useStable, whenIdle } from "./lib/stable";
import { lazyPanel } from "./lib/lazy";
import {
  continueSession,
  deleteTurn,
  categoryKinds,
  listSessions,
  markSessionOpened,
  renameSession,
  type SessionSummary,
  endSession,
  onArchived,
  onSessionAnnotation,
  rewindConversation,
  answerTurn,
  sendMessage,
  saveDraft,
  loadDraft,
  recoveredSession,
  startupCrash,
  timingLine,
  startup,
  wantsReasoning,
  REASONING_REFUSED,
  type Selected,
  type Turn,
} from "./lib/chat";
import {
  categoryOf,
  onCategoriesChanged,
  onOpenCategoryManager,
  pruneCategories,
  syncCatalog,
} from "./lib/categories";

/**
 * Where you can be.
 *
 * There is no separate Conversations tab. A conversation and the ideas taken
 * from it are the same thing seen from two ends, and keeping them apart meant
 * the same list twice — once with the ideas hidden and once with the
 * conversations reduced to headings.
 */
type Tab = "chat" | "map" | "ideas" | "definitions" | "ask" | "make" | "settings";
const TABS: Tab[] = ["chat", "map", "ideas", "definitions", "ask", "make", "settings"];

/** What each place is called, in the app's own language. */
function tabName(tab: Tab): string {
  return tr(`tab_${tab}` as const);
}

/** One icon per tab, so a place can be told apart at a glance rather than by
 *  reading its label — the label stays too, since an icon alone is ambiguous
 *  until it's memorised. */
const TAB_ICONS: Record<Tab, React.ComponentType<React.SVGProps<SVGSVGElement>>> = {
  chat: IconThink,
  map: IconMap,
  ideas: IconIdeas,
  definitions: IconDefinitions,
  ask: IconAsk,
  make: IconBook,
  settings: IconSettings,
};

/**
 * Settings only.
 *
 * Models had a tab of its own until the model became a chip on the
 * conversation — two doors to one room, one of them next to the window
 * controls where nothing else about the conversation lives.
 */
const SETUP: Tab[] = ["settings"];

/** Where the draft is also kept in the browser, written on every keystroke. */
/** What a read ends with when Stop was pressed; `STOPPED_READ` in commands.rs. */
const STOPPED_READ = "stopped before it finished";

/** How a read that ended badly reads on the status bar. A read someone stopped
 *  is not a failure, so it does not get told off as one. */
function troubleLine(t: { session: number; error: string }): string {
  return t.error === STOPPED_READ
    ? `Read of conversation ${t.session} stopped before it finished`
    : `Read of conversation ${t.session} failed: ${t.error}`;
}

const DRAFT_KEY = "aigraph-draft";
const QUEUED_KEY = "aigraph-queued";

/** Tokens, briefly: 12.4k rather than 12,431. */
function tokens(n: number): string {
  return n >= 1000 ? `${(n / 1000).toFixed(1)}k` : String(n);
}

/**
 * What the last read cost, in the terms the provider gave. A price only where
 * one was reported (OpenRouter); otherwise the tokens it read and wrote, which
 * is what a price would have been made of.
 */
function readCost(last: LastExtraction): string | null {
  const c = last.cost;
  const inTok = c.usage_in || c.read_tokens;
  const outTok = c.usage_out || c.wrote_tokens;
  const size = inTok || outTok ? `${tokens(inTok)} in / ${tokens(outTok)} out` : "";
  if (c.cost_usd != null) {
    const usd = c.cost_usd < 0.01 ? c.cost_usd.toFixed(4) : c.cost_usd.toFixed(2);
    return size ? `$${usd} · ${size}` : `$${usd}`;
  }
  return size ? `${size} tokens` : null;
}

/** What each extraction phase is actually doing, in words. */
const PHASE_WORD: Record<string, string> = {
  asking: "Reading it",
  verifying: "Checking quotes",
  retrying: "Asking again",
  saving: "Saving",
};

type Deep =
  | { kind: "idea"; id: number }
  /** `flash` is set when this was reached by clicking an idea's quote: the
   *  transcript goes to those words and pulses them, rather than opening at
   *  the top and leaving them to be found. */
  | { kind: "conversation"; id: number; flash?: number; quote?: string }
  | null;

/**
 * Where you are lives in the URL hash — a tab, or an open file.
 *
 * Reloading, or closing and reopening, puts you back where you were rather than
 * always on Think. It also means a specific idea has an address you can come
 * back to, which matters once there are more of them than you can scan.
 */
function tabFromHash(): Tab {
  const raw = window.location.hash.replace(/^#\/?/, "").split("/")[0];
  if (raw === "idea") return "ideas";
  // Conversations folded into Think — old links land there.
  if (raw === "conversation" || raw === "said") return "chat";
  // The book moved into Make.
  if (raw === "book") return "make";
  return (TABS as string[]).includes(raw) ? (raw as Tab) : "chat";
}

function deepFromHash(): Deep {
  const parts = window.location.hash.replace(/^#\/?/, "").split("/");
  if (parts.length !== 2) return null;
  const id = Number(parts[1]);
  if (!Number.isFinite(id)) return null;
  if (parts[0] === "idea") return { kind: "idea", id };
  if (parts[0] === "conversation") return { kind: "conversation", id };
  return null;
}

/** Minimise, maximise, close. The window has no frame of its own. */
type PanelKind =
  | "chat"
  | "make"
  | "conversations"
  | "map"
  | "ideas"
  | "definitions"
  | "ask"
  | "archive"
  | "trash";
type Sides = { left: PanelKind; right: PanelKind };

/** The places advanced mode can show, in toolbar order. */
const PLACES: PanelKind[] = ["chat", "make", "conversations", "map", "ideas", "definitions", "ask"];
/** Also placeable, but kept in their own pair in the bar. */
const BINS: PanelKind[] = ["archive", "trash"];
// Classic's ribbon puts Make just above Ask.
const RIBBON_PLACES: PanelKind[] = [...PLACES.filter((k) => k !== "make" && k !== "ask"), "make", "ask"];
const PLACE_NAMES: Record<PanelKind, string> = {
  chat: "Chat",
  make: "Make",
  conversations: "Conversations",
  map: "Map",
  ideas: "Ideas",
  definitions: "Definitions",
  ask: "Ask",
  archive: "Archived",
  trash: "Trash bin",
};
const PLACE_ICONS: Record<PanelKind, typeof IconMap> = {
  chat: IconChats,
  make: IconBook,
  conversations: IconList,
  map: IconMap,
  ideas: IconIdeas,
  definitions: IconDefinitions,
  ask: IconAsk,
  archive: IconArchive,
  trash: IconTrash,
};
const SIDES_KEY = "aigraph.advanced-sides";

/** The status bar's switch steps through the layouts in this order. */
const NEXT_LAYOUT: Record<Layout, Layout> = { simple: "advanced", advanced: "classic", classic: "simple" };
const LAYOUT_NAMES: Record<Layout, string> = { simple: "Simple", advanced: "Tryptich", classic: "Classic" };

function loadSides(): Sides {
  try {
    const v = JSON.parse(localStorage.getItem(SIDES_KEY) ?? "null");
    const all = [...PLACES, ...BINS];
    // Chat can be docked within a session, but is not restored across a
    // reload: a docked chat implies a non-null centre, which is not
    // remembered, and reloading would otherwise draw the conversation twice.
    if (
      v &&
      all.includes(v.left) &&
      all.includes(v.right) &&
      v.left !== v.right &&
      v.left !== "chat" &&
      v.right !== "chat"
    )
      return v;
  } catch {
    // Fall through to the default.
  }
  return { left: "make", right: "conversations" };
}

function WindowControls() {
  return (
    <div className="window-controls">
      <button className="window-btn" data-tip="Minimize" onClick={() => void getCurrentWindow().minimize()}>
        <IconMinimize />
      </button>
      <button
        className="window-btn"
        data-tip="Maximize"
        onClick={() => void getCurrentWindow().toggleMaximize()}
      >
        <IconMaximize />
      </button>
      <button
        className="window-btn close"
        data-tip="Close"
        onClick={() => void getCurrentWindow().close()}
      >
        <IconClose />
      </button>
    </div>
  );
}

/**
 * Call mode, framed as a call rather than a switch: a handset beside what it
 * does. It sits quietly in the middle of the conversation — someone who did
 * not come for it should not have to step over it, and someone who did can
 * find it without hunting the composer bar. Pressing it opens the microphone
 * and reads replies aloud for as long as the call lasts.
 */
function CallToggle({ on, onToggle }: { on: boolean; onToggle: (next: boolean) => void }) {
  return (
    <button
      type="button"
      className={on ? "learn-switch call-switch on" : "learn-switch call-switch"}
      role="switch"
      aria-checked={on}
      data-tip={on ? tr("call_button_on") : tr("call_button_off")}
      onClick={() => onToggle(!on)}
    >
      <span className="learn-switch-icon" aria-hidden="true">
        <IconCall />
      </span>
      <span className="learn-switch-copy">
        <span className="learn-switch-label">Call mode</span>
        <span className="learn-switch-hint">Like a call with your ideas — short answers, read aloud</span>
      </span>
    </button>
  );
}

export default function App() {
  // Re-renders whenever the app's own language changes, so the tab names and
  // tooltips built with `tr()` above pick up the new one immediately rather
  // than waiting for some unrelated state change to trigger a render.
  useLang();
  const [turns, setTurns] = useState<Turn[]>([]);
  const [draft, setDraft] = useRememberedText("draft.chat");
  const undoDraft = useUndoable(draft, setDraft);
  const [streaming, setStreaming] = useState(false);
  /** The turn a missing reply is being written for, in the middle of the chat. */
  const [answering, setAnswering] = useState<number | null>(null);
  const [thinking, setThinking] = useState(false);
  // Reasoning models can think for a long time before emitting a single word of
  // reply. Counting the scratchpad gives the UI something honest to show, so a
  // slow model reads as working rather than frozen.
  const [thoughtChars, setThoughtChars] = useState(0);
  /** Something came back from the model in the last few seconds. The waiting
   *  words only show then — over a request nothing has answered yet, or one
   *  that has gone quiet, a rotating phrase reads as progress that isn't. */
  const [receiving, setReceiving] = useState(false);
  const [provider, setProvider] = useState<Selected | null>(null);
  /** No model, and the MCP tab was chosen: an agent is expected to become it. */
  const [waitingMcp, setWaitingMcp] = useState(false);  /** The first look for a model has finished, found one or not. */
  const [modelChecked, setModelChecked] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // The message that just failed, so an error that can be fixed on the spot
  // can also send it again.
  const failedRef = useRef<string | null>(null);
  const [view, setView] = useState<Tab>(tabFromHash());
  const [ending, setEnding] = useState(false);
  // Which file is open, if any. Deep dives sit above whatever tab you were on,
  // so going back returns you where you were rather than to a default.
  const [deep, setDeep] = useState<Deep>(deepFromHash());
  // Rotates the waiting message. Slow on purpose — faster reads as jittery.
  const [waitTick, setWaitTick] = useState(0);
  const [digesting, setDigesting] = useState<ExtractionProgress | null>(null);
  const [digestBusy, setDigestBusy] = useState(false);
  const [showQueue, setShowQueue] = useState(false);
  const [showArchive, setShowArchive] = useState(false);
  const [showTrash, setShowTrash] = useState(false);
  /** The Review sheet, and how many pairs are waiting — the badge's number. */
  const [showReview, setShowReview] = useState(false);
  const [reviewCount, setReviewCount] = useState(0);
  /** What the Make tab is making, so its progress follows you around the app. */
  const [making, setMaking] = useState<Making | null>(getMaking());
  const [showModels, setShowModels] = useState(false);
  /** Which side of the picker to open on, when the first run chose one. */
  const [modelsSource, setModelsSource] = useState<ModelSource | undefined>(undefined);
  /** The two opening questions — see `FirstRun`. Asked once, and only when
   *  there is nothing to talk to yet, so an existing setup is left alone. */
  const [firstRun, setFirstRun] = useState(false);
  // A pending delete or rewind, waiting on confirmation — losing a message is
  // not something a stray click should be able to do.
  const [turnAction, setTurnAction] = useState<{ index: number; kind: "delete" | "rewind" } | null>(
    null,
  );
  const [turnMenu, setTurnMenu] = useState<{
    x: number;
    y: number;
    /** The message's top edge, to flip the menu above it near the bottom. */
    above?: number;
    index: number;
    text: string;
    /** Mid-answer, or not sent yet: copying is the only thing that makes sense. */
    copyOnly: boolean;
    /** Text highlighted inside the message when it was right-clicked. */
    selected?: string;
  } | null>(null);
  // Where this stretch of thinking gets filed. The backend is the source of
  // truth, since an idle timeout can archive without the UI involved.
  const [folderId, setFolderId] = useState<number>(ROOT_FOLDER);
  const [folderName, setFolderName] = useState("Root");
  const [pickingFolder, setPickingFolder] = useState(false);
  /** Filing was asked for, but the conversation points back at ideas in a
   *  folder other than the one it would go into. Holds what to do once the
   *  person has chosen: file where it was going, or switch first. */
  const [fileWarning, setFileWarning] = useState<{
    folders: ForeignReference[];
    then: "done" | "new";
  } | null>(null);
  /** The chat's folder button this picker is attached to, when it should open
   *  upward from there instead of as a window over everything. */
  const [folderAnchor, setFolderAnchor] = useState<{ x: number; y: number; w: number } | null>(null);
  /** Open the folder picker raised from a chat folder button, instead of as a
   *  window over everything. */
  const openFolderPicker = useCallback((e: React.MouseEvent<HTMLButtonElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    setFolderAnchor({ x: r.left, y: r.top, w: r.width });
    setPickingFolder(true);
  }, []);
  /**
   * Whether replies are read out because the setting says so.
   *
   * Off unless someone asked for it. A call turns speech on for as long as the
   * call lasts — there is nothing to read in a call — and hanging up leaves
   * this exactly where it was, rather than a preference silently changed by a
   * button that was about something else.
   */
  const [voiceSetting, setVoiceSetting] = useState(false);
  /** A guess at the next thing to say, offered in the box as Tab-to-accept. */
  const [suggestion, setSuggestion] = useState("");
  /** Thinking before answering, and whether the app turned it on itself. */
  const [reasoningOn, setReasoningOn] = useState(false);
  const [reasoningAuto, setReasoningAuto] = useState(false);
  /** Which voice reads replies, chosen in Settings. */
  const [voiceKind, setVoiceKind] = useState<"system" | "neural">("system");
  /** Whether the microphone is hearing anything, for the waveform. */
  const [hearing, setHearing] = useState(false);
  /** Words dictated since the last silence, waiting to be sent. */
  const heardRef = useRef("");
  const quietRef = useRef<number | undefined>(undefined);
  /** What has been transcribed and not yet sent, on screen. */
  const [heardText, setHeardText] = useState("");
  /** Seconds left before it sends, or null when nothing is pending. */
  const [sendingIn, setSendingIn] = useState<number | null>(null);
  /** Held open because the pause was a thinking pause, not a finished one. */
  const [held, setHeld] = useState(false);
  /** How far the model has got reading the prompt, when it can say. */
  const [readProgress, setReadProgress] = useState<number | null>(null);
  /** Whether a reply is being read out right now. */
  const [talking, setTalking] = useState(false);
  /** Reply text that has arrived but has not yet completed a sentence. */
  const pendingSpeech = useRef("");
  /** The reply exactly as it came back, markers and all. The turn on screen
   *  holds the cleaned version, so this is what the next chunk is appended
   *  to — cleaning what has already been cleaned would eat a sentence that
   *  legitimately opens with a bracket. */
  const rawReply = useRef("");
  /**
   * Whether a reply is being generated, readable from a timer.
   *
   * The countdown fires from a `setTimeout` closed over an old render, where
   * `streaming` is whatever it was when the timer was set — so a phrase spoken
   * while the model was still answering saw `streaming: false`, sent anyway,
   * and produced a second answer on top of the first.
   */
  const streamingRef = useRef(false);
  /** Something was said while the model was answering, and is still waiting. */
  const queuedRef = useRef(false);
  /**
   * The exchange currently in flight or being read aloud, so a barge-in can
   * find its way back to before it happened. Set when it is sent, cleared
   * once it is either kept or unwound.
   */
  const activeExchangeRef = useRef<{ index: number; text: string } | null>(null);
  /** Talking over the model mid-answer: stop reading, drop what it was
   *  saying, and fold the continuation into the message that triggered it
   *  rather than sending it as a second, separate one. */
  const interruptedRef = useRef(false);
  /** Bumped per exchange, and on giving up on one — a request let go of can
   *  still settle later, and must not touch the chat when it does. */
  const exchangeRef = useRef(0);
  /**
   * An answer being asked for again, or a message being said differently
   * (`user`): where it goes, the variants that turn already had, and the turns
   * to put back if the new one never arrives.
   */
  const remakeRef = useRef<{ at: number; variants: Variant[]; before: Turn[]; user?: boolean } | null>(
    null,
  );
  /**
   * A fork waiting for its first message: the chat is cut back to turn `at`,
   * and what followed is already filed as a fork. The next thing sent starts
   * the new branch; Cancel puts the old one back. See `forkHere`.
   */
  const [forking, setForking] = useState<{ at: number } | null>(null);
  /** The forks last sent to the backend, so an unchanged tree is not re-sent. */
  const sentForksRef = useRef("[]");
  /** When anything last came back from the model. */
  const lastChunkRef = useRef(0);
  /** Whether this exchange has had anything back yet. A local model reading a
   *  long context sends nothing for minutes and is not stalled — only silence
   *  after it started answering is. */
  const firstChunkRef = useRef(false);
  /** In a call right now. Never restored from settings — see the note where
   *  the rest of them are read. */
  const [callMode, setCallMode] = useState(false);
  const voiceOn = voiceSetting || callMode;
  // Read live inside the streaming loop. Stopping the automatic reading from
  // the sound button turns the setting off, and that has to take effect on the
  // next chunk — a captured `voiceOn` would keep the loop reading out sentences
  // the moment after the stop.
  const voiceOnRef = useRef(voiceOn);
  voiceOnRef.current = voiceOn;
  /** The downloaded voice is on disk. Checked when a call starts. */
  const [neuralReady, setNeuralReady] = useState(false);
  /**
   * Which voice reads replies. A call uses the downloaded one whenever it is
   * there, whatever the read-aloud setting says: with read-aloud off the
   * setting never chose a voice, and the machine's own voice is the one that
   * can turn out silent under WebKitGTK.
   */
  const neuralVoice = voiceKind === "neural" || (callMode && neuralReady);
  const [micTimeout, setMicTimeout] = useState(0);
  /** First open, with no model yet: the welcome that asks for one. */
  /** Which tab the model picker opens on, when the welcome chose one. */
  /** Which workspace panel is filling the pane, if any. */
  const [expanded, setExpanded] = useState<"left" | "right" | "center" | null>(null);
  /** Whatever is not in a side panel opens as a popup over the workspace. */
  const [popup, setPopup] = useState<PanelKind | null>(null);
  /** Advanced mode: a place shown where the chat is, rather than in a window
   *  over everything. Null is the chat itself. */
  const [centerPlace, setCenterPlace] = useState<PanelKind | null>(null);
  /** What each advanced side panel holds; a toolbar button dropped on one replaces it. */
  const [sides, setSides] = useState<Sides>(loadSides);
  /** A toolbar button being dragged toward a panel, and the panel under it. */
  const [panelDrag, setPanelDrag] = useState<{
    kind: PanelKind;
    x: number;
    y: number;
    over: "left" | "right" | "center" | null;
  } | null>(null);
  const dragStart = useRef<{ kind: PanelKind; x: number; y: number; moved: boolean } | null>(null);
  /** The window as it was before the last swap, so swapping it back is one
   *  click. The next swap or a dock replaces it. */
  const swapBackSlice = useRef<{ sides: Sides; center: PanelKind | null } | null>(null);
  /** The debug log: what the model is sending back, live. */
  const [showWire, setShowWire] = useState(false);
  /** The last read that failed, said on the status bar rather than in the
   *  Ideas tab, where it outlived the moment it belonged to. */
  const [readTrouble, setReadTrouble] = useState<{ session: number; error: string } | null>(null);
  /** The debug button pulses while a failure is unread, so a read that died
   *  in the background is noticed from wherever you are. */
  const [wireFlash, setWireFlash] = useState(false);
  /** Opening the log is the acknowledgement: the pulse and the line go. */
  const openWire = useCallback(() => {
    setShowWire(true);
    setWireFlash(false);
    setReadTrouble(null);
  }, []);
  /** The OpenRouter credit, read ahead so the dollar button opens at once. */
  const [credits, setCredits] = useState<RouterCredits | null>(null);
  const [showCredits, setShowCredits] = useState(false);
  const creditsRead = useRef(0);
  const readCredits = useCallback(() => {
    creditsRead.current = Date.now();
    void openrouterCredits().then(setCredits).catch(() => {});
  }, []);
  // On arrival and every few minutes; hovering refreshes a figure over a minute old.
  useEffect(() => {
    if (provider?.kind !== "openrouter") return;
    readCredits();
    // Not while the window is hidden: nobody sees the figure, and hovering
    // refreshes a stale one anyway.
    const every = window.setInterval(() => {
      if (!document.hidden) readCredits();
    }, 5 * 60 * 1000);
    return () => window.clearInterval(every);
  }, [provider?.kind, readCredits]);
  /** Whether the conversations rail sits beside the stream (simple layout). */
  const [railOpen, setRailOpen] = useState(true);
  /** Bumped whenever a conversation is filed, so the rail reads the list again. */
  const [railVersion, setRailVersion] = useState(0);
  /** Simple visits one place at a time; advanced puts them all on screen. */
  const [layout, setLayout] = useState<Layout>("classic");
  // Classic's palette keys off the root, where the themes' does.
  useEffect(() => {
    document.documentElement.setAttribute("data-layout", layout);
  }, [layout]);
  /** Advanced layout flipped: conversations left, Make right. */
  const [advancedSwap, setAdvancedSwap] = useState(false);
  // The no-model screen can drop into the Models tab rather than being a dead
  // end — someone with an API key or the claude CLI had no way through it.
  /** Seconds of quiet before a call sends. Mirrored from settings so the
   *  timer does not have to read them on every phrase. */
  const [callSilence, setCallSilence] = useState(5);

  const endRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const [showTiming, setShowTiming] = useState(false);
  /** Which new chat this is, for the every-second-chat question under Call mode. */
  const [chatNo, setChatNo] = useState(nextChatNumber);
  /** A conversation the last run left unfiled, filed at this launch. */
  const [recoveredId, setRecoveredId] = useState<number | null>(null);
  /** Where conversations are kept, when the last run closed unexpectedly. */
  const [crashNotice, setCrashNotice] = useState<string | null>(null);
  /** A conversation clicked in the rail that is still being opened. */
  const [opening, setOpening] = useState<number | null>(null);
  // One switch at a time: overlapping ones raced in the backend and left the
  // chat empty or stuck.
  const openingRef = useRef(false);
  /** The conversation picked back up, so the chat can say which one this is.
   *  Null for a fresh chat, which has no title or category yet. */
  const [resumed, setResumed] = useState<SessionSummary | null>(null);
  /** The working name and category of a fresh, not-yet-filed conversation, told
   *  by the model as it is being had. Cleared when one is picked up. */
  const [annotation, setAnnotation] = useState<{ title?: string; category?: string } | null>(null);
  /** The picked-up conversation's category as the rail shows it — the cache the
   *  picker writes, so a pick made after opening shows here too. The store's
   *  copy on `resumed` is only a snapshot from when it was opened. */
  const [resumedCat, setResumedCat] = useState("");
  useEffect(() => {
    const read = () => setResumedCat(resumed ? categoryOf(resumed.id) || resumed.category : "");
    read();
    return onCategoriesChanged(read);
  }, [resumed]);
  /** The head was right-clicked, and where. */
  const [headMenu, setHeadMenu] = useState<{ x: number; y: number; above?: number } | null>(null);
  /** Renaming it from the head, in place. */
  const [headRename, setHeadRename] = useState<string | null>(null);
  /** The resumed conversation being filed somewhere else. */
  const [headMoving, setHeadMoving] = useState<number | null>(null);
  /** Which message "Read aloud" was last pressed on, for its stop button. */
  const [readingTurn, setReadingTurn] = useState<number | null>(null);
  /** Pressed, and the voice is still loading — it spins until speech starts. */
  const [readLoading, setReadLoading] = useState(false);
  /** A message "Read aloud" found no voice for, offering the download. */
  const [voicePrompt, setVoicePrompt] = useState<{ turn: number; mb: number } | null>(null);
  /** How far the voice download has got, while it runs. */
  const [voiceFetch, setVoiceFetch] = useState<number | null>(null);

  const readTurn = (i: number, text: string) => {
    setVoicePrompt(null);
    setReadingTurn(i);
    setReadLoading(true);
    void speak(text, voiceKind === "neural").then(async (result) => {
      setReadLoading(false);
      if (result !== "no-voice") return;
      const s = await voiceStatus().catch(() => null);
      if (s && !s.installed) setVoicePrompt({ turn: i, mb: s.download_mb });
    });
  };

  /**
   * Stop the automatic reading from the sound button on the reply it is reading.
   *
   * Automatic reading is the voice setting in Settings, so this is that same
   * switch: it silences what is being said and turns the setting off, so the
   * next chunk does not start it again. One click from the thing being read,
   * rather than three while it talks over you.
   */
  function stopAutoRead() {
    stopSpeaking();
    // Immediately, so the very next streamed sentence is not spoken even
    // before the re-render that carries the setting change lands.
    voiceOnRef.current = false;
    setVoiceSetting(false);
    void patchSetting({ voice: "off" });
  }

  const downloadVoice = (i: number, text: string) => {
    setVoiceFetch(0);
    let unlisten: (() => void) | undefined;
    void onVoiceDownload((p) =>
      setVoiceFetch(Math.round((p.received / (p.total || 1)) * 100)),
    ).then((u) => (unlisten = u));
    void getSettings()
      .then((s) => installVoice(s.voice_id))
      .then(() => {
        setVoicePrompt(null);
        readTurn(i, text);
      })
      .catch(() => {})
      .finally(() => {
        unlisten?.();
        setVoiceFetch(null);
      });
  };

  // Messages written with no model to answer them. Kept in local storage so
  // a restart before a model turns up does not lose them.
  const queuedLoaded = useRef(false);
  useEffect(() => {
    try {
      const saved = JSON.parse(localStorage.getItem(QUEUED_KEY) ?? "[]");
      if (Array.isArray(saved) && saved.length > 0) {
        // Only into a window that has none on screen. This runs again on a
        // remount, and appending each time doubled the queue — then saved
        // the doubled one, to be doubled again.
        setTurns((t) =>
          t.some((x) => x.queued)
            ? t
            : [
                ...t,
                ...saved
                  .filter((s): s is string => typeof s === "string" && !!s.trim())
                  .map((content) => ({ role: "user" as const, content, queued: true })),
              ],
        );
      }
    } catch {
      // Unreadable or unavailable storage: nothing to bring back.
    }
    queuedLoaded.current = true;
  }, []);
  const queuedTexts = useMemo(() => turns.filter((t) => t.queued).map((t) => t.content), [turns]);
  const queuedJson = useMemo(() => JSON.stringify(queuedTexts), [queuedTexts]);
  // The last queued row shows the "waiting for a model" note. Found once
  // rather than by rebuilding and scanning an array per queued row.
  const lastQueued = useMemo(() => {
    for (let i = turns.length - 1; i >= 0; i--) if (turns[i].queued) return i;
    return -1;
  }, [turns]);
  useEffect(() => {
    if (!queuedLoaded.current) return;
    try {
      if (queuedTexts.length) localStorage.setItem(QUEUED_KEY, queuedJson);
      else localStorage.removeItem(QUEUED_KEY);
    } catch {
      // Storage can be unavailable; they are still on screen.
    }
  }, [queuedJson]);

  // A model is here now: send what was written while there wasn't one. All of
  // it goes as one message, so it gets one answer rather than a reply to each
  // half-thought in turn.
  useEffect(() => {
    if (!provider || streaming || queuedTexts.length === 0) return;
    const from = turns.findIndex((t) => t.queued);
    void sendText(queuedTexts.join("\n\n"), false, from);
  }, [provider, streaming, queuedJson]);

  // What is typed and not yet sent is kept as it is typed: in the browser's
  // storage on every keystroke, and on disk a moment after typing stops. A
  // crash, a kill or a power cut then costs nothing that was written down.
  const draftLoaded = useRef(false);
  useEffect(() => {
    void Promise.all([
      loadDraft().catch(() => ""),
      recoveredSession().catch(() => null),
    ]).then(([saved, recovered]) => {
      let local = "";
      try {
        local = localStorage.getItem(DRAFT_KEY) ?? "";
      } catch {
        // Storage can be unavailable; the disk copy is the one that matters.
      }
      const text = saved || local;
      if (text) setDraft((d) => d || text);
      if (recovered !== null) setRecoveredId(recovered);
      draftLoaded.current = true;
    });
  }, []);

  // A crash on the last run is said in the window, not by the operating
  // system. Read once here; the setting can ask to stay quiet about it.
  useEffect(() => {
    void Promise.all([
      startupCrash().catch(() => null),
      getSettings().catch(() => null),
    ]).then(([crash, s]) => {
      if (crash && s?.show_crash_notice !== false) setCrashNotice(crash.folder);
    });
  }, []);

  // The tabs change with the layout, and a window resize is not the only
  // thing that can crowd them under the model chip.
  useEffect(() => {
    fitTopbar();
  }, [layout, view]);

  // Apply the saved theme before anything is looked at.
  useEffect(() => {
    void getSettings().then((s) => {
      setShowTiming(s.show_timing);
      applyTheme(s.theme);
      applyAccent(s.accent);
      applyUiScale(s.ui_scale);
      setVoiceSetting(s.voice !== "off");
      setReasoningOn(s.reasoning);
      setReasoningAuto(!!s.reasoning_auto);
      if (s.voice === "neural") setVoiceKind("neural");
      // Deliberately not restored. A call is something you start, not a
      // preference — and restoring it opened the microphone and covered the
      // screen with the call view before anyone had asked for either. Every
      // reload did it again, which is what the blank window turned out to be.
      setMicTimeout(s.mic_timeout_seconds);
      setLayout(s.layout);
      setAdvancedSwap(s.advanced_swap);
    });
    const un = listen<{
      voice?: string;
      call_mode?: boolean;
      layout?: Layout;
      show_timing?: boolean;
      call_silence_seconds?: number;
      reasoning?: boolean;
      reasoning_auto?: boolean;
    }>(
      "settings:changed",
      (e) => {
      if (e.payload.show_timing !== undefined) setShowTiming(e.payload.show_timing);
      if (e.payload.reasoning !== undefined) setReasoningOn(e.payload.reasoning);
      if (e.payload.reasoning !== undefined) setReasoningAuto(!!e.payload.reasoning_auto);
      // Read once at startup and never again, so moving the slider changed
      // the saved file and nothing about the call until the app restarted.
      if (e.payload.call_silence_seconds !== undefined)
        setCallSilence(e.payload.call_silence_seconds);
        // Only the setting. Whether a call is in progress is this window's
        // business, not something a saved settings file should turn on.
      if (e.payload.voice !== undefined) {
        setVoiceSetting(e.payload.voice !== "off");
        if (e.payload.voice === "neural") setVoiceKind("neural");
        else setVoiceKind("system");
      }
      if (e.payload.layout) setLayout(e.payload.layout);
      // A model chosen on the Models page. The name at the top was only read
      // at startup, so it kept naming the old provider after a switch.
      // Skipped while clicks are still being worked through: an earlier
      // switch landing late would flash the name back to it.
      if (!picksPending())
      void activeModels()
        .then((a) => (picksPending() ? undefined : setProvider(a.chat)))
        .catch(() => {});
      },
    );
    return () => {
      void un.then((f: () => void) => f());
    };
  }, []);

  // A model arriving (an agent took the job, say) ends the wait.
  useEffect(() => {
    if (provider) setWaitingMcp(false);
  }, [provider]);

  // A pick on the Models page, shown before the backend has confirmed it.
  useEffect(() => {
    const onPicked = (e: Event) => {
      const d = (e as CustomEvent<Selected | { waiting: "mcp" } | null>).detail;
      if (d && "waiting" in d) {
        setProvider(null);
        setWaitingMcp(true);
      } else {
        setProvider(d);
        setWaitingMcp(false);
      }
    };
    window.addEventListener(MODEL_PICKED, onPicked);
    return () => window.removeEventListener(MODEL_PICKED, onPicked);
  }, []);

  // No native context menu anywhere in the app by default — only the places
  // that build their own (a message, a conversation, an idea) show one, and
  // those already call preventDefault themselves before this ever runs.
  useEffect(() => {
    const onContextMenu = (e: MouseEvent) => e.preventDefault();
    document.addEventListener("contextmenu", onContextMenu);
    return () => document.removeEventListener("contextmenu", onContextMenu);
  }, []);

  useEffect(() => {
    void currentFolder().then(setFolderId).catch(() => {});
  }, []);

  // The Review badge follows the engine without the sheet being open, so a pair
  // it could not settle on its own is visible from wherever you are.
  useEffect(() => {
    const read = () =>
      listReview()
        .then((r) => setReviewCount(r.length))
        .catch(() => {});
    read();
    const p = onReviewChanged(read);
    return () => {
      void p.then((un) => un());
    };
  }, []);

  // Categories are cached by conversation, and a deleted one used to leave its
  // category behind. Clear what earlier deletes stranded: a category stays only
  // if its conversation is still in the store.
  useEffect(() => {
    // Housekeeping: not needed for first paint, so it waits for an idle moment.
    return whenIdle(() => {
      listSessions(null)
        .then((all) => pruneCategories(new Set(all.map((s) => s.id))))
        .catch(() => {});
    });
  }, []);

  // The picker lists the categories the person added and leaves out the
  // defaults they hid; both live in the store, mirrored here once at start.
  useEffect(() => {
    categoryKinds()
      .then((k) => syncCatalog({ hidden: k.hidden, custom: k.custom.map((m) => m.name) }))
      .catch(() => {});
  }, []);

  // The category picker's New and Edit go to the categories table in Settings.
  useEffect(() => onOpenCategoryManager(() => setView("settings")), []);

  useEffect(() => {
    void listFolders()
      .then((fs) => setFolderName(fs.find((f) => f.id === folderId)?.name ?? "Root"))
      .catch(() => {});
  }, [folderId, pickingFolder]);

  useEffect(() => {
    startup()
      .then((s) => {
        setProvider(s.selected);
        // Only with nothing to talk to. Someone who already has a model set up
        // has answered both of these questions by getting this far.
        if (!s.selected && firstRunPending()) setFirstRun(true);
      })
      .catch((e) => setError(String(e)))
      .finally(() => setModelChecked(true));
    void getSettings()
      .then((s) => setCallSilence(s.call_silence_seconds))
      .catch(() => {});
  }, []);


  useEffect(() => {
    // While tokens arrive this runs every frame: a smooth scroll restarted
    // that often never settles and stutters, so it jumps until the answer ends.
    endRef.current?.scrollIntoView({ behavior: streaming ? "auto" : "smooth" });
  }, [turns, streaming]);

  // Keep the hash in step, and follow it when the user goes back.
  useEffect(() => {
    const want = deep ? `${deep.kind}/${deep.id}` : view;
    if (window.location.hash.replace(/^#\/?/, "") !== want) {
      window.location.hash = want;
    }
  }, [view, deep]);

  useEffect(() => {
    const onHash = () => {
      const d = deepFromHash();
      setDeep(d);
      // A file's address says nothing about the tab under it — a conversation
      // opened from the map is still over the map. Taking the tab from it put
      // you back on Think when the file closed.
      if (!d) setView(tabFromHash());
    };
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);

  // The recall hover card, deep inside a reply, links to the conversation
  // its quote came from.
  useEffect(() => {
    const onOpen = (e: Event) => {
      const { id, flash } = (e as CustomEvent<{ id: number; flash?: number }>).detail;
      setDeep({ kind: "conversation", id, flash });
    };
    window.addEventListener(OPEN_CONVERSATION_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_CONVERSATION_EVENT, onOpen);
  }, []);

  // Bubik, the helper, drives the parts of the window only App holds.
  const helperUi = useRef<(d: HelperUi) => void>(() => {});
  helperUi.current = (d) => {
    switch (d.what) {
      case "tab":
        setDeep(null);
        if (d.tab && (TABS as string[]).includes(d.tab)) setView(d.tab as Tab);
        break;
      case "open_conversation":
        if (d.id) setDeep({ kind: "conversation", id: d.id });
        break;
      case "open_idea":
        if (d.id) setDeep({ kind: "idea", id: d.id });
        break;
      case "folder":
        if (d.id) setFolderId(d.id);
        setRailVersion((v) => v + 1);
        break;
      case "archive":
        setShowArchive(true);
        break;
      case "trash":
        setShowTrash(true);
        break;
      case "folders":
        setPickingFolder(true);
        break;
      case "done":
        void done();
        break;
      case "new":
        void startNew();
        break;
      case "draft":
        setView("chat");
        setDraft(d.text ?? "");
        break;
      case "continue":
        if (d.id) void resume(d.id);
        break;
      case "refresh":
        setRailVersion((v) => v + 1);
        break;
    }
  };
  useEffect(() => onHelperUi((d) => helperUi.current(d)), []);

  useEffect(() => {
    if (!streaming) return;
    const tick = setInterval(() => setWaitTick((n) => n + 1), 3500);
    const watch = setInterval(() => {
      const quiet = Date.now() - lastChunkRef.current;
      if (quiet > QUIET_MS) setReceiving(false);
      const local = provider && ["ollama", "lmstudio", "embedded"].includes(provider.kind);
      // A local model that has not managed a first word yet may still be
      // loading, so it gets the long bound rather than the short one — but it
      // does get one. See `LOADING_STALL_MS`.
      const bound = local && !firstChunkRef.current ? LOADING_STALL_MS : STALL_MS;
      if (quiet > bound) giveUpWaiting();
    }, 1000);
    return () => {
      clearInterval(tick);
      clearInterval(watch);
    };
  }, [streaming, provider]);

  /**
   * A model that has gone silent for too long — a local server that died, a
   * request lost on the way — would otherwise leave the chat "answering"
   * forever with Send locked. It is told to stop, and the exchange is let go
   * of here rather than whenever (if ever) its request settles.
   */
  // Deletes, rewinds and answers slotted in move the tree's turns; the
  // backend's copy of the branches follows once nothing is being written.
  useEffect(() => {
    // A fork waiting for its message already told the backend about the
    // branch it cut away; the screen alone no longer has it.
    if (streaming || answering !== null || forking) return;
    const forks = collectForks(turns.filter((t) => !t.queued));
    const json = JSON.stringify(forks);
    if (json === sentForksRef.current) return;
    sentForksRef.current = json;
    void setForks(forks).catch(() => {});
  }, [turns, streaming, answering, forking]);

  /**
   * Stop, as pressed. The backend ends the stream and the send settles as
   * usual; if it has not within a moment — stuck in a request that will not
   * close — the chat is let go of anyway, keeping what was already shown,
   * rather than leaving a Stop button that does nothing.
   */
  function stopAnswering() {
    const mine = exchangeRef.current;
    void stopGeneration().catch(() => {});
    setTimeout(() => {
      if (exchangeRef.current !== mine || !streamingRef.current) return;
      exchangeRef.current++;
      streamingRef.current = false;
      activeExchangeRef.current = null;
      interruptedRef.current = false;
      setStreaming(false);
      setThinking(false);
      setReceiving(false);
      setTurns((t) => {
        const last = t[t.length - 1];
        return last?.role === "assistant" && !last.content ? t.slice(0, -1) : t;
      });
    }, 2000);
  }

  function giveUpWaiting() {
    const ex = activeExchangeRef.current;
    exchangeRef.current++;
    void stopGeneration().catch(() => {});
    streamingRef.current = false;
    activeExchangeRef.current = null;
    interruptedRef.current = false;
    setStreaming(false);
    setThinking(false);
    setReceiving(false);
    if (!restoreRemade()) {
      setTurns((t) => {
        const last = t[t.length - 1];
        return last?.role === "assistant" && !last.content ? t.slice(0, -1) : t;
      });
    }
    if (ex) failedRef.current = ex.text;
    setError("The model stopped answering, so the wait was called off. Send it again to retry.");
  }

  /**
   * Starting to talk again takes the countdown back.
   *
   * The pause was a pause, not the end. Waiting for the next transcribed
   * phrase to arrive would have let it send in the gap between opening your
   * mouth and the words being recognised — so this hangs on the voice
   * detector, which knows as soon as there is sound.
   */
  useEffect(() => {
    if (!hearing) return;
    window.clearTimeout(quietRef.current);
    setSendingIn(null);
    setHeld(false);
  }, [hearing]);

  // The countdown on screen. Its own timer rather than a value derived from
  // the send timeout, because the send has to stay exact whatever the display
  // is doing.
  // Stopped again, with something waiting: start the countdown over. Not done
  // when the phrase arrives, because a phrase can land while still talking.
  useEffect(() => {
    if (hearing || !callMode || streaming) return;
    if (!heardRef.current.trim() || held) return;
    armSend();
  }, [hearing, callMode, streaming, callSilence]);

  useEffect(() => {
    if (sendingIn === null) return;
    const id = setInterval(() => {
      setSendingIn((s) => (s === null ? null : Math.max(0, s - 0.1)));
    }, 100);
    return () => clearInterval(id);
  }, [sendingIn === null]);

  // How far the model has got reading, while a call waits on it. Polled only
  // during a call, and only while it is working.
  useEffect(() => {
    if (!callMode || !streaming) {
      setReadProgress(null);
      return;
    }
    const tick = () =>
      runtimeStatus()
        .then((r) =>
          setReadProgress(
            r.phase === "reading" && r.prompt_total > 0
              ? r.prompt_done / r.prompt_total
              : r.phase === "writing"
                ? 1
                : null,
          ),
        )
        .catch(() => {});
    void tick();
    const id = setInterval(tick, 600);
    return () => clearInterval(id);
  }, [callMode, streaming]);

  // Extraction runs in the background after Done, so the notice has to live
  // outside the Ideas tab — otherwise the work is invisible from where you are.
  useEffect(() => {
    // What was already broken when the window opened is not news: remember it
    // so only a failure that lands while you are here raises a flag.
    const seen = { sig: "" };
    const sigOf = (prog: ExtractionProgress) =>
      !prog.running && prog.last?.error ? `${prog.last.session_id}:${prog.last.error}` : "";
    void extractionProgress().then((prog) => {
      setDigesting(prog);
      seen.sig = sigOf(prog);
    });
    // A read the provider refused for what the conversation says fails the
    // same way every retry, so it is said once, loudly, rather than left as
    // a line in the Queue nobody has open.
    const warned = new Set<number>();
    // Trouble is re-read when the read moves to another conversation, not on
    // every tick: this fired twice a second for the whole of a digest, and
    // each answer landed as another render of the whole window.
    let at: number | null = null;
    const keep = keepProgress(setDigesting);
    const p = onExtractionProgress((prog) => {
      keep(prog);
      const sig = sigOf(prog);
      if (sig !== seen.sig) {
        seen.sig = sig;
        if (sig && prog.last?.error) {
          setReadTrouble({ session: prog.last.session_id, error: prog.last.error });
          setWireFlash(true);
        }
      }
      const on = prog.running?.session_id ?? null;
      if (on === at) return;
      at = on;
      void extractionTrouble()
        .then((trouble) => {
          for (const t of trouble) {
            if (warned.has(t.session_id) || !t.error.includes(CONTENT_REFUSED)) continue;
            warned.add(t.session_id);
            warn(
              `The model refused to read "${t.title || `Conversation ${t.session_id}`}". ` +
                "Its provider filters some content — read this one with a different model.",
            );
          }
        })
        .catch(() => {});
    });
    // Deleting, archiving or restoring a conversation changes how many are
    // waiting without any read starting or finishing, so no progress event
    // follows — and the count on the Read button stayed at whatever it was,
    // offering to read a conversation that was already in the bin.
    const q = onIdeasChanged(() => void extractionProgress().then(setDigesting));
    return () => {
      void p.then((un) => un());
      void q.then((un) => un());
    };
  }, []);

  // What the Make tab is making, wherever you are.
  useEffect(() => onMaking(setMaking), []);

  /**
   * Pick an archived conversation back up.
   *
   * The backend files whatever is being said now and loads the old turns into
   * the live conversation; the front has to catch up by showing them and
   * getting out of whatever it was looking at.
   */
  async function resume(sessionId: number) {
    if (openingRef.current) return;
    openingRef.current = true;
    try {
      await resumeOnce(sessionId);
    } finally {
      openingRef.current = false;
    }
  }

  async function resumeOnce(sessionId: number) {
    // Clicking the conversation already open closes it, like New.
    if (turns.length > 0 && (resumed?.id === sessionId || recoveredId === sessionId)) {
      await startNew();
      return;
    }
    // The rail marks it at once; the chat follows when the backend has it.
    setOpening(sessionId);
    try {
      markRead(sessionId);
      // Recency both ways: the local list the rail reads by default, and the
      // conversation's own last-opened time in the store. The list is fetched
      // after the write, so whichever way the rail is asked to read it is
      // current the moment the conversation is open.
      const marked = markSessionOpened(sessionId).catch(() => {});
      const main = await continueSession(sessionId);
      // Continuing follows the conversation's own folder on the backend. The
      // banner has to say the same, or a conversation picked up from another
      // folder would file by what was on screen instead of where it lives.
      const home = await currentFolder().catch(() => null);
      if (home !== null) setFolderId(home);
      const [turns, forks, listed] = await Promise.all([
        sessionTurns(sessionId),
        // Turns past `main` are its filed branches, which come back as branches.
        liveForks().catch(() => []),
        marked.then(() => listSessions(null).catch(() => [] as SessionSummary[])),
      ]);
      const tree = graftForks(
        turns.slice(0, main).map((t) => ({ role: t.role as Turn["role"], content: t.text })),
        forks,
      );
      sentForksRef.current = JSON.stringify(collectForks(tree));
      // Anything still waiting for a model follows onto the resumed one.
      setTurns((now) => [...tree, ...now.filter((t) => t.queued)]);
      setDeep(null);
      setPopup(null);
      setCenterPlace(null);
      setExpanded(null);
      setView("chat");
      // The rail knows the title and category; the chat does not, and there is
      // no command for one conversation, so it is picked out of the list.
      setResumed(listed.find((s) => s.id === sessionId) ?? null);
    } catch (e) {
      setError(String(e));
    } finally {
      setOpening((o) => (o === sessionId ? null : o));
    }
  }

  // Sessions can also end without the user doing anything — an idle timeout, or
  // the app closing. The stream has to clear in those cases too, or the UI would
  // keep showing a conversation the backend has already filed away.
  useEffect(() => onSpeakingChange(setTalking), []);

  /**
   * Talking over the model: interrupt it.
   *
   * Fired by a transcribed phrase that is not the app's own voice, rather
   * than by the voice detector. The detector was quicker, but it cannot tell
   * a person from the speakers: every reply that started being read out was
   * heard, taken for an interruption, and thrown away a word in.
   *
   * Two different moments this can happen in: while the model is still
   * writing, where nothing can be unwound until that settles — `sendText`'s
   * `finally` handles that case — or while a finished reply is only being
   * read aloud, where the exchange is already fully committed and there is
   * nothing left to wait for, so it is unwound right here.
   */
  function interrupt() {
    if (!activeExchangeRef.current || interruptedRef.current) return;
    if (!streamingRef.current && !talking) return;
    interruptedRef.current = true;
    stopSpeaking();
    // And stop the model, rather than letting it finish an answer nobody will
    // see. This used to only stop the reading: the reply was discarded, but a
    // local model went on filling a slot for however long it had left.
    void stopGeneration().catch(() => {});
    if (!streamingRef.current) {
      const ex = activeExchangeRef.current;
      activeExchangeRef.current = null;
      interruptedRef.current = false;
      unwindInterrupted(ex);
    }
  }

  // Look for the downloaded voice when a call starts, so it can read the
  // replies. Checked each time: it may have been downloaded since.
  useEffect(() => {
    if (callMode) void downloadedVoiceReady().then(setNeuralReady);
  }, [callMode]);

  useEffect(() => {
    const p = onArchived(() => {
      // A new chat starts as the app does on launch: nothing from the one
      // just filed is carried over.
      setTurns((t) => t.filter((x) => x.queued));
      setRecoveredId(null);
      setReadingTurn(null);
      setTurnMenu(null);
      setError(null);
      setResumed(null);
      setHeadRename(null);
      setAnnotation(null);
      setChatNo(nextChatNumber());
      // Filing no longer starts a digest, so the waiting count has to be
      // re-read here rather than arriving on a progress event.
      void extractionProgress().then(setDigesting);
    });
    return () => {
      void p.then((un) => un());
    };
  }, []);

  // The backend names a fresh conversation as it is being had; here so the
  // window shows the working title and subject before it is filed.
  useEffect(() => {
    const p = onSessionAnnotation((a) => setAnnotation((old) => ({ ...old, ...a })));
    return () => {
      void p.then((un) => un());
    };
  }, []);

  // Deliberately not auto-dismissed. It used to vanish after six seconds,
  // which is roughly when extraction is still running and the result the
  // person is waiting for has not arrived yet. It clears when they start
  // talking again instead.

  /**
   * Turn call mode on, and everything it needs with it.
   *
   * One press rather than three. Call mode without the microphone open is a
   * setting nobody asked for, and a microphone open without a voice reading
   * the answer back is half a phone call — so pressing the button does all of
   * it, and pressing it again undoes all of it.
   */
  /**
   * Read-aloud on the chat itself, next to the call button.
   *
   * The setting in the Settings tab is the same switch, but it took three
   * clicks to reach the moment a reply was already being read at you and you
   * wanted it to stop, permanently, not just for this one reply. Off by
   * default outside a call: call mode ORs itself into `voiceOn` regardless of
   * this, so turning it off here never silences a call in progress.
   */
  async function toggleCall(on: boolean) {
    setCallMode(on);
    void patchSetting({ call_mode: on });
    let failed = false;
    try {
      if (on) await startDictation();
      else await stopDictation();
    } catch (e) {
      setError(String(e));
      failed = true;
      if (on) setCallMode(false);
    }
    if (!on || failed) {
      window.clearTimeout(quietRef.current);
      heardRef.current = "";
      setHeardText("");
      setSendingIn(null);
      setHeld(false);
      queuedRef.current = false;
      setHearing(false);
      stopSpeaking();
    }
  }

  /**
   * In a call, finishing a sentence sends it.
   *
   * There is no keyboard in a call, so waiting for one would be waiting
   * forever. Held for a few seconds after the last phrase rather than sent on
   * it: a pause mid-thought is not the end of a thought, and cutting someone
   * off at the first comma is worse than waiting. How long is a setting,
   * because how long anyone pauses is not something to guess at.
   */
  function heard(text: string) {
    if (!callMode) {
      setDraft((d) => (d ? `${d.trimEnd()} ${text}` : text));
      return;
    }
    // The speakers, heard back through the microphone. Kept, it would be sent
    // to the model as the next question — the reply answering itself.
    if (isEcho(text)) return;
    interrupt();
    heardRef.current = heardRef.current ? `${heardRef.current} ${text}` : text;
    setHeardText(heardRef.current);
    setHeld(false);
    armSend();
  }

  /** Start (or restart) the countdown to sending what has been heard. */
  function armSend() {
    window.clearTimeout(quietRef.current);
    // A wait of zero is not a fast wait, it is no wait at all: nothing sends
    // itself, and what was heard goes when Send is pressed. The words stay on
    // screen until then.
    if (callSilence <= 0) {
      setSendingIn(null);
      return;
    }
    const total = callSilence;
    setSendingIn(total);
    quietRef.current = window.setTimeout(() => flushCall(), total * 1000);
  }

  function flushCall() {
    window.clearTimeout(quietRef.current);
    setSendingIn(null);
    // Interrupting the model with a second question is not the same as asking
    // two — the first answer is still coming. Held until it lands, then sent,
    // so nothing said is lost and nothing is answered twice.
    if (streamingRef.current) {
      queuedRef.current = true;
      return;
    }
    const said = heardRef.current.trim();
    heardRef.current = "";
    setHeardText("");
    if (said) void sendText(said);
  }

  async function send() {
    await sendText(draft.trim());
  }

  /**
   * Switch reasoning on and ask again, from the error that asked for it.
   *
   * Some models will not answer with it off, and the refusal used to be all
   * there was — a raw error, and a trip to Settings to find the one switch.
   */
  async function retryWithReasoning() {
    const text = failedRef.current;
    await patchSetting({ reasoning: true, reasoning_auto: false });
    setError(null);
    if (text) await sendText(text, true);
  }

  /**
   * Undo a call-mode exchange that was talked over, so the continuation can
   * join the message that triggered it instead of arriving as a second one.
   *
   * `rewindConversation` truncates the live conversation to before `index` —
   * dropping both the user turn and, once it landed, the assistant reply the
   * backend already recorded — while the visible turns are sliced off the
   * same way here, so the two never disagree about what was actually said.
   */
  function unwindInterrupted(ex: { index: number; text: string }) {
    remakeRef.current = null;
    setForking(null);
    setTurns((t) => t.slice(0, ex.index));
    void rewindConversation(ex.index).catch(() => {});
    heardRef.current = [ex.text, heardRef.current].filter(Boolean).join(" ").trim();
    setHeardText(heardRef.current);
  }

  /**
   * Ask a question again, keeping the answer it got.
   *
   * `at` is the question. The old answer, and everything said after it, stay
   * as a variant of that turn — a fork — and the new answer starts a branch of
   * its own. The backend is put back to just before the question first, so
   * the conversation it holds never has both answers in it.
   */
  async function remake(at: number) {
    const asked = turns[at];
    const old = turns[at + 1];
    if (streaming || answering !== null || asked?.role !== "user" || old?.role !== "assistant") return;
    if (!provider) {
      setError("No model is loaded. Pick one and try again.");
      setShowModels(true);
      return;
    }
    stopSpeaking();
    const variants: Variant[] = old.variants ? [...old.variants] : [];
    variants[old.variant ?? 0] = { content: old.content, timing: old.timing, tail: turns.slice(at + 2) };
    const pending: Turn[] = [
      ...turns.slice(0, at + 1),
      { role: "assistant", content: "", variants: [...variants, { content: "", tail: [] }], variant: variants.length },
    ];
    try {
      const forks = collectForks(pending);
      await setForks(forks, pathMessages(turns.slice(0, at)));
      sentForksRef.current = JSON.stringify(forks);
    } catch (e) {
      setError(String(e));
      return;
    }
    remakeRef.current = { at: at + 1, variants, before: turns };
    await sendText(asked.content, false, at, false, false);
  }

  /**
   * An answer asked for again did not come: the turns go back to how they
   * were, old answer on screen, and so does the backend.
   */
  function restoreRemade(): boolean {
    const r = remakeRef.current;
    if (!r) return false;
    remakeRef.current = null;
    setForking(null);
    setTurns(r.before);
    const forks = collectForks(r.before);
    sentForksRef.current = JSON.stringify(forks);
    void setForks(forks, pathMessages(r.before)).catch(() => {});
    return true;
  }

  /**
   * Take the conversation somewhere else after turn `at`, an answer: the chat
   * is cut back to it, and the next message sent is a variant of the one that
   * followed — which is kept, with everything after it, as a fork.
   */
  async function forkHere(at: number) {
    const old = turns[at + 1];
    if (streaming || answering !== null || turns[at]?.role !== "assistant" || old?.role !== "user") return;
    stopSpeaking();
    setReadingTurn(null);
    const variants: Variant[] = old.variants ? [...old.variants] : [];
    variants[old.variant ?? 0] = { content: old.content, timing: old.timing, tail: turns.slice(at + 2) };
    // The backend keeps the branch being left from now on, so nothing is lost
    // if the window closes before the new message is sent.
    const pending: Turn[] = [
      ...turns.slice(0, at + 1),
      { role: "user", content: "", variants: [...variants, { content: "", tail: [] }], variant: variants.length },
    ];
    try {
      const forks = collectForks(pending);
      await setForks(forks, pathMessages(turns.slice(0, at + 1)));
      sentForksRef.current = JSON.stringify(forks);
    } catch (e) {
      setError(String(e));
      return;
    }
    remakeRef.current = { at: at + 1, variants, before: turns, user: true };
    setForking({ at });
    setTurns((t) => [...t.slice(0, at + 1), ...t.filter((x) => x.queued)]);
    inputRef.current?.focus();
  }

  /** Show another of a turn's answers, and everything that followed it. */
  async function pickVariant(at: number, pick: number) {
    if (streaming || answering !== null) return;
    stopSpeaking();
    setReadingTurn(null);
    await showBranch(switchVariant(turns, at, pick));
  }

  /** Put a different branch on screen and in the backend. */
  async function showBranch(next: Turn[]) {
    const queued = turns.filter((t) => t.queued);
    const tree = [...next.filter((t) => !t.queued), ...queued];
    try {
      const forks = collectForks(tree);
      await setForks(forks, pathMessages(tree));
      sentForksRef.current = JSON.stringify(forks);
      setTurns(tree);
    } catch (e) {
      setError(String(e));
    }
  }

  /**
   * Answer a message that never got one — a reply that failed, came back
   * empty, or was never saved with the session. Anything said after it stays:
   * the answer is slotted in between.
   */
  async function generateMissing(at: number) {
    const asked = turns[at];
    if (streaming || answering !== null || asked?.role !== "user") return;
    if (!provider) {
      setError("No model is loaded. Pick one and try again.");
      setShowModels(true);
      return;
    }
    stopSpeaking();
    if (turns.slice(at + 1).some((x) => x.content)) {
      setError(null);
      setAnswering(at);
      try {
        const { reply, timing } = await answerTurn(at, asked.content);
        const answer = { role: "assistant" as const, content: parseReply(reply).text, timing };
        setTurns((t) => {
          if (t[at]?.content !== asked.content) return t;
          const next = [...t];
          if (next[at + 1]?.role === "assistant" && !next[at + 1].content) next[at + 1] = answer;
          else next.splice(at + 1, 0, answer);
          return next;
        });
      } catch (e) {
        setError(String(e));
      } finally {
        setAnswering(null);
      }
      return;
    }
    // No live conversation yet (a freshly opened one) is fine: nothing to drop.
    await rewindConversation(at).catch(() => {});
    await sendText(asked.content, false, at, false, false);
  }

  /** `from`, when given, is where this exchange goes — the turns from there on are replaced.
   *  `follow` lets a reply's `[[open:…]]` take you somewhere; off for anything
   *  the person did not just ask in words — a remade answer or an "expand on
   *  that" is not a request to leave the conversation. */
  async function sendText(text: string, resend = false, from?: number, retried = false, follow = true) {
    // Not while a reply is being slotted in above: it would land at an index
    // this exchange had already moved.
    if (!text || streaming || answering !== null) return;
    // No model yet: kept on screen as written, and sent once there is one.
    // Pressing Send used to do nothing here, and then only raise an error.
    if (!provider) {
      setDraft("");
      setError(null);
      setTurns((t) => [...t, { role: "user", content: text, queued: true }]);
      return;
    }
    let refusedWithoutReasoning: unknown = null;

    setDraft("");
    setSuggestion("");
    setError(null);
    failedRef.current = null;
    pendingSpeech.current = "";
    rawReply.current = "";
    streamingRef.current = true;
    interruptedRef.current = false;
    const mine = ++exchangeRef.current;
    lastChunkRef.current = Date.now();
    firstChunkRef.current = false;
    setStreaming(true);
    setThinking(false);
    setReceiving(false);
    setThoughtChars(0);
    // A resend takes the place of the message that failed rather than
    // repeating it: the backend already took that one back, and a second copy
    // on screen would put every later index one out from the conversation.
    const last = turns[turns.length - 1];
    const ghost = resend && last?.role === "user" && last.content === text;
    const base = from ?? (ghost ? turns.length - 1 : turns.length);
    activeExchangeRef.current = { index: base, text };
    // An answer asked for again keeps the ones it had; see `remake`. A
    // message sent at a fork point keeps the one it replaces; see `forkHere`.
    const r = remakeRef.current;
    const remade = r && !r.user && r.at === base + 1 ? r : null;
    const forked = r?.user && r.at === base ? r : null;
    if (!remade && !forked) {
      remakeRef.current = null;
      setForking(null);
    }
    setTurns((t) => [
      ...t.slice(0, base),
      forked
        ? {
            role: "user",
            content: text,
            variants: [...forked.variants, { content: text, tail: [] }],
            variant: forked.variants.length,
          }
        : { role: "user", content: text },
      remade
        ? {
            role: "assistant",
            content: "",
            variants: [...remade.variants, { content: "", tail: [] }],
            variant: remade.variants.length,
          }
        : { role: "assistant", content: "" },
    ]);

    // Chunks are painted once a frame, not once each: every setState here
    // re-rendered the whole app, and a fast model sends far more chunks than
    // a screen can show.
    let frame = 0;
    let thought = 0;
    const paint = () => {
      frame = 0;
      if (interruptedRef.current || exchangeRef.current !== mine) return;
      const shown = visibleReply(rawReply.current);
      setTurns((t) => {
        const last = t[t.length - 1];
        if (last && last.role === "assistant" && last.content === shown) return t;
        const next = [...t];
        next[next.length - 1] = { ...last, role: "assistant", content: shown };
        return next;
      });
      if (thought) {
        const n = thought;
        thought = 0;
        setThoughtChars((c) => c + n);
      }
    };
    const paintSoon = () => {
      if (!frame) frame = requestAnimationFrame(paint);
    };
    const stopPainting = () => {
      cancelAnimationFrame(frame);
      frame = 0;
    };

    try {
      const { reply, timing, reasoning_on, title, category } = await sendMessage(
        text,
        (chunk) => {
          // Talked over: the model is still writing, but nothing more of it
          // reaches the screen or the speakers from here — `finally` below
          // unwinds the whole exchange once this settles.
          if (interruptedRef.current || exchangeRef.current !== mine) return;
          lastChunkRef.current = Date.now();
          firstChunkRef.current = true;
          setReceiving(true);
          setThinking(false);
          // Raw for the accumulation, stripped for the screen: the marker
          // sits on the front of the first chunk, and rendering it meant
          // the app's own plumbing typed itself out in front of somebody
          // who had just asked to see their map. Added up out here, not in
          // the updater: React may run an updater twice, and appending
          // inside it wrote every chunk twice.
          rawReply.current += chunk;
          paintSoon();
          // Spoken a sentence at a time as it arrives, rather than after the
          // whole answer. At twenty tokens a second, waiting for the end is
          // several seconds of silence at exactly the moment a call feels
          // broken; this way the wait is the first sentence.
          if (!voiceOnRef.current) return;
          pendingSpeech.current += chunk;
          const { spoken, rest } = takeSentences(pendingSpeech.current);
          pendingSpeech.current = rest;
          // The navigation marker is on the front of the first sentence and
          // must not be read out. `speakNext` strips it, but only if it is
          // still at the start of the piece it is given.
          for (const piece of spoken) speakNext(piece, neuralVoice);
        },
        // The scratchpad itself is never rendered — putting the model's thinking
        // in front of the user's own is exactly backwards for this app. Only the
        // fact that it is thinking, and roughly how long, is surfaced.
        (chunk) => {
          if (interruptedRef.current || exchangeRef.current !== mine) return;
          lastChunkRef.current = Date.now();
          firstChunkRef.current = true;
          setReceiving(true);
          setThinking(true);
          thought += chunk.length;
          paintSoon();
        },
      );
      stopPainting();

      // Given up on while it was quiet; the chat has already moved on.
      if (exchangeRef.current !== mine) return;
      if (reasoning_on) notify(REASONING_TURNED_ON);
      if (interruptedRef.current) {
        // Unwound below, in `finally` — nothing here should still act on a
        // reply that's about to be discarded.
      } else {
        // The marker is the app's own plumbing, not something that was said —
        // strip it before it is shown or archived, then act on it. The returned
        // text is authoritative either way: it is written into the last turn
        // unconditionally, so a reply whose token events never arrived (a
        // backend that does not stream, a listener that lost the race) still
        // shows what was actually said rather than an empty turn.
        const parsed = parseReply(reply);
        // A small model sometimes answers an ordinary message with a marker
        // and "Opening ideas." — only a message that asks to see the place
        // counts, and otherwise the announcement is dropped, leaving nothing.
        const open = parsed.open && askedToOpen(text, parsed.open) ? parsed.open : null;
        const clean = parsed.open && !open ? dropOpeningLine(parsed.text) : parsed.text;
        setTurns((t) => {
          const next = [...t];
          next[next.length - 1] = { ...next[next.length - 1], role: "assistant", content: clean, timing };
          return next;
        });
        remakeRef.current = null;
        setForking(null);
        // A working name or category may have been settled alongside the reply.
        if (title || category) {
          setAnnotation((old) => ({ ...old, ...(title ? { title } : {}), ...(category ? { category } : {}) }));
        }
        if (open && follow) {
          // In simple mode there is nothing to expand — it is a different
          // page. In advanced, the map and the ideas are popups; a request
          // for the conversations opens the panel that now holds them.
          if (layout === "simple") setView(open === "conversations" ? "chat" : open);
          else openPlace(open);
        }
        // Whatever did not end in a full stop — the last clause of the answer.
        if (voiceOnRef.current) {
          const tail = pendingSpeech.current.trim();
          pendingSpeech.current = "";
          if (tail) speakNext(tail, neuralVoice);
        }
      }
    } catch (e) {
      stopPainting();
      if (!interruptedRef.current && exchangeRef.current === mine) {
        // A model that will not answer with reasoning off gets it switched on
        // and is asked again, once — below, after this attempt has settled.
        if (!retried && wantsReasoning(String(e))) refusedWithoutReasoning = e;
        else {
          failedRef.current = text;
          setError(String(e));
        }
        // Retried below with the answers it had, or put back as it was.
        if (refusedWithoutReasoning === null && restoreRemade()) {
          /* the old answer is back */
        } else {
          setTurns((t) => t.slice(0, -1));
        }
      }
    } finally {
      // Given up on already, and everything below done then — doing it again
      // now would end whatever exchange has started since.
      if (exchangeRef.current === mine) {
        streamingRef.current = false;
        setStreaming(false);
        if (interruptedRef.current) {
          interruptedRef.current = false;
          const ex = activeExchangeRef.current;
          activeExchangeRef.current = null;
          if (ex) unwindInterrupted(ex);
        } else {
          activeExchangeRef.current = null;
          // Whatever was said while it was answering goes now.
          if (queuedRef.current) {
            queuedRef.current = false;
            if (heardRef.current.trim()) flushCall();
          }
        }
        setThinking(false);
        setReceiving(false);
        inputRef.current?.focus();
      }
    }
    if (refusedWithoutReasoning !== null) {
      const on = await enableReasoningFor(refusedWithoutReasoning).catch(() => false);
      if (on) {
        await sendText(text, false, base, true, follow);
      } else {
        restoreRemade();
        failedRef.current = text;
        setError(String(refusedWithoutReasoning));
      }
    }
  }

  function toggleExpand(which: "left" | "right" | "center") {
    setExpanded((e) => (e === which ? null : which));
  }

  /**
   * Trade the main area with a side panel.
   *
   * `kind` goes to the middle; whatever the middle held — the chat usually,
   * or another place — takes the panel's slot. Clicking a place that is
   * already docked does this rather than filling the pane with it.
   */
  function swapWithSide(side: "left" | "right", kind: PanelKind) {
    const leaving = centerPlace;
    // Remember how the window looked, so clicking the swapped place again
    // puts it back rather than stranding the displaced panel in the wings.
    swapBackSlice.current = { sides, center: leaving };
    setSides((now) => {
      const next = { ...now, [side]: leaving ?? "chat" };
      const other = side === "left" ? "right" : "left";
      // What left the middle was already docked on the other side: that slot
      // takes the incoming place rather than showing either one twice.
      if (leaving && now[other] === leaving) next[other] = kind;
      return next;
    });
    setExpanded(null);
    setCenterPlace(kind === "chat" ? null : kind);
  }

  /**
   * Advanced and classic modes: a bin keeps its window, a docked place swaps
   * with the main area, and anything else is rendered where the chat is —
   * not in a window over it.
   */
  function openPlace(kind: PanelKind) {
    if (kind === "archive" || kind === "trash") {
      setPopup(kind);
      return;
    }
    // Already in a side panel: the main area and that panel trade places.
    if (sides.left === kind) {
      swapWithSide("left", kind);
      return;
    }
    if (sides.right === kind) {
      swapWithSide("right", kind);
      return;
    }
    // The chat, docked after a swap: bring it back to the middle.
    if (kind === "chat") {
      if (sides.left === "chat") swapWithSide("left", "chat");
      else if (sides.right === "chat") swapWithSide("right", "chat");
      else setCenterPlace(null);
      return;
    }
    // The place centred by a swap: clicking it again undoes the swap, putting
    // it back in its panel and the displaced panel back in the middle. Without
    // this it would drop straight to the chat and leave the swapped panel
    // docked — shown twice and gone from where it was asked for.
    if (centerPlace === kind && swapBackSlice.current && swapBackSlice.current.center === kind) {
      const snap = swapBackSlice.current;
      swapBackSlice.current = null;
      setSides(snap.sides);
      setCenterPlace(snap.center);
      return;
    }
    // The same place again is the way back to the chat.
    setCenterPlace((now) => (now === kind ? null : kind));
  }

  function putOnSide(side: "left" | "right", kind: PanelKind) {
    // Any direct dock wipes the memory of a swap: the arrangement is no longer
    // the one a click should put back.
    swapBackSlice.current = null;
    // Dropping the chat here turns the table: it takes this panel and the
    // place that lived there moves to the middle, so nothing is hidden behind
    // the conversation being redrawn where the side panel was.
    if (kind === "chat") {
      const displaced = sides[side];
      setSides((now) => {
        const other = side === "left" ? "right" : "left";
        const next = { ...now, [side]: "chat" };
        // Already chatting on the other side: the two trade places.
        if (now[other] === "chat") next[other] = displaced;
        try {
          localStorage.setItem(SIDES_KEY, JSON.stringify(next));
        } catch {
          // Not remembered.
        }
        return next;
      });
      setCenterPlace(displaced === "chat" ? null : displaced);
      setExpanded(null);
      setPopup(null);
      return;
    }
    setSides((now) => {
      const other = side === "left" ? "right" : "left";
      const next = { ...now, [side]: kind };
      // Already on the other side: the two trade places.
      if (now[other] === kind) next[other] = now[side];
      try {
        localStorage.setItem(SIDES_KEY, JSON.stringify(next));
      } catch {
        // Not remembered.
      }
      return next;
    });
    setExpanded(null);
    setPopup(null);
  }

  /**
   * Pointer-driven rather than HTML5 drag-and-drop: the window takes native
   * drops for importing files, which on some webviews swallows HTML5 drags.
   */
  function panelButtonDown(kind: PanelKind, e: React.PointerEvent) {
    if (e.button !== 0) return;
    // Chat is normally the way back to the conversation, but it can also be
    // dragged onto a side panel (which swaps the panel's place into the
    // middle), so it is draggable like everywhere else.
    dragStart.current = { kind, x: e.clientX, y: e.clientY, moved: false };
    const move = (ev: PointerEvent) => {
      const d = dragStart.current;
      if (!d) return;
      if (!d.moved && Math.hypot(ev.clientX - d.x, ev.clientY - d.y) < 6) return;
      d.moved = true;
      const under = document.elementFromPoint(ev.clientX, ev.clientY)?.closest("[data-side]");
      const over =
        (under?.getAttribute("data-side") as "left" | "right" | "center" | null) ?? null;
      setPanelDrag({ kind: d.kind, x: ev.clientX, y: ev.clientY, over });
    };
    const up = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
      const d = dragStart.current;
      setPanelDrag(null);
      if (!d?.moved) {
        dragStart.current = null;
        return;
      }
      const under = document.elementFromPoint(ev.clientX, ev.clientY)?.closest("[data-side]");
      const side = under?.getAttribute("data-side");
      if (side === "left" || side === "right") putOnSide(side, d.kind);
      else if (side === "center") {
        // Dropped on the main area: bring the place into the middle. openPlace
        // also trades it out of a panel it came from, so nothing is shown twice.
        swapBackSlice.current = null;
        setExpanded(null);
        setPopup(null);
        openPlace(d.kind);
      }
      // Left set until the click that follows the drag has been swallowed.
      window.setTimeout(() => (dragStart.current = null), 0);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  }

  function panelButtonClick(kind: PanelKind) {
    if (dragStart.current?.moved) return;
    // Away from the main screen, the first click only brings you back to it.
    // Ahead of the "already shown" check below: on Settings, or with a file or
    // an expanded panel open, the chat button is drawn as already up — so a
    // click fell straight through and left you where you were.
    if (deep || expanded || view === "settings") {
      setDeep(null);
      setExpanded(null);
      setView("chat");
      return;
    }
    // Already present and selected — the button is doing its job already, so
    // leave it alone. A re-click used to yank the place back to the chat.
    if (isPlaceShown(kind)) return;
    openPlace(kind);
  }

  /** Is a place already up — in the middle or on a side — in the triptych and
   *  classic layouts? Matches the "on" state each place button renders. */
  function isPlaceShown(kind: PanelKind): boolean {
    if (kind === "chat") {
      return (centerPlace === null || sides.left === "chat" || sides.right === "chat") && !deep;
    }
    return centerPlace === kind || sides.left === kind || sides.right === kind;
  }

  // Stable, so the memoised map does not re-render on every App render.
  const openFile = useCallback(
    (kind: "idea" | "conversation", id: number) => setDeep({ kind, id }),
    [],
  );

  function renderPlace(kind: PanelKind, compact: boolean) {
    switch (kind) {
      // The chat itself, when a swap has moved it into a panel.
      case "chat":
        return chatPane;
      case "make":
        return <Make folder={folderId} compact={compact} />;
      case "conversations":
        return (
          <ConversationsRail
            folder={folderId}
            action={readButton}
            version={railVersion}
            openId={opening ?? (turns.length > 0 ? (resumed?.id ?? recoveredId) : null)}
            busy={opening !== null}
            onContinue={continueTalk}
            onGone={letGoStable}
          />
        );
      case "map":
        return <Graph folder={folderId} onOpenFile={openFile} />;
      case "ideas":
        return <Ideas folder={folderId} current={resumed?.id ?? null} />;
      case "ask":
        return <Ask initialFolder={folderId} local={!!provider && ["ollama", "lmstudio", "embedded"].includes(provider.kind)} />;
      case "definitions":
        return (
          <Definitions
            folder={folderId}
            onOpenConversation={(id, quote) => setDeep({ kind: "conversation", id, quote })}
          />
        );
      case "archive":
      case "trash": {
        const Bin = kind === "archive" ? Archive : Trash;
        return (
          <Bin
            inline={compact}
            onClose={() => setPopup(null)}
            onChanged={() => void extractionProgress().then(setDigesting)}
          />
        );
      }
    }
  }

  function sidePanel(side: "left" | "right") {
    const kind = sides[side];
    const Icon = PLACE_ICONS[kind];
    const hover = panelDrag?.over === side;
    return (
      <>
        <button className="ws-head" onClick={() => toggleExpand(side)}>
          <Icon className="nav-icon" />
          {PLACE_NAMES[kind]}
          <span className="ws-grow" aria-hidden="true">
            {expanded === side ? "Close" : "Open"}
          </span>
        </button>
        <div className="ws-body">
          <Boundary what={PLACE_NAMES[kind]}>{renderPlace(kind, true)}</Boundary>
        </div>
        {panelDrag && (
          <div className={`ws-drop${hover ? " over" : ""}`} aria-hidden="true">
            {hover ? `Put ${PLACE_NAMES[panelDrag.kind]} here` : "Drop to show here"}
          </div>
        )}
      </>
    );
  }

  /**
   * Somewhere else to come back from.
   *
   * In the all-at-once layout the tabs are gone, so expanding a panel left no
   * way back at all. The app's own name is the one thing always on screen.
   */
  const awayFromMain = !!deep || !!expanded || view === "settings" || centerPlace !== null;

  function backToMain() {
    if (deep) setDeep(null);
    else if (expanded) setExpanded(null);
    else if (centerPlace) setCenterPlace(null);
    else setView("chat");
  }

  /** Flip one setting from the composer, without leaving the conversation. */
  async function patchSetting(patch: Record<string, unknown>) {
    try {
      const current = await getSettings();
      // Undefined entries are dropped rather than spread: `{ voice: undefined }`
      // overwrites the saved voice with nothing, which is not what "leave this
      // one alone" should do.
      const set = Object.fromEntries(Object.entries(patch).filter(([, v]) => v !== undefined));
      await saveSettings({ ...current, ...set });
    } catch (e) {
      setError(String(e));
    }
  }

  async function setLayoutMode(next: Layout) {
    setLayout(next);
    setExpanded(null);
    setPopup(null);
    try {
      const current = await getSettings();
      await saveSettings({ ...current, layout: next });
    } catch (e) {
      setError(String(e));
    }
  }

  /** Ask the backend to look for models again, so nothing needs restarting. */
  async function recheck(): Promise<Selected | null> {
    setError(null);
    try {
      const s = await startup();
      setProvider(s.selected);
      return s.selected;
    } catch (e) {
      setError(String(e));
      return null;
    }
  }

  async function confirmTurnAction() {
    if (!turnAction) return;
    const { index, kind } = turnAction;
    setTurnAction(null);
    if (kind === "delete") {
      try {
        await deleteTurn(index);
        setTurns((t) => t.filter((_, i) => i !== index));
      } catch (e) {
        setError(String(e));
      }
    } else {
      try {
        await rewindConversation(index);
        setTurns((t) => t.slice(0, index));
      } catch (e) {
        setError(String(e));
      }
    }
  }

  async function done() {
    stopSpeaking();
    if (streaming || ending) return;
    if (await warnForeignReferences("done")) return;
    await finishDone();
  }

  async function finishDone() {
    if (streaming || ending) return;
    setError(null);
    // Visible before the await: archiving writes to disk and can stall briefly.
    setEnding(true);
    try {
      const queued = turns.filter((x) => x.queued);
      if (!provider && queued.length) {
        await importConversation(queued.map((q) => 'User: ' + q.content).join('\n\n'), false, 'nomodel');
        setTurns([]);
        setRailVersion((v) => v + 1);
        return;
      }
      const archived = await endSession("done");
      // A null result means nothing was said — no empty sessions in the archive.
      if (archived) setTurns((t) => t.filter((x) => x.queued));
      setRailVersion((v) => v + 1);
    } catch (e) {
      // The backend clears the stream only after a successful write, so on
      // failure the conversation is still here and still recoverable.
      setError(`Could not archive this session: ${e}`);
    } finally {
      setEnding(false);
    }
    inputRef.current?.focus();
  }

  /**
   * Start over, keeping what was said.
   *
   * This used to only clear the stream. The backend still held the
   * conversation, so it never reached the rail, and the next message was
   * appended to it — out of sight. Filing it first is what "stays in the
   * rail" actually needs, and the "kept" card that follows (from the archived
   * event too, so it can't be suppressed here without a race) says so.
   */
  /** The rail deleted or archived a conversation; if it is the open one, the
   *  chat moves on to a new one instead of staying on something gone. */
  function letGo(sessionId: number) {
    if (turns.length > 0 && (resumed?.id === sessionId || recoveredId === sessionId)) {
      void startNew();
    }
  }

  async function startNew() {
    stopSpeaking();
    if (streaming || ending) return;
    if (await warnForeignReferences("new")) return;
    await finishStartNew();
  }

  async function finishStartNew() {
    if (streaming || ending) return;
    setError(null);
    setEnding(true);
    try {
      const queued = turns.filter((x) => x.queued);
      if (!provider && queued.length) {
        await importConversation(queued.map((q) => 'User: ' + q.content).join('\n\n'), false, 'nomodel');
        setTurns([]);
        setRailVersion((v) => v + 1);
        return;
      }
      await endSession("done");
      setTurns((t) => t.filter((x) => x.queued));
      setRecoveredId(null);
      setReadingTurn(null);
      setRailVersion((v) => v + 1);
    } catch (e) {
      setError(`Could not file this conversation: ${e}`);
    } finally {
      setEnding(false);
    }
    inputRef.current?.focus();
  }

  /**
   * Whether filing should pause on a question first.
   *
   * A conversation begun in one folder and carried on in another still points
   * back at the ideas it was shown, and those live in the first folder. Filing
   * it where it stands would drop those connections, so the folders it reaches
   * into are asked about. Returns true when the dialog was raised and the
   * caller should stop.
   */
  async function warnForeignReferences(then: "done" | "new"): Promise<boolean> {
    if (turns.length === 0) return false;
    try {
      const elsewhere = (await foreignRecallFolders(folderId)).filter(
        (f) => f.folder_id !== folderId,
      );
      if (elsewhere.length) {
        setFileWarning({ folders: elsewhere, then });
        return true;
      }
    } catch {
      // A check that fails must never stop a conversation being filed.
    }
    return false;
  }

  /** File where it was going, warning and all. */
  function fileHereAnyway() {
    const then = fileWarning?.then;
    setFileWarning(null);
    if (then === "done") void finishDone();
    else if (then === "new") void finishStartNew();
  }

  /** Switch to the folder the conversation's ideas live in, then file there. */
  function fileInto(folderIdPicked: number) {
    const then = fileWarning?.then;
    setFileWarning(null);
    setFolderId(folderIdPicked);
    void (async () => {
      await setCurrentFolder(folderIdPicked).catch(() => {});
      if (then === "done") await finishDone();
      else if (then === "new") await finishStartNew();
    })();
  }

  /**
   * What the box shows in grey ahead of the cursor: the part of the guess that
   * has not been typed yet.
   *
   * Only while the guess is still a prefix of what is being written. Typing
   * away from it drops it rather than leaving a stale line hanging off the
   * end of a sentence that has gone somewhere else.
   */
  const ghost =
    !streaming &&
    suggestion &&
    suggestion.toLowerCase().startsWith(draft.toLowerCase()) &&
    draft.length < suggestion.length
      ? suggestion.slice(draft.length)
      : "";

  /**
   * Ask for that guess once a reply has landed.
   *
   * Not while anything is being written, not in a call — where there is no box
   * to put it in — and not over something already typed: a guess that appears
   * under a half-written sentence is a distraction, not a hand.
   */
  useEffect(() => {
    // A guess belongs to the reply it was made for. Anything that takes that
    // reply away — a new chat, a resumed one, an imported note with no reply
    // of its own — drops it, rather than leaving a sentence from the last
    // conversation hanging under a different one.
    setSuggestion("");
    if (!provider || streaming || callMode || answering !== null) return;
    // A talk with Bubik left behind as a conversation is his, not the chat's:
    // guessing the next line there puts what was said to him — and what he
    // remembers — back in the chat box.
    if (resumed?.title?.startsWith("Bubik:")) return;
    const last = turns[turns.length - 1];
    if (last?.role !== "assistant" || !last.content.trim()) return;
    let dropped = false;
    // A beat after the reply settles. Asking the moment the last token lands
    // put a second request on the model's heels while the person was still
    // reading the first answer.
    const id = setTimeout(() => {
      const history = turns
        .slice(-6)
        .filter((t) => !t.queued && t.content.trim())
        .map((t) => ({
          role: t.role === "assistant" ? ("assistant" as const) : ("user" as const),
          content: t.content,
        }));
      // Everything they have said in this conversation, so the guess sounds
      // like them and follows their thread, not just the last exchange.
      const said = turns
        .filter((t) => t.role === "user" && !t.queued && t.content.trim())
        .map((t) => t.content.trim().slice(0, 400))
        .slice(-20);
      void chatSuggest(history, said)
        .then((g) => {
          const line = g.trim();
          // Long guesses are worse than none: they overrun the box, and a
          // whole paragraph put in someone's mouth is not a suggestion.
          if (!dropped && line && line.length <= 120) setSuggestion(line);
        })
        .catch(() => {});
    }, 1200);
    return () => {
      dropped = true;
      clearTimeout(id);
    };
  }, [turns, streaming, provider, callMode, answering, resumed]);

  function onKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    // Undo first: it is the only shortcut here that must beat everything else,
    // and it is the one people press without looking.
    if (undoDraft(e)) return;
    // Tab takes the guess. Only when there is one to take: otherwise Tab is
    // still Tab, and moves focus out of the box the way it always has.
    if (e.key === "Tab" && ghost && !e.shiftKey) {
      e.preventDefault();
      setDraft(suggestion);
      return;
    }
    // Enter sends; Shift+Enter is a newline. This is a thinking tool — the cost
    // of a stray send is low, the friction of reaching for a button is not.
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      void send();
    }
  }

  // No gate. The app opens on the conversation and the model chip asks for
  // attention if there is nothing to talk to — a setup screen in front of
  // someone who came to think is the app's problem being made theirs, and the
  // answer is one click away from where they already are.

  const unsaved = [draft, heardText].filter((t) => t.trim()).join("\n");
  useEffect(() => {
    if (!draftLoaded.current) return;
    try {
      localStorage.setItem(DRAFT_KEY, unsaved);
    } catch {
      // The disk copy below still happens.
    }
    const id = window.setTimeout(() => void saveDraft(unsaved).catch(() => {}), 300);
    return () => window.clearTimeout(id);
  }, [unsaved]);

  const pending = digesting?.pending ?? 0;
  // Stable identity: `ReadButton` is memoised, and an inline handler here
  // would make it re-render on every App render anyway.
  const openQueue = useCallback(() => setShowQueue(true), []);
  const digestRunning = !!digesting?.running;
  const readButton = useCallback(
    (folderUnread: number) => (
      <ReadButton
        folderUnread={folderUnread}
        pending={pending}
        busy={digestBusy}
        running={digestRunning}
        onOpen={openQueue}
      />
    ),
    [pending, digestBusy, digestRunning, openQueue],
  );
  // Stable, so the memoised rail and fork map sit out a streamed reply.
  const continueTalk = useStable((id: number) => void resume(id));
  const letGoStable = useStable(letGo);
  const showBranchStable = useStable((next: Turn[]) => void showBranch(next));
  const recheckStable = useStable(() => void recheck());

  const transferButtons = (
    <>
      <button
        className="icon-btn topbar-quiet"
        data-tip="Import — files, folders, export zips (ChatGPT, Claude, Takeout, Obsidian). Or just drop them on the window. Right-click for folders."
        onClick={(e) => void pickAndImport(e.shiftKey)}
        onContextMenu={(e) => {
          e.preventDefault();
          void pickAndImport(true);
        }}
      >
        <IconDownload />
      </button>
      <button
        className="icon-btn topbar-quiet"
        data-tip="Export everything as a zip"
        onClick={() => void pickAndExport()}
      >
        <IconUpload />
      </button>
    </>
  );

  const creditButton = (className: string) => (
    <button
      className={className}
      data-tip={
        credits
          ? credits.total === null
            ? `${dollars(credits.used)} credit spent`
            : `${dollars(credits.used)} of ${dollars(credits.total)} credit spent`
          : "Credit usage — read from an OpenRouter key"
      }
      onPointerEnter={() => {
        if (Date.now() - creditsRead.current > 60_000) readCredits();
      }}
      onClick={() =>
        credits
          ? setShowCredits(true)
          : setError("No credit to show — usage is read from an OpenRouter key.")
      }
    >
      <IconDollar />
    </button>
  );

  /**
   * The conversation, as one element — the talk and this folder's rail.
   *
   * It is rendered wherever it is not: the main area usually, or a side
   * panel when a docked place has been swapped into the middle. One element,
   * so there is never a second chat. Its state lives above it, so moving it
   * between the middle and a panel loses nothing that was said or typed.
   */
  const chatPane = (
      <div className={turns.length === 0 ? "think opening" : "think"}>
      <div className="think-main">
      {opening !== null && (
        <div className="conv-loading" role="status" aria-live="polite">
          <div className="conv-spinner" />
          <span>Loading conversation…</span>
        </div>
      )}
      {!resumed && turns.some((x) => x.role === "user" && x.content.trim()) && (
        <div className="chat-file">
          <span className="chat-file-title">
            <span className="chat-file-title-text">
              {annotation?.title ||
                autoName(turns.find((x) => x.role === "user" && x.content.trim())!.content)}
            </span>
            {annotation?.category && (
              <span className="chat-file-tag" style={{ color: labelColor(annotation.category) }}>
                {annotation.category}
              </span>
            )}
          </span>
          <span className="chat-file-date">
            {longDate(new Date().toISOString())}
            <span className="chat-file-time">{timeOnly(new Date().toISOString())}</span>
          </span>
        </div>
      )}
      {resumed && (
        <div
          className={isImportConversation(resumed.model) ? "chat-file imported" : "chat-file"}
          onContextMenu={(e) => {
            e.preventDefault();
            const box = e.currentTarget.getBoundingClientRect();
            const under = box.bottom + 4 <= window.innerHeight;
            setHeadMenu({
              x: box.left + box.width / 2,
              y: under ? box.bottom + 4 : e.clientY,
              above: under ? box.top : undefined,
            });
          }}
        >
          {headRename !== null ? (
            <input
              className="field chat-file-rename"
              autoFocus
              value={headRename}
              onChange={(e) => setHeadRename(e.target.value)}
              onBlur={() => setHeadRename(null)}
              onKeyDown={(e) => {
                if (e.key === "Escape") setHeadRename(null);
                if (e.key !== "Enter") return;
                const name = headRename.trim();
                setHeadRename(null);
                if (!name) return;
                void renameSession(resumed.id, name)
                  .then(() => setResumed((r) => (r ? { ...r, title: name } : r)))
                  .catch((err) => setError(String(err)));
              }}
            />
          ) : (
            <span className="chat-file-title">
              <span className="chat-file-title-text">
                {resumed.title || autoName(resumed.opening || "") || `Conversation ${resumed.id}`}
              </span>
              {resumedCat && <span className="chat-file-tag" style={{ color: labelColor(resumedCat) }}>{resumedCat}</span>}
            </span>
          )}
          {resumed.started_at && (
            <span className="chat-file-date">
              {longDate(resumed.started_at)}
              <span className="chat-file-time">{timeOnly(resumed.started_at)}</span>
            </span>
          )}
          {isImportConversation(resumed.model) && <ConvTag kind="import" />}
          {isNoModelConversation(resumed.model) && <ConvTag kind="nomodel" />}
          {isShort(resumed) && <ConvTag kind="short" />}
          {/* The read's retrieval labels — two-word keys the model composes
              with, kept visible here so a person can look for them, but
              quieter than the category: they are not filing, they are a summary. */}
          {resumed.subtags.length > 0 && (
            <span className="chat-subtags" data-tip={resumed.subtags.join(", ")}>
              {resumed.subtags.join(" · ")}
            </span>
          )}
        </div>
      )}
      <div className={resumed && isImportConversation(resumed.model) ? "stream imported" : "stream"}>
        {turns.length === 0 && (
          <div className="empty">
            <strong>Think out loud.</strong>
            <CallToggle on={callMode} onToggle={(next) => void toggleCall(next)} />
            <QuickTune key={chatNo} chat={chatNo} />
          </div>
        )}

        {recoveredId !== null && (
          <div className="filed">
            <p className="filed-head">
              A conversation was still open when the app last stopped. Nothing was lost — it has
              been saved with your conversations.
            </p>
            <div className="row">
              <button
                className="btn on"
                onClick={() => {
                  const id = recoveredId;
                  setRecoveredId(null);
                  void resume(id);
                }}
              >
                Continue it
              </button>
              <button className="btn" onClick={() => setRecoveredId(null)}>
                OK
              </button>
            </div>
          </div>
        )}

        {turns.map((t, i) => {
          // Not while it is still being written: half an answer read out
          // would stop where the text happened to have got to.
          const readable = !!t.content && !t.queued && !(streaming && i === turns.length - 1);
          // The automatic reading (the voice setting) speaks the reply as it
          // arrives and after it lands, and it is not a manual `readingTurn` —
          // so the same sound button has to know about it to offer Stop. A call
          // reads on its own terms and is stopped by hanging up, not here.
          const autoReading =
            voiceSetting &&
            !callMode &&
            talking &&
            readingTurn === null &&
            t.role === "assistant" &&
            i === turns.length - 1 &&
            !!t.content;
          const readingThis = (readable && readingTurn === i && talking) || autoReading;
          const loadingVoice = readable && readingTurn === i && readLoading && !talking;
          const showRead = (readable || autoReading) && !t.queued;
          // A sent message with no answer after it: the next turn is another
          // message of the user's, an empty reply, or nothing at all.
          const after = turns[i + 1];
          const unanswered =
            t.role === "user" &&
            !t.queued &&
            !(streaming && i >= turns.length - 2) &&
            (!after || (after.role === "user" && !after.queued) ||
              (after.role === "assistant" && !after.content));
          // An empty reply is replaced by the note, not shown as a blank turn.
          if (t.role === "assistant" && !t.content && !(streaming && i === turns.length - 1)) {
            return null;
          }
          const missing = unanswered && (
            <div className="turn assistant missing-reply" key={`missing-${i}`}>
              {answering === i ? (
                <span className="thinking">
                  Writing the missing reply
                  <span className="dots" />
                </span>
              ) : (
                <>
                  No reply was generated for this message.
                  <button
                    type="button"
                    className="btn"
                    disabled={streaming || answering !== null}
                    onClick={() => void generateMissing(i)}
                  >
                    Generate reply
                  </button>
                </>
              )}
            </div>
          );
          // Under a reply the read-aloud button sits in the row with "ask again".
          // A message of the user's said differently at a fork gets the same
          // stepper, without "try again".
          const showVariants =
            !t.queued &&
            !(streaming && i === turns.length - 1) &&
            (t.role === "assistant"
              ? !!(t.variants || (t.content && turns[i - 1]?.role === "user"))
              : !!t.variants && t.variants.length > 1);
          const noun = t.role === "assistant" ? "answer" : "version";
          const readInline = readable && showVariants && t.role === "assistant";
          const readButton = (
              <button
                className={`turn-read${readInline ? " inline" : ""}${loadingVoice ? " loading" : readingThis ? " on" : ""}`}
                data-tip={loadingVoice ? "Loading the voice…" : readingThis ? "Stop reading" : "Read aloud"}
                aria-label={loadingVoice ? "Loading the voice — click to cancel" : readingThis ? "Stop reading" : "Read aloud"}
                onClick={() => {
                  if (readingThis || loadingVoice) {
                    // Automatic reading is the setting, so stopping it here
                    // turns the setting off; a manual read is just stopped.
                    if (autoReading) stopAutoRead();
                    else {
                      stopSpeaking();
                      setReadingTurn(null);
                      setReadLoading(false);
                    }
                  } else {
                    readTurn(i, t.content);
                  }
                }}
              >
                {loadingVoice ? <IconLoading /> : readingThis ? <IconStop /> : <IconSpeaker />}
              </button>
          );
          return (
          <Fragment key={i}>
          <div
            className={`turn ${t.role}${t.queued ? " queued" : ""}${showRead && !readInline ? " has-read" : ""}`}
            onContextMenu={(e) => {
              // A queued message is not in the conversation yet, and one being
              // answered is mid-exchange, so deleting or rewinding either has
              // nothing settled on the backend to act on. Copying still does.
              const copyOnly = streaming || !!t.queued || !!forking;
              if (copyOnly && !t.content) return;
              e.preventDefault();
              // Opened under the message rather than at the pointer, so it
              // reads as belonging to that message. A message taller than the
              // window has no bottom edge in view; there the pointer is used.
              const box = e.currentTarget.getBoundingClientRect();
              const under = box.bottom + 4 <= window.innerHeight;
              setTurnMenu({
                x: under ? box.left : e.clientX,
                y: under ? box.bottom + 4 : e.clientY,
                above: under ? box.top : undefined,
                index: i,
                text: t.content,
                copyOnly,
                selected: (() => {
                  const sel = window.getSelection();
                  const node = sel?.anchorNode;
                  return node && e.currentTarget.contains(node) ? sel!.toString().trim() : "";
                })(),
              });
            }}
          >
            {showRead && !readInline && readButton}
            {/* The user's own words stay verbatim — they are what quotes get
                matched against, and markdown would render some of them away. */}
            {t.role === "assistant" && t.content ? (
              <Markdown>{t.content}</Markdown>
            ) : (
              t.content
            )}
            {voicePrompt?.turn === i && (
              <span className="queued-note">
                {voiceFetch !== null ? (
                  <>Downloading the voice… {voiceFetch}%</>
                ) : (
                  <>
                    There is no voice to read this with.
                    <button className="btn" onClick={() => downloadVoice(i, t.content)}>
                      Download the voice · {voicePrompt.mb}MB
                    </button>
                    <button className="btn" onClick={() => setVoicePrompt(null)}>
                      Not now
                    </button>
                  </>
                )}
              </span>
            )}
            {t.queued && (
              <span className="queued-note">
                {i === lastQueued && (
                  <>
                    Waiting for a model — it sends as soon as one is picked.
                    <button className="btn" onClick={() => setShowModels(true)}>
                      Pick a model
                    </button>
                  </>
                )}
                <button
                  className="btn"
                  onClick={() => {
                    setTurns((ts) => ts.filter((_, j) => j !== i));
                    setDraft((d) => d || t.content);
                  }}
                >
                  Unsend
                </button>
              </span>
            )}
            {t.role === "assistant" && showTiming && t.timing && (
              <div className="reply-timing">{timingLine(t.timing)}</div>
            )}
            {showVariants && (
                <div className="turn-variants">
                  {t.variants && t.variants.length > 1 && (
                    <>
                      <button
                        type="button"
                        className="variant-step"
                        aria-label={`Previous ${noun}`}
                        data-tip={`Previous ${noun}`}
                        disabled={streaming || answering !== null || !!forking || (t.variant ?? 0) === 0}
                        onClick={() => void pickVariant(i, (t.variant ?? 0) - 1)}
                      >
                        <IconChevron />
                      </button>
                      <span className="variant-count">
                        {(t.variant ?? 0) + 1} / {t.variants.length}
                      </span>
                      <button
                        type="button"
                        className="variant-step next"
                        aria-label={`Next ${noun}`}
                        data-tip={`Next ${noun}`}
                        disabled={
                          streaming ||
                          answering !== null ||
                          !!forking ||
                          (t.variant ?? 0) === t.variants.length - 1
                        }
                        onClick={() => void pickVariant(i, (t.variant ?? 0) + 1)}
                      >
                        <IconChevron />
                      </button>
                    </>
                  )}
                  {t.role === "assistant" && turns[i - 1]?.role === "user" && !streaming && (
                    <button
                      type="button"
                      className="remake"
                      data-tip="Try again — this answer is kept as a fork"
                      aria-label="Try again"
                      disabled={answering !== null || !!forking}
                      onClick={() => void remake(i - 1)}
                    >
                      <IconRemake />
                      <span className="remake-label">Try again</span>
                    </button>
                  )}
                  {readInline && readButton}
                </div>
              )}
            {t.role === "assistant" && !t.content && streaming && (
              <span className="thinking">
                {receiving && (thinking ? "thinking" : thinkingMessage(waitTick))}
                <span className="dots" />
                {thinking && thoughtChars > 0 && (
                  <span className="thought-size"> · {thoughtChars} chars</span>
                )}
              </span>
            )}
          </div>
          {missing}
          </Fragment>
          );
        })}

        {headMenu && resumed && (
          <ContextMenu
            x={headMenu.x}
            y={headMenu.y}
            above={headMenu.above}
            labelled
            centered
            onClose={() => setHeadMenu(null)}
            items={sessionMenuItems({
              session: resumed,
              onRename: (_id, current) => setHeadRename(current),
              onMove: setHeadMoving,
              onChanged: (change) => {
                // Archived or deleted, it is no longer the conversation being
                // had, so the chat starts over rather than showing something
                // that is gone.
                if (change === "read") return;
                if (change === "archived" && resumed.archived) return;
                void startNew();
              },
              onError: setError,
            })}
          />
        )}

        {headMoving !== null && (
          <MoveTo
            sessionId={headMoving}
            onDone={() => {}}
            onClose={() => setHeadMoving(null)}
          />
        )}

        {turnMenu && (
          <ContextMenu
            x={turnMenu.x}
            y={turnMenu.y}
            above={turnMenu.above}
            onClose={() => setTurnMenu(null)}
            items={[
              {
                // First, and without a confirmation: it is the one thing here
                // that changes nothing.
                label: "Copy",
                onSelect: () => void navigator.clipboard.writeText(turnMenu.text),
              },
              ...(turnMenu.copyOnly
                ? []
                : [
                    ...(turns[turnMenu.index]?.role === "assistant" && turnMenu.text
                      ? [
                          {
                            // Asked as a new message, so it reads in the
                            // conversation like anything else that was said.
                            label: turnMenu.selected ? "Expand on this part" : "Expand on that",
                            onSelect: () =>
                              void sendText(
                                turnMenu.selected
                                  ? `Expand on this part of your answer: "${turnMenu.selected}"`
                                  : turnMenu.index === turns.length - 1
                                    ? "Expand on that."
                                    : `Expand on this answer you gave earlier: "${turnMenu.text}"`,
                                false,
                                undefined,
                                false,
                                false,
                              ),
                          },
                        ]
                      : []),
                    // Forking: after an answer, say something else next; at a
                    // message of the user's, have it answered again.
                    ...(turns[turnMenu.index]?.role === "assistant" &&
                    turns[turnMenu.index + 1]?.role === "user"
                      ? [{ label: "Fork from here", onSelect: () => void forkHere(turnMenu.index) }]
                      : turns[turnMenu.index]?.role === "user" &&
                          turns[turnMenu.index + 1]?.role === "assistant" &&
                          turns[turnMenu.index + 1].content
                        ? [
                            {
                              label: "Fork here — answer again",
                              onSelect: () => void remake(turnMenu.index),
                            },
                          ]
                        : []),
                    {
                      // Useful for a long answer half-heard in a call, and the
                      // only way to hear one again at all.
                      label: "Read it aloud",
                      onSelect: () => readTurn(turnMenu.index, turnMenu.text),
                    },
                    {
                      label: "Delete this message",
                      danger: true,
                      onSelect: () => setTurnAction({ index: turnMenu.index, kind: "delete" }),
                    },
                    ...(turnMenu.index < turns.length - 1
                      ? [
                          {
                            label: "Go back to before this message",
                            onSelect: () =>
                              setTurnAction({ index: turnMenu.index, kind: "rewind" as const }),
                          },
                        ]
                      : []),
                  ]),
            ]}
          />
        )}

        {turnAction && (
          <Confirm
            title={
              turnAction.kind === "delete"
                ? "Delete this message?"
                : "Go back to before this message? Everything said after it goes too."
            }
            danger
            onConfirm={() => void confirmTurnAction()}
            onCancel={() => setTurnAction(null)}
          />
        )}

        {fileWarning && (
          <FolderMismatch
            folders={fileWarning.folders}
            here={folderName}
            onFileHere={fileHereAnyway}
            onFileIn={fileInto}
            onCancel={() => setFileWarning(null)}
          />
        )}

        {forking && (
          <div className="fork-point">
            <IconBranch />
            <span>Forking here — what came next is kept as a fork. Say where to go instead.</span>
            <button className="btn" disabled={streaming} onClick={() => restoreRemade()}>
              Cancel
            </button>
          </div>
        )}

        <div ref={endRef} />
      </div>

      <ForkMap
        turns={turns}
        disabled={streaming || answering !== null || !!forking}
        onShow={showBranchStable}
      />

      <div className="composer">
        {/* The folder stays a decision even as the chat fills: it says which
            folder this conversation is talking to, above the box, whether or
            not anything has been said yet. Once a conversation is under way it
            shrinks to a compact row so it gets out of the way. */}
        <button
          className={`folder-banner${turns.length > 0 ? " compact" : ""}`}
          style={{ "--folder-color": folderColor(folderName) } as React.CSSProperties}
          onClick={openFolderPicker}
        >
          <FolderMark name={folderName} id={folderId} size={20} />
          <span className="folder-banner-text">
            <span className="folder-banner-label">{tr("chat_folder_label")}</span>
            <span className="folder-banner-name">{folderName}</span>
          </span>
          <span className="folder-banner-change">{tr("chat_folder_change")}</span>
        </button>
        <div className="composer-box">
        <div className="composer-field">
          {/* Behind the box, in the same metrics, so the grey text wraps
              exactly where the typed text would. The typed part is there but
              invisible: it is what pushes the guess to the right place. */}
          {ghost && (
            <div className="composer-ghost" aria-hidden="true">
              <span className="composer-ghost-typed">{draft}</span>
              {ghost}
              <kbd>Tab</kbd>
            </div>
          )}
          <textarea
            ref={inputRef}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={onKeyDown}
            placeholder={
              ghost
                ? ""
                : provider
                  ? tr("chat_placeholder_ready")
                  : modelChecked
                    ? tr("chat_placeholder_offline")
                    : tr("chat_placeholder_connecting")
            }
            rows={1}
            autoFocus
          />
        </div>
        <div className="bar">
          {/* Outside a call, dictation fills the box and never sends: the user
              edits before anything becomes a turn, which keeps a misheard word
              from becoming a quote that looks authoritative. In a call there is
              nowhere to edit, so `heard` sends after a pause instead. */}
          <Mic
            onPhrase={heard}
            onSpeaking={setHearing}
            disabled={streaming}
            timeoutSeconds={micTimeout}
            onTimeoutChange={(secs) => {
              setMicTimeout(secs);
              void patchSetting({ mic_timeout_seconds: secs });
            }}
          />
          <span className="spacer" />

          {streaming ? (
            <button
              className="btn grow"
              data-tip={tr("chat_stop_tip")}
              onClick={stopAnswering}
            >
              <IconStop />
              <span className="btn-label">{tr("chat_stop")}</span>
            </button>
          ) : (
            <button
              className="btn btn-send grow"
              onClick={() => void send()}
              disabled={!draft.trim()}
              data-tip={tr("chat_send_tip")}
            >
              <IconReturn />
              <span className="btn-label">Send</span>
            </button>
          )}
          {turns.length > 0 && (
            <button
              className="btn"
              data-tip="Start a new conversation — this one stays in the rail"
              onClick={() => void startNew()}
              disabled={streaming || ending}
            >
              New
            </button>
          )}
          {turns.length > 0 && (
            <button
              className={ending ? "btn busy" : "btn"}
              onClick={done}
              disabled={streaming || ending}
              aria-busy={ending}
            >
              {ending && <span className="spinner" aria-hidden="true" />}
              {ending ? "Saving…" : "Done"}
            </button>
          )}
        </div>
        </div>
      </div>
      </div>
      {/* Talking to a folder means its conversations are right here — read one
          whole, or pick one up and continue it where it left off.

          The handle lives on the edge the rail comes from, rather than as one
          more icon in the composer bar: it is about the side of the screen,
          not about the message being written, and it points the way the panel
          will move. Advanced mode keeps this list in its own right-hand panel
          instead, so the handle only exists in the one-place-at-a-time
          layout. */}
      {layout === "simple" && (
        <button
          className={railOpen ? "rail-handle open" : "rail-handle"}
          data-tip={railOpen ? "Hide this folder's conversations" : "Conversations in this folder"}
          onClick={() => setRailOpen((v) => !v)}
        >
          <IconChevron />
        </button>
      )}
      {layout === "simple" && railOpen && (
        <ConversationsRail
                  folder={folderId}
                  action={readButton}
                  version={railVersion}
                  openId={opening ?? (turns.length > 0 ? (resumed?.id ?? recoveredId) : null)}
                  busy={opening !== null}
                  onContinue={continueTalk}
                  onGone={letGoStable}
                />
      )}
      </div>
  );

  return (
    <main className={layout === "classic" ? "app classic" : "app"}>
      <nav className="topbar" data-tauri-drag-region>
        <div className="topbar-left" data-tauri-drag-region>
          <Helper />
          {awayFromMain ? (
            <button className="brand back" onClick={backToMain} data-tip="Back to the conversation">
              AIgraph
            </button>
          ) : (
            <div className="brand" data-tauri-drag-region>
              AIgraph
            </div>
          )}
          {layout !== "classic" && (
            <span className="row place-group topbar-places">
              {RIBBON_PLACES.map((kind) => {
                const Icon = PLACE_ICONS[kind];
                const tab: Tab = kind === "conversations" ? "chat" : (kind as Tab);
                const shown =
                  layout === "simple"
                    ? view === tab && !deep
                    : kind === "chat"
                      ? (centerPlace === null || sides.left === "chat" || sides.right === "chat") && !deep
                      : centerPlace === kind || sides.left === kind || sides.right === kind;
                return (
                  <button
                    key={kind}
                    className={`icon-btn place-btn${shown ? " on" : ""}`}
                    data-tip={
                      layout === "simple"
                        ? tabName(tab)
                        : `${PLACE_NAMES[kind]} — drag onto a side panel to keep it there`
                    }
                    onPointerDown={(e) => layout !== "simple" && panelButtonDown(kind, e)}
                    onClick={() => {
                      if (layout !== "simple") return panelButtonClick(kind);
                      setDeep(null);
                      setView(tab);
                    }}
                  >
                    <Icon />
                  </button>
                );
              })}
            </span>
          )}
        </div>

        {/* In the bar's own centre column: centred whatever the sides hold,
            and — unlike the absolute positioning it replaces — never sliding
            under the tabs when the bar gets crowded. Still where you reach
            for it while thinking: after a bad answer, usually, and a settings
            tab for it means leaving the thing that prompted the question. */}
        <div className="topbar-center">
          {/* In classic mode the ribbon's brain button is the way to this;
              the chip would be a second door to the same room. */}
          {layout !== "classic" && (
            <button
              className={`model-chip topbar-model${showModels ? " on" : provider ? "" : " missing"}`}
              data-tip={provider ? "Which model is answering" : "Nothing to talk to yet — pick a model"}
              onClick={() => setShowModels((v) => !v)}
            >
              <IconModels className="nav-icon" />
              <span>{provider
                  ? modelName(provider.model)
                  : waitingMcp
                    ? "Waiting for MCP…"
                    : "No model — pick one"}</span>
            </button>
          )}
          {reasoningOn && reasoningAuto && (
            <span
              className="reasoning-auto-warn"
              data-tip="This model only answers with reasoning on, so the app turned reasoning on. It goes back off when you pick another model."
              aria-label="Reasoning was turned on automatically"
            >
              <IconWarning />
            </span>
          )}
        </div>

        <div className="topbar-right" data-tauri-drag-region>
          {making && (
            <button
              className={
                "making-chip" +
                (making.status === "working" ? " working" : "") +
                (making.status === "done" ? " done" : "") +
                (making.status === "failed" ? " failed" : "")
              }
              data-tip={
                making.status === "failed"
                  ? (making.error ?? "It failed")
                  : making.status === "done"
                    ? "Open what was made"
                    : "Making something in the Make tab"
              }
              onClick={() => {
                setDeep(null);
                if (layout === "simple") setView("make");
                else openPlace("make");
                if (making.status === "done" && making.outputId !== null) {
                  requestOpenMakeOutput(making.outputId);
                }
                if (making.status !== "working") clearMaking();
              }}
            >
              {making.status === "working" && <span className="spinner" aria-hidden="true" />}
              {making.status === "working"
                ? `Making ${making.name}…`
                : making.status === "done"
                  ? `Made ${making.name} — open`
                  : `${making.name} failed`}
            </button>
          )}
          {/* The classic ribbon's order laid on its side: places, import and
              export, the bins, then settings. Simple's places are its tabs. */}
          {layout !== "classic" && (
            <span className="row digest-group">
              {/* One set of buttons for both: Simple opens a tab where
                  Tryptich opens a panel, and only that differs. */}
              <span className="topbar-pair">{transferButtons}</span>
              <span className="topbar-divider" aria-hidden="true" />
              <button
                className="icon-btn topbar-quiet place-btn"
                data-tip="Review — possible repeats and contradictions"
                onClick={() => setShowReview(true)}
              >
                <IconReview />
                {reviewCount > 0 && <span className="review-badge">{reviewCount}</span>}
              </button>
              <span className="topbar-pair">
                {BINS.map((kind) => {
                  const Icon = PLACE_ICONS[kind];
                  const shown =
                    layout !== "simple" && (sides.left === kind || sides.right === kind);
                  return (
                    <button
                      key={kind}
                      className={`icon-btn topbar-quiet place-btn${shown ? " on" : ""}`}
                      data-tip={
                        layout !== "simple"
                          ? `${PLACE_NAMES[kind]} — drag onto a side panel to keep it there`
                          : PLACE_NAMES[kind]
                      }
                      onPointerDown={(e) => layout !== "simple" && panelButtonDown(kind, e)}
                      onClick={() => {
                        if (layout !== "simple") panelButtonClick(kind);
                        else if (kind === "archive") setShowArchive(true);
                        else setShowTrash(true);
                      }}
                    >
                      <Icon />
                    </button>
                  );
                })}
              </span>
              <div className="topbar-tabs topbar-setup">
                {SETUP.map((t) => {
                  const Icon = TAB_ICONS[t];
                  return (
                    <button
                      key={t}
                      className={view === t && !deep ? "nav on" : "nav"}
                      onClick={() => {
                        setDeep(null);
                        setView(t);
                      }}
                      data-tip={tabName(t)}
                    >
                      <Icon className="nav-icon" />
                    </button>
                  );
                })}
              </div>
            </span>
          )}

          <WindowControls />
        </div>
      </nav>

      {/* Classic: the places as Obsidian's ribbon, a column of icons down the
          left edge rather than a group in the top bar. */}
      {layout === "classic" && (
        <nav className="ribbon">
          {/* The model picker: the brain leads, and a divider keeps it apart
              from the places. */}
          <button
            className={`ribbon-btn${showModels ? " on" : ""}`}
            data-tip={provider ? `Which model is answering — ${modelName(provider.model)}` : "Nothing to talk to yet — pick a model"}
            onClick={() => setShowModels((v) => !v)}
          >
            {provider ? (
              sideOf(provider.kind) === "mcp" ? (
                <IconPlug />
              ) : sideOf(provider.kind) === "cloud" ? (
                <IconCloud />
              ) : (
                <IconComputer />
              )
            ) : (
              <IconBrain />
            )}
          </button>
          <span className="ribbon-divider" aria-hidden="true" />
          {RIBBON_PLACES.map((kind) => {
            const Icon = PLACE_ICONS[kind];
            const shown =
              kind === "chat"
                ? (centerPlace === null || sides.left === "chat" || sides.right === "chat") && !deep
                : centerPlace === kind || sides.left === kind || sides.right === kind;
            return (
              <button
                key={kind}
                className={`ribbon-btn place-btn${shown ? " on" : ""}`}
                data-place={kind}
                data-tip={`${PLACE_NAMES[kind]} — drag onto a side panel to keep it there`}
                onPointerDown={(e) => panelButtonDown(kind, e)}
                onClick={() => panelButtonClick(kind)}
              >
                <Icon />
              </button>
            );
          })}
          {/* Import, export and settings too: in this layout the top bar
              keeps only the name, the model and the window. */}
          <span className="ribbon-foot">{transferButtons}</span>
          <span className="ribbon-divider" aria-hidden="true" />
          <button
            className="ribbon-btn place-btn"
            data-tip="Review — possible repeats and contradictions"
            onClick={() => setShowReview(true)}
          >
            <IconReview />
            {reviewCount > 0 && <span className="review-badge">{reviewCount}</span>}
          </button>
          {BINS.map((kind) => {
            const Icon = PLACE_ICONS[kind];
            const shown = sides.left === kind || sides.right === kind;
            return (
              <button
                key={kind}
                className={`ribbon-btn place-btn${shown ? " on" : ""}`}
                data-place={kind}
                data-tip={`${PLACE_NAMES[kind]} — drag onto a side panel to keep it there`}
                onPointerDown={(e) => panelButtonDown(kind, e)}
                onClick={() => panelButtonClick(kind)}
              >
                <Icon />
              </button>
            );
          })}
          <span className="ribbon-divider" aria-hidden="true" />
          {SETUP.map((t) => {
            const Icon = TAB_ICONS[t];
            return (
              <button
                key={t}
                className={`ribbon-btn${view === t && !deep ? " on" : ""}`}
                onClick={() => {
                  // Away from the main screen, the first click only brings you back to it.
                  if (deep || expanded) {
                    setDeep(null);
                    setExpanded(null);
                    setView("chat");
                    return;
                  }
                  setView(view === t ? "chat" : t);
                }}
                data-tip={tabName(t)}
              >
                <Icon />
              </button>
            );
          })}
        </nav>
      )}

      <div className="pane">
      {/* The folder scopes the map and the ideas as much as it scopes the
          conversation, and there was no way to see or change it from either —
          you had to go back to the composer to find out what you were looking
          at.

          Inside the pane, not beside it. `.app` is a three-row grid and this
          had no row of its own, so it was auto-placed into the last one and
          spent its life at the bottom of the window, under the status bar,
          saying "is what you are looking at" about something a screen away. */}
      {(view === "map" || view === "ideas" || view === "definitions" || view === "make") &&
        layout === "simple" && (
        <div className="row scope-bar">
          <button
            className="btn folder-btn"
            style={{ "--folder-color": folderColor(folderName) } as React.CSSProperties}
            onClick={() => setPickingFolder(true)}
          >
            <FolderMark name={folderName} id={folderId} />
            {folderName}
          </button>
        </div>
      )}
      {view === "settings" ? (
        <Boundary what="Settings">
          <SettingsPanel />
        </Boundary>
      ) : layout === "simple" && view === "definitions" ? (
        <Boundary what="Definitions">
          <Definitions
            folder={folderId}
            onOpenConversation={(id, quote) => setDeep({ kind: "conversation", id, quote })}
          />
        </Boundary>
      ) : layout === "simple" && view === "ask" ? (
        // Its own folder picker, on the page: a question is often about
        // somewhere other than the folder being worked in.
        <Boundary what="Ask">
          <Ask initialFolder={folderId} local={!!provider && ["ollama", "lmstudio", "embedded"].includes(provider.kind)} />
        </Boundary>
      ) : layout === "simple" && view === "make" ? (
        // The other direction: not what was taken out of the folder, but what
        // the folder can be turned into. Simple mode gives it the whole page;
        // advanced keeps it as the workspace's left panel below.
        <Boundary what="Make">
          <Make folder={folderId} />
        </Boundary>
      ) : (
      // Everything at once rather than one tab at a time: the map and the
      // conversations to the left, the ideas they produced to the right, and
      // the talking in the middle where the attention is.
      <div
        className={
          layout === "simple"
            ? `workspace expanded expanded-${
                view === "map" ? "map" : view === "ideas" ? "ideas" : "chat"
              }`
            : `workspace${advancedSwap ? " swapped" : ""}${expanded ? ` expanded expanded-${expanded}` : ""}`
        }
      >

        {/* Advanced mode's left panel: what the folder is being turned into,
            growing beside the thinking. Simple mode reaches Make as its own
            tab, so this panel does not exist there. */}
        {layout !== "simple" && (
          <section className="ws-panel ws-left" data-side="left">
            {sidePanel("left")}
          </section>
        )}

        {/* Simple mode's map: a full page, reached from the tab bar. Advanced
            reaches it as a popup instead, so there is no panel for it here. */}
        {layout === "simple" && (
          <section className="ws-panel ws-map">
            <div className="ws-body">
              <Graph folder={folderId} />
            </div>
          </section>
        )}

        <div className="ws-center" data-side="center">
        {/* Advanced mode's way of navigating: the place itself, over the
            conversation's space, with the toolbar's Chat button (or the X)
            as the way back. Not a window over everything. The chat's state
            lives above this, so looking elsewhere loses nothing. */}
        {layout !== "simple" && centerPlace !== null && (
          <div className="center-place">
            <div className="center-place-head">
              <h2 className="center-place-title">{PLACE_NAMES[centerPlace]}</h2>
              <div className="center-place-actions">
                <button
                  className="center-place-open"
                  onClick={() => toggleExpand("center")}
                >
                  {expanded === "center" ? "Close" : "Open"}
                </button>
                <button
                  className="center-place-x"
                  data-tip="Back to the chat"
                  aria-label="Back to the chat"
                  onClick={() => {
                    setCenterPlace(null);
                    if (expanded === "center") setExpanded(null);
                  }}
                >
                  <IconClose />
                </button>
              </div>
            </div>
            <Boundary what={PLACE_NAMES[centerPlace]}>{renderPlace(centerPlace, false)}</Boundary>
          </div>
        )}
      {centerPlace === null ? chatPane : null}
      {layout !== "simple" && panelDrag && (
        <div
          className={`ws-drop ws-drop-center${panelDrag.over === "center" ? " over" : ""}`}
          aria-hidden="true"
        >
          {panelDrag.over === "center"
            ? `Put ${PLACE_NAMES[panelDrag.kind]} in the middle`
            : "Drop to show in the middle"}
        </div>
      )}

        </div>

        <aside className="ws-panel ws-right" {...(layout !== "simple" ? { "data-side": "right" } : {})}>
          {layout !== "simple" ? (
            sidePanel("right")
          ) : (
            <div className="ws-body">
              <Ideas folder={folderId} current={resumed?.id ?? null} />
            </div>
          )}
        </aside>
      </div>
      )}
      </div>

      {pickingFolder && (
        <FolderPicker
          current={folderId}
          anchor={folderAnchor}
          color={folderColor(folderName)}
          onPick={(id) => {
            setFolderId(id);
            void setCurrentFolder(id);
          }}
          onClose={() => {
            setPickingFolder(false);
            setFolderAnchor(null);
          }}
        />
      )}

      {showQueue && (
        <Queue
          folder={folderId}
          onClose={() => setShowQueue(false)}
          onPickModel={() => {
            setShowQueue(false);
            setShowModels(true);
          }}
          onChanged={() => void extractionProgress().then(setDigesting)}
          onDigest={() => {
            setDigestBusy(true);
            void fileTalksForDigest()
              .then(() => extractNow(folderId))
              .finally(() => setDigestBusy(false));
          }}
        />
      )}

      {(popup === "archive" || popup === "trash") && renderPlace(popup, false)}

      {showArchive && (
        <Archive
          onClose={() => setShowArchive(false)}
          onChanged={() => void extractionProgress().then(setDigesting)}
        />
      )}

      {showReview && <Review onClose={() => setShowReview(false)} />}

      {showTrash && (
        <Trash
          onClose={() => setShowTrash(false)}
          onChanged={() => void extractionProgress().then(setDigesting)}
        />
      )}

      {callMode && (
        <Call
          speaking={hearing}
          thinking={streaming}
          heard={heardText}
          sendingIn={streaming || held ? null : sendingIn}
          silence={callSilence}
          progress={readProgress}
          talking={talking}
          onStopTalking={stopSpeaking}
          status={
            streaming
              ? "Thinking…"
              : held
                ? "Waiting for you — say more, or send"
                : hearing
                  ? "Listening"
                  : callSilence <= 0
                    ? "Say something — it sends when you press Send"
                    : "Say something — it sends when you stop"
          }
          onHold={() => {
            // Cancels the send without dropping what was heard: the pause was
            // a thinking pause, and the words are still wanted.
            window.clearTimeout(quietRef.current);
            setSendingIn(null);
            setHeld(true);
          }}
          onSendNow={flushCall}
          onHangUp={() => void toggleCall(false)}
        />
      )}

      {crashNotice && (
        <CrashNotice
          folder={crashNotice}
          onClose={() => setCrashNotice(null)}
          onDismissForever={() => {
            setCrashNotice(null);
            void getSettings()
              .then((s) => saveSettings({ ...s, show_crash_notice: false }))
              .catch(() => {});
          }}
        />
      )}

      {/* The bins keep their windows: Archive and Trash are looked into, not
          worked in, and should not displace the conversation. */}

      {showCredits && credits && <Credits credits={credits} onClose={() => setShowCredits(false)} />}
      {layout === "classic" && provider && <ClassicTour sides={sides} />}

      {showWire && (
        <Sheet onClose={() => setShowWire(false)}>
          <div className="sheet-head">
            <h2 className="sheet-title">Debug log</h2>
            <span className="row-meta">live model throughput · characters, not tokens</span>
            <button className="icon-btn" data-tip="Close" onClick={() => setShowWire(false)}>
              <IconClose />
            </button>
          </div>
          <div className="sheet-body wire-sheet">
            <WireLog />
          </div>
        </Sheet>
      )}

      {deep && (
        <Sheet onClose={() => setDeep(null)}>
          {deep.kind === "idea" ? (
            <IdeaFile
              ideaId={deep.id}
              onOpenConversation={(id, ideaId) =>
                setDeep({ kind: "conversation", id, flash: ideaId })
              }
              onClose={() => setDeep(null)}
            />
          ) : (
            <ConversationFile
              sessionId={deep.id}
              highlightIdea={deep.flash}
              flashQuote={deep.quote}
              onClose={() => setDeep(null)}
            />
          )}
        </Sheet>
      )}

      {/* The model chooser, over the whole app rather than inside one pane —
          it used to slide in beside the conversation and could end up behind
          or cramped in the advanced layout. Whatever was chosen in here is
          the answer now, so closing it rechecks. */}
      {firstRun && (
        <FirstRun
          onDone={(source) => {
            setFirstRun(false);
            if (source) {
              setModelsSource(source);
              setShowModels(true);
            }
          }}
        />
      )}

      {showModels && (
        <Sheet
          size="mid"
          onClose={() => {
            setShowModels(false);
            void recheck();
          }}
        >
          <div className="sheet-head">
            <h2 className="sheet-title">Which model is answering</h2>
            <button
              className="icon-btn"
              data-tip="Close"
              onClick={() => {
                setShowModels(false);
                void recheck();
              }}
            >
              <IconClose />
            </button>
          </div>
          <div className="sheet-body">
            <Boundary what="The model picker">
              <Models initialSource={modelsSource} />
            </Boundary>
          </div>
        </Sheet>
      )}

      <Tooltip />
      <Notice />

      <DropImport />
      {panelDrag && (
        <div
          className="panel-ghost"
          style={{ left: panelDrag.x, top: panelDrag.y }}
          aria-hidden="true"
        >
          {PLACE_NAMES[panelDrag.kind]}
        </div>
      )}

      <div className="statusbar">
        <button
          className="status-toggle"
          onClick={() => void setLayoutMode(NEXT_LAYOUT[layout])}
          data-tip={
            layout === "simple"
              ? "One place at a time. Switch to everything at once."
              : layout === "advanced"
                ? "Everything at once. Switch to the classic, Obsidian-like look."
                : "Everything at once, Obsidian-style. Switch to one place at a time."
          }
        >
          {LAYOUT_NAMES[layout]}
        </button>
        {provider && <Vitals embedded={false} only="activity" />}
        {
          <button
            className={wireFlash ? "status-icon flashing" : "status-icon"}
            data-tip={readTrouble ? troubleLine(readTrouble) : "Debug log — what the model is sending back"}
            onClick={openWire}
          >
            <IconPulse />
          </button>
        }
        {creditButton("status-icon")}
        {provider && (
          <Vitals only="run" embedded={provider.kind === "embedded"} onChanged={recheckStable} />
        )}
        {!digesting?.running && digesting?.last && readCost(digesting.last) && (
          <span className="read-cost" data-tip="What the last read cost, as the provider reported it">
            last read {readCost(digesting.last)}
          </span>
        )}
        <span className="spacer" />
        {readTrouble && (
          <button
            className="status-error read-trouble"
            data-tip="Open the debug log"
            onClick={openWire}
          >
            {troubleLine(readTrouble)}
          </button>
        )}
        {error && (
          <span className="status-error" style={{ color: "var(--danger)" }}>
            {wantsReasoning(error) ? REASONING_REFUSED : error}
            {wantsReasoning(error) && (
              <button className="status-icon" onClick={() => void retryWithReasoning()}>
                {failedRef.current ? "Turn reasoning on and send again" : "Turn reasoning on"}
              </button>
            )}
          </span>
        )}
        <span className="app-version">
          v{__APP_VERSION__}
          {import.meta.env.DEV && (
            <span className="dev-tag" title="Development build — not a release">
              dev
            </span>
          )}
          {import.meta.env.VITE_BUILD_TAG === "rust" && (
            <span className="rust-tag" title="Built from the rust branch — see start.bat">
              rust
            </span>
          )}
        </span>
      </div>
    </main>
  );
}

/**
 * Read, in the conversations rail's head, where the folder's name is.
 *
 * It reads the conversations listed right under it, so it sits with them
 * rather than in the top bar a screen away. Running, it shows how far the
 * queue has got and takes you to the waiting page, which is where a read is
 * now stopped — a stop is a decision, and it was on the same button as the
 * one you press to start, one slip away from throwing away a read in flight.
 *
 * It keeps its own copy of the progress, because that is the part that moves
 * twice a second: held in the app's own state, every tick of a byte counter
 * drew the whole window again, and the app crawled for as long as a digest
 * ran.
 */
const ReadButton = memo(function ReadButton({
  folderUnread,
  pending,
  busy,
  running,
  onOpen,
}: {
  folderUnread: number;
  pending: number;
  busy: boolean;
  /** What the app knows, so the button is right before its first event. */
  running: boolean;
  onOpen: () => void;
}) {
  const [prog, setProg] = useState<ExtractionProgress | null>(null);
  useEffect(() => {
    void extractionProgress().then(setProg).catch(() => {});
    const p = onExtractionProgress(setProg);
    return () => {
      void p.then((un) => un());
    };
  }, []);
  const r = prog?.running ?? null;
  const live = r !== null || (running && prog === null);
  /**
   * How much of the queue is behind us.
   *
   * Conversations finished, and nothing else. It used to add a quarter for
   * each phase of the one in progress, which put the bar at 25% for the whole
   * of a two-minute read and then jumped — a number that moves when nothing
   * happened and sits still while everything does. How long one takes is not
   * knowable in advance; how many are left is exact.
   */
  const pct = r && r.total > 0 ? Math.round((Math.max(0, r.index - 1) / r.total) * 100) : null;
  return (
    <button
      className={live ? "digest-btn running" : "digest-btn"}
      disabled={busy}
      data-tip={
        live
          ? "See what is being read — and stop it there"
          : folderUnread === 0 && pending > 0
            ? `Nothing waiting here — ${pending} waiting in other folders`
            : "Read the conversations waiting here for ideas"
      }
      // Reading is confirmed on the waiting page before a model spends
      // minutes on it, and stopped from the same page once it has.
      onClick={onOpen}
    >
      {live ? (
        <>
          <span className="digest-label">
            {r && r.total > 1 && `${r.index} of ${r.total} · `}
            {prog?.stopping
              ? "stopping…"
              : r
                ? (pace(r) ?? PHASE_WORD[r.phase] ?? r.phase)
                : "reading"}
          </span>
          <span className="digest-hover">Open</span>
          {pct !== null && <span className="digest-fill" style={{ width: `${pct}%` }} />}
        </>
      ) : (
        // The count is this folder's. The queue reads every folder, but a
        // number beside this folder's name reads as this folder's backlog.
        <span className="digest-label">
          {folderUnread > 0 ? `Read (${folderUnread})` : "Read"}
        </span>
      )}
    </button>
  );
});
