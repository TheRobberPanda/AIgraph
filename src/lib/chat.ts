import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { forgetCategory } from "./categories";

export type Role = "user" | "assistant";
export type LocalKind =
  | "ollama"
  | "lmstudio"
  | "embedded"
  | "anthropic"
  | "claudecli"
  | "codex"
  | "geminicli"
  | "openrouter";

export interface Turn {
  role: Role;
  content: string;
  /** How long the reply took, on replies written in this window. */
  timing?: ReplyTiming;
  /** Written with no model to answer it, and waiting for one. Only on screen
   *  (and in local storage) — the backend has not seen it yet. */
  queued?: boolean;
  /** Every answer this turn has had, and which is on screen — see `lib/forks`.
   *  The slot at `variant` is stale: the turn itself holds that one. */
  variants?: import("./forks").Variant[];
  variant?: number;
}

/** Where the time went for one reply — see `ReplyTiming` in commands.rs. */
export interface ReplyTiming {
  recall_ms: number | null;
  recall_titles: number;
  recall_considered: number;
  recall_ranked: boolean;
  system_chars: number;
  first_token_ms: number | null;
  first_content_ms: number | null;
  total_ms: number;
  reply_chars: number;
}

function secs(ms: number): string {
  return ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`;
}

/** One line for under a reply. */
export function timingLine(t: ReplyTiming): string {
  const parts: string[] = [];
  if (t.recall_ms !== null) {
    const of = t.recall_considered > t.recall_titles ? ` of ${t.recall_considered}` : "";
    const how = t.recall_ranked ? ", by relevance" : "";
    parts.push(`recall ${secs(t.recall_ms)} (${t.recall_titles}${of} titles${how})`);
  } else if (t.recall_titles > 0) {
    parts.push(`${t.recall_titles} recall titles`);
  }
  // Roughly four characters a token — near enough to see what a prompt costs.
  parts.push(`prompt ~${Math.round(t.system_chars / 4)} tok`);
  if (t.first_token_ms !== null) parts.push(`first token ${secs(t.first_token_ms)}`);
  if (t.first_content_ms !== null && t.first_token_ms !== null && t.first_content_ms > t.first_token_ms) {
    parts.push(`thinking ${secs(t.first_content_ms - t.first_token_ms)}`);
  }
  const writingFrom = (t.recall_ms ?? 0) + (t.first_content_ms ?? t.first_token_ms ?? 0);
  const writing = Math.max(0, t.total_ms - writingFrom);
  if (t.first_content_ms !== null) {
    const rate = writing > 0 ? ` · ~${Math.round(t.reply_chars / 4 / (writing / 1000))} tok/s` : "";
    parts.push(`writing ${secs(writing)}${rate}`);
  }
  parts.push(`total ${secs(t.total_ms)}`);
  return parts.join(" · ");
}

export interface ModelInfo {
  id: string;
  /** null when the server doesn't report load state (Ollama, remote APIs). */
  loaded: boolean | null;
  kind: "chat" | "embedding";
  /** What the server says about the weights. Each server fills a different part. */
  details?: ModelDetails;
}

export interface ModelDetails {
  /** Bytes on disk. */
  size: number | null;
  /** "8B", "70.6B". */
  params: string | null;
  /** "Q4_K_M", "4bit". */
  quant: string | null;
  /** Longest context the weights support, in tokens. */
  context: number | null;
  family: string | null;
  /** "gguf", "mlx". */
  format: string | null;
  vision: boolean;
}

export interface Detected {
  kind: LocalKind;
  host: string;
  models: ModelInfo[];
}

export interface Selected {
  kind: LocalKind;
  label: string;
  model: string;
}

export interface Startup {
  servers: Detected[];
  selected: Selected | null;
}

/** Probe for local model servers; auto-selects when there's no real choice. */
/** Which local servers answer right now, without picking one. */
export function detectLocal(): Promise<Detected[]> {
  return invoke<Detected[]>("detect_local");
}

export function startup(): Promise<Startup> {
  return invoke<Startup>("startup");
}

export function selectProvider(
  kind: LocalKind,
  host: string,
  model: string,
): Promise<Selected> {
  return invoke<Selected>("select_provider", { kind, host, model });
}

export interface SentReply {
  reply: string;
  timing: ReplyTiming;
  /** The model would not answer with reasoning off, so the backend switched
   *  the setting on and asked again. Missing from an older backend. */
  reasoning_on?: boolean;
  /** A working name and category for the live conversation, if just settled. */
  title?: string;
  category?: string;
}

/** A working name and category the backend settled for the live conversation. */
export interface SessionAnnotation {
  title?: string;
  category?: string;
}

/**
 * Send a message and stream the reply.
 *
 * Reasoning models emit their scratchpad on a separate channel. It's surfaced so
 * the screen isn't frozen while the model thinks, but it is never part of the
 * reply and never reaches the archived transcript.
 */
export async function sendMessage(
  text: string,
  onContent: (chunk: string) => void,
  onReasoning: (chunk: string) => void,
): Promise<SentReply> {
  const unlisten: UnlistenFn[] = [
    await listen<{ text: string }>("chat:token", (e) => onContent(e.payload.text)),
    await listen<{ text: string }>("chat:reasoning", (e) => onReasoning(e.payload.text)),
  ];
  try {
    return await invoke<SentReply>("send_message", { text });
  } finally {
    // Leaking these would cross-wire the next message's tokens into this turn.
    unlisten.forEach((u) => u());
  }
}

/**
 * Whether a failure is the model refusing to answer with reasoning off.
 *
 * Some models behind OpenRouter cannot think less than they do — "Reasoning is
 * mandatory for this endpoint and cannot be disabled." The fix is one setting,
 * so the error offers it rather than sending anyone to find it.
 */
export const REASONING_REFUSED =
  "This model will not answer with reasoning switched off.";

export function wantsReasoning(error: string): boolean {
  return (
    /reasoning/i.test(error) &&
    /mandatory|cannot be disabled|must be enabled|is required|required for this/i.test(error)
  );
}

/** Keep what is typed and not yet sent, on disk. */
export function saveDraft(text: string): Promise<void> {
  return invoke("save_draft", { text });
}

export function loadDraft(): Promise<string> {
  return invoke<string>("load_draft");
}

/** A conversation the last run left unfiled and this launch filed, if any. */
export function recoveredSession(): Promise<number | null> {
  return invoke<number | null>("recovered_session");
}

/** Where every conversation is kept, when the last run closed unexpectedly. */
export interface StartupCrash {
  folder: string;
}

/** The last run closed without shutting down, once, or null if it did not. */
export function startupCrash(): Promise<StartupCrash | null> {
  return invoke<StartupCrash | null>("startup_crash");
}

/** Remove one turn from the conversation still being had. */
export function deleteTurn(index: number): Promise<void> {
  return invoke("delete_turn", { index });
}

/** Rewind to before a turn, dropping it and everything said after it. */
export function rewindConversation(index: number): Promise<void> {
  return invoke("rewind_conversation", { index });
}

/** Answer one unanswered message, keeping everything said after it. */
export function answerTurn(index: number, text: string): Promise<SentReply> {
  return invoke<SentReply>("answer_turn", { index, text });
}

export type EndReason = "done" | "idle" | "app_closing";

export interface Archived {
  session_id: number;
  reason: EndReason;
  turn_count: number;
}

export interface SessionSummary {
  id: number;
  started_at: string;
  ended_at: string | null;
  md_path: string | null;
  model: string;
  extract_state: string;
  turn_count: number;
  idea_count: number;
  tags: string[];
  opening: string;
  title: string;
  /** The conversation's category, set while it was had and re-told by the
   *  digest. Shown small inside the title. One word. */
  category: string;
  /** The read's retrieval labels for what is concretely in the conversation —
   *  at most two words each, for the model to find ideas with. Shown only in
   *  the conversation's own file, on demand. */
  subtags: string[];
  /** The conversation's identity, given once and never changed by anything:
   *  renaming, recategorising or reading it again cannot cut what it recalled
   *  loose from it. Not used by the interface yet; bookkeeping only. */
  uid: string;
  archived: boolean;
  folder_id: number;
  /** When the conversation was last picked back up in the chat. Null until it
   *  has been opened since this was recorded; the rail's recent list reads it
   *  when it is asked to take recency from the conversation rather than a list
   *  beside it. */
  last_opened_at: string | null;
  /** Waiting to be read again. It keeps its ideas and its read state — a
   *  re-read is not an unread conversation. */
  reread_queued: boolean;
  /** Turns the last read covered; fewer than `turn_count` once continued. */
  digested_turns: number;
  /** Characters said across every turn. */
  text_chars: number;
}

/** Archive the current session and clear the stream. Returns null if nothing was said. */
export function endSession(reason: EndReason = "done"): Promise<Archived | null> {
  return invoke<Archived | null>("end_session", { reason });
}

/** Conversations in one folder, or every folder when null. */
export function listSessions(folder?: number | null): Promise<SessionSummary[]> {
  return invoke<SessionSummary[]>("list_sessions", { folder: folder ?? null });
}

const SESSIONS_EVENT = "aigraph:sessions";

/** Tells every open list that a conversation changed, whoever changed it — the
 *  rail, the graph, the helper, the trash. */
function sessionsChanged<T>(p: Promise<T>): Promise<T> {
  return p.then((v) => {
    window.dispatchEvent(new Event(SESSIONS_EVENT));
    return v;
  });
}

export function onSessionsChanged(f: () => void): () => void {
  window.addEventListener(SESSIONS_EVENT, f);
  return () => window.removeEventListener(SESSIONS_EVENT, f);
}

export function renameSession(sessionId: number, title: string): Promise<void> {
  return sessionsChanged(invoke("rename_session", { sessionId, title }));
}

export function setSessionArchived(sessionId: number, archived: boolean): Promise<void> {
  return sessionsChanged(invoke("set_session_archived", { sessionId, archived }));
}

/** Give a conversation its category by hand, from the rail's picker. Empty
 *  clears it. */
export function setSessionCategory(sessionId: number, category: string): Promise<void> {
  return sessionsChanged(invoke("set_session_category", { sessionId, category }));
}

export type CategoryMeta = { name: string; kind: string; hint: string };

export type CategoryKinds = {
  kinds: [string, string][];
  custom: CategoryMeta[];
  /** The defaults, with their fixed kind and line. */
  defaults: CategoryMeta[];
  /** Defaults the person hid. */
  hidden: string[];
  /** How many conversations wear each category. */
  usage: [string, number][];
};

/** The kinds a category can sit under (name, line), the categories the person
 *  added with theirs, the defaults, which of those are hidden, and how many
 *  conversations wear each. */
export function categoryKinds(): Promise<CategoryKinds> {
  return invoke("category_kinds");
}

/** Rename a category the person added, on every conversation wearing it. */
export function renameCategory(from: string, to: string): Promise<number> {
  return sessionsChanged(invoke("rename_category", { from, to }));
}

/** Delete a category from every conversation; a default is hidden instead. */
export function deleteCategory(name: string): Promise<number> {
  return sessionsChanged(invoke("delete_category", { name }));
}

/** Bring every hidden default back. */
export function resetDefaultCategories(): Promise<void> {
  return invoke("reset_default_categories");
}

/** Say which kind a category the person added sits under, and what it holds. */
export function setCategoryMeta(name: string, kind: string, hint: string): Promise<void> {
  return invoke("set_category_meta", { name, kind, hint });
}

/** The model's read of a category about to be added: its kind, a line for it,
 *  whether it is really a subject, and an existing one it copies. */
export function suggestCategoryMeta(name: string): Promise<{
  kind: string | null;
  hint: string | null;
  topic: boolean;
  close: string | null;
}> {
  return invoke("suggest_category_meta", { name });
}

/** Remember that a conversation was picked back up, so the store knows when it
 *  was last opened. Fired alongside the local recents list, so either way the
 *  rail shows recency has data behind it. */
export function markSessionOpened(sessionId: number): Promise<void> {
  return sessionsChanged(invoke("mark_session_opened", { sessionId }));
}

export function deleteSession(sessionId: number): Promise<void> {
  return sessionsChanged(invoke("delete_session", { sessionId })).then(() => {
    // The conversation leaves the store, so its category leaves the cache with
    // it. The store keeps the category in the bin snapshot, so a restore is
    // re-seeded by `seedFrom`.
    forgetCategory(sessionId);
  });
}

/** Fires when a session is archived — including by idle timeout, with no user action. */
export function onArchived(cb: (a: Archived) => void): Promise<UnlistenFn> {
  return listen<Archived>("session:archived", (e) => cb(e.payload));
}

/** The live conversation's working title and subject, as it is being had. */
export function onSessionAnnotation(
  cb: (a: SessionAnnotation) => void,
): Promise<UnlistenFn> {
  return listen<SessionAnnotation>("session:annotation", (e) => cb(e.payload));
}


/**
 * Pick an archived conversation back up as the live one.
 *
 * Anything currently being said is filed first. Returns how many turns were
 * loaded back in.
 */
export function continueSession(sessionId: number): Promise<number> {
  return invoke<number>("continue_session", { sessionId });
}
