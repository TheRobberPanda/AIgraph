import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface Evidence {
  id: number;
  session_id: number;
  turn_id: number;
  quote: string;
  start_byte: number;
  end_byte: number;
  /** Found via the normalized fallback rather than an exact match. */
  normalized: boolean;
  /** The quote appears more than once; the first occurrence was taken. */
  ambiguous: boolean;
}

export interface Idea {
  id: number;
  claim: string;
  /** A short, glanceable name, written from context rather than sliced from the claim. */
  title: string;
  /** The idea's tag — coloured the same way on the map and in lists. May span
   *  several words. */
  tag: string;
  evidence: Evidence[];
  /** What settling a contradiction added beside this claim. */
  addenda: Addendum[];
}

/**
 * A note kept beside a claim rather than written over it.
 *
 * Settling a contradiction leaves one of these: a reword, said about this
 * claim alone, or the statement that made this claim and the one it clashed
 * with both stand. The claim itself is never touched, so its quote still
 * matches what was said.
 */
export interface Addendum {
  id: number;
  text: string;
  kind: "reword" | "resolution";
  /** The other side of the contradiction it came from, while that still exists. */
  other_claim: string | null;
}

export interface Diagnostics {
  ideas: number;
  rejected: number;
  drop_rate: number;
  normalized: number;
  sessions_extracted: number;
  sessions_pending: number;
  by_reason: [string, number][];
}

/** Ideas from conversations in one folder, or every folder when null. */
export function listIdeas(folder?: number | null): Promise<Idea[]> {
  return invoke<Idea[]>("ideas", { folder: folder ?? null });
}

export function getDiagnostics(): Promise<Diagnostics> {
  return invoke<Diagnostics>("diagnostics");
}

export function extractSession(sessionId: number): Promise<number> {
  return invoke<number>("extract_session", { sessionId });
}

/** Fires when extraction finishes and the idea set has changed. */
/** Called at once for a lone change, then at most every `IDEAS_CHANGED_GAP_MS`
 *  while more keep coming. Extraction fires this many times a second, and
 *  every panel listening reloads everything it shows each time. */
const IDEAS_CHANGED_GAP_MS = 250;

export function onIdeasChanged(cb: () => void): Promise<UnlistenFn> {
  let last = 0;
  let timer: number | undefined;
  const run = () => {
    timer = undefined;
    last = performance.now();
    cb();
  };
  return listen("ideas:changed", () => {
    if (timer !== undefined) return;
    const wait = last + IDEAS_CHANGED_GAP_MS - performance.now();
    if (wait <= 0) run();
    else timer = window.setTimeout(run, wait);
  }).then((off) => () => {
    window.clearTimeout(timer);
    off();
  });
}

export type Phase = "asking" | "verifying" | "retrying" | "saving";

export interface RunningExtraction {
  session_id: number;
  phase: Phase;
  /** RFC3339. Elapsed time is derived from this so the display keeps counting. */
  started_at: string;
  /** Which of the queued conversations this is, and how many there were. */
  index: number;
  total: number;
  /** Characters of reply back from the model so far, and how long since the
   *  last of them arrived. Only a streamed read reports these. */
  received: number;
  quiet_ms: number | null;
}

export interface LastExtraction {
  session_id: number;
  ideas: number;
  dropped: number;
  drop_rate: number;
  seconds: number;
  retried: boolean;
  /** What the model measured itself doing, summed over every pass. */
  cost: {
    calls: number;
    read_tokens: number;
    read_ms: number;
    wrote_tokens: number;
    wrote_ms: number;
    /** Tokens in and out as the provider billed them, where it said. */
    usage_in: number;
    usage_out: number;
    /** What the read cost in US dollars — only providers that report a
     *  price (OpenRouter) fill this in. */
    cost_usd: number | null;
  };
  /** Definitions the read found. */
  definitions?: number;
  read_per_second: number | null;
  wrote_per_second: number | null;
  error: string | null;
}

export interface ExtractionProgress {
  running: RunningExtraction | null;
  last: LastExtraction | null;
  pending: number;
  /** A stop was asked for and has not happened yet. Reading stops between
   *  conversations, never inside one, so there is a wait worth explaining. */
  stopping: boolean;
}

