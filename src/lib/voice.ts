/**
 * Speaking replies aloud, and letting a reply open part of the app.
 *
 * Two voices. The machine's own is the default and the fallback: it needs no
 * download and it uses whatever voice and rate is already configured, which for
 * anyone who relies on speech is usually what they have already tuned. The
 * downloaded one sounds better and is synthesised in the backend.
 */

import { speakNeural, voiceStatus, warmVoice } from "./settings";

/**
 * Whether the downloaded voice is on disk, so a call can use it — and, if it
 * is, load it now rather than in front of the first sentence of the answer.
 */
export function downloadedVoiceReady(): Promise<boolean> {
  return voiceStatus()
    .then((s) => {
      if (s.installed) void warmVoice().catch(() => {});
      return s.installed;
    })
    .catch(() => false);
}

export type OpenTarget = "map" | "ideas" | "conversations";

/** Where a reply asked the app to go, and the reply with the marker removed. */
export interface Parsed {
  open: OpenTarget | null;
  text: string;
}

const MARKER = /^\s*\[\[open:(map|ideas|conversations)\]\]\s*/i;
/** The marker, wherever it sits. The instructions say a marker opens the
 *  reply, but a model that remembered the instruction a paragraph late put it
 *  at the head of the next paragraph instead — and the app's own plumbing
 *  typed itself out in the middle of an answer that had already begun. */
const ANY_MARKER = /\[\[open:(map|ideas|conversations)\]\]/gi;

/**
 * Pull a navigation marker off the front of a reply.
 *
 * The marker is stripped before anything is displayed or archived, so the
 * transcript keeps what was actually said and not the app's own plumbing. A
 * marker that arrived late — at the start of a following paragraph rather
 * than the start of the reply — still means "open this", so it is acted on
 * and removed too. Only a marker standing at a line's start counts: the
 * brackets in the middle of a sentence are something the model was saying,
 * and saying it is allowed.
 */
export function parseReply(text: string): Parsed {
  const m = text.match(MARKER);
  let open: OpenTarget | null = m ? (m[1].toLowerCase() as OpenTarget) : null;
  let rest = m ? text.slice(m[0].length) : text;
  for (const later of rest.matchAll(ANY_MARKER)) {
    if (open === null) open = later[1].toLowerCase() as OpenTarget;
  }
  rest = rest.replace(/^\[\[open:(map|ideas|conversations)\]\]/gim, "");
  return { open, text: rest };
}

const OPENERS = ["[[open:map]]", "[[open:ideas]]", "[[open:conversations]]"];

/**
 * A reply as it should look on screen while it is still arriving.
 *
 * `parseReply` can only run once the whole answer is back, so until then the
 * marker was on the screen — the app's own plumbing typed out a character at a
 * time in front of somebody who had just asked to see their map. Worse while
 * it is half-arrived: `[[open:conv` is not even the plumbing, it is a
 * fragment of it.
 *
 * So complete markers go, wherever they landed, and anything that is still
 * only a *fragment* of a marker — at the head of the reply, or starting a
 * line the way the instructions ask — shows as nothing. It either completes
 * and is dropped, or it turns out to be something that was actually said and
 * appears whole on the next chunk.
 */
export function visibleReply(text: string): string {
  const stripped = text.replace(ANY_MARKER, " ");
  const lower = stripped.toLowerCase();
  // The head of the reply first: a marker being typed there is mid-word, and
  // every fragment of it is hidden rather than shown growing.
  const head = lower.replace(/^\s+/, "");
  for (const opener of OPENERS) {
    if (opener.startsWith(head) && head.length > 0) return "";
  }
  // Then a half-arrived marker opening any later paragraph.
  const at = lower.lastIndexOf("[[open");
  if (at !== -1 && atLineStart(stripped, at)) {
    const tail = lower.slice(at);
    if (OPENERS.some((o) => o.startsWith(tail))) return stripped.slice(0, at);
  }
  return stripped;
}

/** Whether the text at `at` opens a line — the one place a marker may
 *  genuinely be arriving, and so worth hiding while it is only a fragment. */
function atLineStart(text: string, at: number): boolean {
  return at === 0 || /\n\s*$/.test(text.slice(0, at));
}