export function extractionProgress(): Promise<ExtractionProgress> {
  return invoke<ExtractionProgress>("extraction_progress");
}

/** Start extraction now. Resolves false if a run is already in flight. */
export function extractNow(folder?: number): Promise<boolean> {
  return invoke<boolean>("extract_now", { folder: folder ?? null });
}

export function onExtractionProgress(
  cb: (p: ExtractionProgress) => void,
): Promise<UnlistenFn> {
  return listen<ExtractionProgress>("extraction:progress", (e) => cb(e.payload));
}

/**
 * Whether two snapshots say the same thing to a screen that only shows what a
 * read is doing — not how many characters have come back since.
 *
 * A read in flight re-emits twice a second so a hung one can be told from a
 * working one. Every one of those was a state change, and a state change in
 * the app's root is the whole window drawn again: the app crawled for as long
 * as a digest ran. Screens that show the byte count subscribe as they always
 * did; the rest pass their updates through this and stay still.
 */
export function sameProgressShape(
  a: ExtractionProgress | null,
  b: ExtractionProgress | null,
): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  if (a.pending !== b.pending || a.stopping !== b.stopping) return false;
  if ((a.last?.session_id ?? null) !== (b.last?.session_id ?? null)) return false;
  if ((a.last?.seconds ?? null) !== (b.last?.seconds ?? null)) return false;
  if ((a.last?.error ?? null) !== (b.last?.error ?? null)) return false;
  if ((a.last?.ideas ?? null) !== (b.last?.ideas ?? null)) return false;
  const x = a.running;
  const y = b.running;
  if (!x || !y) return x === y;
  return (
    x.session_id === y.session_id &&
    x.phase === y.phase &&
    x.started_at === y.started_at &&
    x.index === y.index &&
    x.total === y.total
  );
}

/** A setState that ignores snapshots `sameProgressShape` calls unchanged. */
export function keepProgress(
  set: (f: (prev: ExtractionProgress | null) => ExtractionProgress | null) => void,
): (p: ExtractionProgress) => void {
  return (p) => set((prev) => (sameProgressShape(prev, p) ? prev : p));
}

export interface SourceView {
  session_id: number;
  started_at: string;
  before: string;
  highlight: string;
  after: string;
}

/**
 * The archived conversation, split around one quote.
 *
 * The split happens in Rust: its offsets are UTF-8 byte positions, while JS
 * strings index UTF-16 code units. Slicing here instead would highlight the
 * wrong text as soon as a transcript contains an emoji or an accent.
 */
export function sourceView(evidenceId: number): Promise<SourceView> {
  return invoke<SourceView>("source_view", { evidenceId });
}

/** Throw away one conversation's ideas and read it again. */
export function reextractSession(sessionId: number): Promise<unknown> {
  return invoke("reextract_session", { sessionId });
}


/** The conversations waiting to be read, in the order they will be. */
export function pendingSessions(): Promise<import("./chat").SessionSummary[]> {
  return invoke("pending_sessions");
}

/** Conversations put aside before they were read, so they are not lost. */
export function archivedSessions(): Promise<import("./chat").SessionSummary[]> {
  return invoke("archived_sessions");
}

/** An idea a re-read left without evidence. Kept, not shown as a live idea. */
export interface ArchivedIdea {
  id: number;
  title: string;
  claim: string;
  tag: string;
}

/** Ideas that no longer stand on any conversation. Kept, not shown as live. */
export function archivedIdeas(): Promise<ArchivedIdea[]> {
  return invoke("archived_ideas");
}


/** Ask a running digest to stop after the conversation it is on. */
export function stopDigest(): Promise<void> {
  return invoke("stop_digest");
}


/**
 * Settle a contradiction: it stops being drawn and stops being brought up.
 *
 * Kept on record rather than deleted — the pair really was judged
 * incompatible, and without the record it would simply be drawn again.
 */
/** Settle a contradiction, with what makes both stand if it was said. */
export function resolveRelation(relationId: number, note?: string): Promise<void> {
  return invoke("resolve_relation", { relationId, note: note ?? null });
}

/**
 * Why two ideas cannot both stand. The recorded reason when there is one;
 * otherwise the model is asked once and its answer kept on the link.
 */
export function explainContradiction(relationId: number): Promise<string> {
  return invoke<string>("explain_contradiction", { relationId });
}

/**
 * The same explanation asked again, a little more fully. Replaces the one
 * kept on the link, so a reopening window shows the fuller account.
 */
export function deepenContradiction(relationId: number): Promise<string> {
  return invoke<string>("deepen_contradiction", { relationId });
}

/** Take a settled contradiction back, so it can be settled differently. */
export function unresolveRelation(relationId: number): Promise<void> {
  return invoke("unresolve_relation", { relationId });
}

/**
 * Add to a claim instead of rewriting it, and settle the contradiction that
 * prompted it. The claim keeps the words it was said in; what is added shows
 * in brackets after it, everywhere the idea is listed.
 */
export function amendIdea(
  ideaId: number,
  text: string,
  relationId?: number,
): Promise<void> {
  return invoke("amend_idea", { ideaId, text, relationId: relationId ?? null });
}

/** Reword an idea by hand. Kept as a revision, so it can be reverted. */
export function editIdea(ideaId: number, claim: string): Promise<void> {
  return invoke("edit_idea", { ideaId, claim });
}

/** Remove one recorded idea and everything supporting it. */
export function deleteIdea(ideaId: number): Promise<void> {
  return invoke("delete_idea", { ideaId });
}

/** What one of these turns a folder into. */
export type BookFormat = "pdf" | "markdown";

export interface BookWritten {
  path: string;
  ideas: number;
  chapters: number;
  /** Set when the book came out missing something worth mentioning. */
  note: string | null;
}

/**
 * Set this folder's ideas as a book and write it to `path`.
 *
 * The folder is what decides the book — the same scope the map and the ideas
 * list already use — so there is nothing to choose but the shape and where it
 * goes.
 */
export function exportBook(
  folder: number | null,
  path: string,
  format: BookFormat,
): Promise<BookWritten> {
  return invoke<BookWritten>("export_book", { folder, path, format });
}

/** One second of what came back over the wire. Characters, not tokens. */
export interface WireSecond {
  at: number;
  bytes: number;
  content: number;
  reasoning: number;
  pings: number;
}

/** The model request in flight, or the last one. Times are epoch ms. */
export interface WireRequest {
  model: string;
  streamed: boolean;
  prompt_chars: number;
  started_ms: number;
  first_byte_ms: number | null;
  first_token_ms: number | null;
  last_token_ms: number | null;
  bytes: number;
  content: number;
  reasoning: number;
  pings: number;
  outcome: string | null;
  ended_ms: number | null;
  /** The end of what it has written so far — answer and reasoning, kept apart. */
  output: string;
  thinking: string;
  /** Reasoning is on because this model refuses to answer with it off. */
  reasoning_forced: boolean;
}

export interface WireLog {
  now_ms: number;
  seconds: WireSecond[];
  events: { at_ms: number; text: string }[];
  request: WireRequest | null;
}

/** What has come back from the model lately, for the debug log. */
export function wireLog(): Promise<WireLog> {
  return invoke<WireLog>("wire_log");
}

/** A conversation that could not be read, and why. */
export interface Stalled {
  session_id: number;
  title: string;
  error: string;
  state: string;
  /** How long until it is tried again, when a backoff is running. */
  retry_in_minutes: number | null;
  attempts: number;
}

/**
 * Why nothing is happening, when nothing appears to be happening.
 *
 * A digest that has quietly stopped and a digest with nothing to do look the
 * same from outside; this is the difference.
 */
export function extractionTrouble(): Promise<Stalled[]> {
  return invoke<Stalled[]>("extraction_trouble");
}

/**
 * How a read in flight is going, in a few words.
 *
 * Elapsed time alone cannot tell a working read from a hung one — it counts up
 * at the same rate either way. What has actually come back can, so that is
 * what this says when there is anything to say.
 */
export function pace(r: RunningExtraction): string | null {
  if (r.received === 0) return null;
  const back =
    r.received < 1000 ? `${r.received} back` : `${(r.received / 1000).toFixed(1)}k back`;
  // Several seconds of nothing after something is worth naming. Below that it
  // is just the gap between frames, and saying so every time would be noise.
  if (r.quiet_ms !== null && r.quiet_ms > 4000) {
    return `${back}, quiet ${Math.round(r.quiet_ms / 1000)}s`;
  }
  return back;
}