/** Strip markdown that has no spoken equivalent, so it isn't read out. */
function forSpeech(text: string): string {
  return text
    .replace(MARKER, "")
    .replace(/\[\[\s*recall\s*:\s*\d+\s*\]\]/gi, "")
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/[*_`#>]/g, "")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/\s+/g, " ")
    .trim();
}

let current: SpeechSynthesisUtterance | null = null;

/**
 * Sentences waiting to be spoken, and whether one is being spoken now.
 *
 * A reply is generated at twenty-odd tokens a second, so waiting for all of it
 * before saying any of it is several seconds of silence at the exact moment a
 * call feels broken. Spoken a sentence at a time as they arrive, the wait is
 * the first sentence rather than the whole answer — and speech is slower than
 * generation, so after the first one the queue is never the thing you are
 * waiting for.
 */
const queue: string[] = [];
let draining = false;
/** Told when speech starts and stops, so a "stop talking" button can appear
 *  only while there is something to stop. */
const listeners = new Set<(on: boolean) => void>();

export function onSpeakingChange(cb: (on: boolean) => void): () => void {
  listeners.add(cb);
  cb(draining);
  return () => listeners.delete(cb);
}

function announce(on: boolean) {
  for (const cb of listeners) cb(on);
}
/** Bumped on stop, so a drain in flight knows it has been cancelled. */
let generation = 0;

/** Split off whatever complete sentences are at the front of a growing text. */
export function takeSentences(buffer: string): { spoken: string[]; rest: string } {
  const spoken: string[] = [];
  let rest = buffer;
  // A sentence ends at .?!… or a newline, followed by space or end. Decimals
  // and abbreviations get through occasionally; the cost of that is a pause in
  // the wrong place, against seconds of silence for the alternative.
  const end = /([.!?\u2026]+["')\]]?\s|\n+)/;
  for (;;) {
    const m = rest.match(end);
    if (!m || m.index === undefined) break;
    const cut = m.index + m[0].length;
    const piece = rest.slice(0, cut).trim();
    rest = rest.slice(cut);
    if (piece) spoken.push(piece);
  }
  return { spoken, rest };
}

/** Say one piece now, or as soon as whatever is being said finishes. */
export function speakNext(text: string, neural = false): void {
  const said = forSpeech(text);
  if (!said) return;
  remember(said);
  queue.push(said);
  if (!draining) void drain(neural);
}

async function drain(neural: boolean) {
  draining = true;
  announce(true);
  const mine = generation;
  while (queue.length && generation === mine) {
    const next = queue.shift()!;
    try {
      if (neural) await speakNeural(next);
      else await sayWithSystemVoice(next);
    } catch {
      // A voice that fails should not take the rest of the answer with it:
      // each one falls back to the other.
      if (generation !== mine) break;
      try {
        if (neural) await sayWithSystemVoice(next);
        else await speakNeural(next);
      } catch {
        /* nothing left to fall back to */
      }
    }
  }
  // Only if this drain is still the live one: a stop bumps `generation` and a
  // new drain may already have started, and clearing its flag would let a
  // third run alongside it.
  if (generation === mine) {
    draining = false;
    lastSpokeAt = performance.now();
    announce(false);
  }
}

/**
 * Resolves when the utterance has finished, so the queue paces itself.
 *
 * Rejects when the machine's voice never starts. WebKitGTK exposes
 * `speechSynthesis` even where nothing behind it can make a sound, and an
 * utterance there neither ends nor errors: the queue waited on it forever and
 * a call answered in silence. Rejecting hands the sentence to the downloaded
 * voice instead.
 */
function sayWithSystemVoice(said: string, onStart?: () => void): Promise<void> {
  return new Promise((resolve, reject) => {
    const synth = window.speechSynthesis;
    if (!synth) return reject(new Error("no system voice"));
    const u = new SpeechSynthesisUtterance(said);
    current = u;
    let started = false;
    const noStart = window.setTimeout(() => {
      if (started) return;
      synth.cancel();
      reject(new Error("the system voice did not start"));
    }, 2500);
    u.onstart = () => {
      started = true;
      onStart?.();
    };
    u.onend = () => {
      window.clearTimeout(noStart);
      if (current === u) current = null;
      resolve();
    };
    u.onerror = () => {
      window.clearTimeout(noStart);
      if (started) resolve();
      else reject(new Error("the system voice failed"));
    };
    synth.speak(u);
  });
}

/**
 * What has been read out lately, to recognise it coming back in.
 *
 * Without echo cancellation the microphone hears the speakers. The voice
 * detector took the reply's own voice for someone talking over it, stopped
 * the reading a word in and threw the answer away; and the transcriber, left
 * alone, would have sent the reply back to the model as the next question.
 */
let spokenLately = "";
/** When the last piece finished, since the tail of it is still in the room. */
let lastSpokeAt = 0;

function remember(said: string) {
  spokenLately = `${spokenLately} ${said}`.slice(-2000);
}

function words(text: string): string[] {
  return text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s']/gu, " ")
    .split(/\s+/)
    .filter(Boolean);
}

/**
 * Whether a phrase that was just heard is the app's own voice.
 *
 * Only while speaking or just after. Most of its words appearing in what was
 * read counts, rather than an exact match, because transcription of speech
 * played through a speaker is never word-perfect.
 */
export function isEcho(heard: string): boolean {
  if (!draining && performance.now() - lastSpokeAt > 1500) return false;
  const said = new Set(words(spokenLately));
  const h = words(heard);
  if (h.length === 0) return true;
  const hits = h.filter((w) => said.has(w)).length;
  return hits / h.length >= 0.6;
}

/**
 * Read a reply out. Any reply already being spoken is cut off first.
 *
 * The downloaded voice falls back to the system one on any failure — a missing
 * voice file or no audio device should cost the neural quality, not the
 * speech.
 */
export async function speak(text: string, neural = false): Promise<"done" | "no-voice"> {
  const said = forSpeech(text);
  if (!said) return "done";
  stopSpeaking();
  remember(said);
  const mine = generation;
  const live = () => generation === mine;
  let started = false;
  const begin = () => {
    if (!live()) return;
    started = true;
    announce(true);
  };
  // Loading the downloaded voice takes a few seconds the first time, so
  // "speaking" is only announced once it is ready — until then the button
  // shows it is loading.
  const downloaded = async () => {
    await warmVoice();
    if (!live()) return;
    begin();
    await speakNeural(said);
  };
  const system = () => sayWithSystemVoice(said, begin);
  try {
    await (neural ? downloaded() : system());
  } catch {
    if (live() && !started) {
      try {
        await (neural ? system() : downloaded());
      } catch {
        /* nothing left to fall back to */
      }
    }
  }
  if (!live()) return "done";
  lastSpokeAt = performance.now();
  announce(false);
  return started ? "done" : "no-voice";
}

export function stopSpeaking(): void {
  generation += 1;
  queue.length = 0;
  window.speechSynthesis?.cancel();
  current = null;
  draining = false;
  announce(false);
}

/** Whether this machine can speak at all — the setting is hidden if not. */
export function canSpeak(): boolean {
  return typeof window !== "undefined" && !!window.speechSynthesis;
}
