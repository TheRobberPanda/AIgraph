/**
 * Every talk with Bubik, kept — in their own section of the rail, not in the
 * store with the conversations.
 *
 * Talking to him used to evaporate: the bubble closed and whatever was said in
 * it was gone. Then each talk was filed as an ordinary conversation, set
 * archived to keep it out of the extraction queue — which put a hundred talks
 * with a tree into the same bin the person sorts their real work in. Off the
 * leash is the point of them, so they are not conversations at all any more:
 * the transcript is kept here, shown in the rail under his name, and nothing
 * reads it for ideas.
 *
 * Kept is not the same as findable, though. So when nothing else is using the
 * model, he goes back over the ones he has not looked at yet and says how much
 * each one actually mattered to the person — not how interesting it is, how
 * much of *them* is in it — and that is the order they are offered back in,
 * both in the rail and on the shelf inside his bubble.
 */

import { deleteSession, renameSession } from "./chat";
import { reextractSession } from "./ideas";
import { importConversation } from "./import";
import { getSettings } from "./settings";
import { helperSend, memories, parseReply, type HelperMessage } from "./helper";
import { sessionTurns } from "./sessions";

/** One talk, as it was kept. */
export interface Talk {
  /** Ours, not the store's: these are not conversations. */
  id: number;
  title: string;
  saved_at: string;
  /** The whole transcript. This is the only copy. */
  text: string;
  /** 0–100: how much of the person is in it. Set on a quiet pass, not at save time. */
  rank?: number;
  /** His one line on why, shown under the title. */
  why?: string;
  ranked_at?: string;
  /** Talks filed as archived conversations, before they moved here. */
  session_id?: number;
  /** The conversation it was filed as for the digest to read, once it was. */
  read_as?: number;
}

const KEY = "bubik.talks";

export function talks(): Talk[] {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    if (!Array.isArray(v)) return [];
    return collapse((v as Talk[]).filter((t) => t && typeof t.id === "number" && typeof t.text === "string"));
  } catch {
    return [];
  }
}

/**
 * One talk, once. The bubble files the same talk from several places at once
 * (closing, the window going, standing still), and each could save before the
 * others heard its id — so a talk that is the start of a longer one is an
 * earlier copy of it, not a talk of its own.
 */
function collapse(list: Talk[]): Talk[] {
  const keys = list.map((t) => norm(t.text));
  return list.filter(
    (t, i) =>
      !list.some((o, j) => {
        if (j === i) return false;
        const a = keys[i];
        const b = keys[j];
        // The same talk saved twice, one copy further along — or the same
        // opening, answered again after a failed send or a reworded reply.
        const same = b.startsWith(a) || a.startsWith(b) || (t.title === o.title && a.slice(0, 200) === b.slice(0, 200));
        if (!same) return false;
        // Keep the longer copy; between equals, the later one.
        return b.length > a.length || (b.length === a.length && j > i);
      }),
  );
}

/** Text compared without the whitespace that differs between saves. */
const norm = (s: string) => s.replace(/\s+/g, " ").trim();

/** The kept talk this transcript grew out of, if any. */
function earlierCopy(text: string): Talk | undefined {
  const n = norm(text);
  return talks().find((t) => n.startsWith(norm(t.text)));
}

const EVENT = "aigraph:talks";

function write(list: Talk[]) {
  try {
    // Old records still waiting to be migrated have no text to compare.
    const whole = list.filter((t) => typeof t.text === "string");
    const rest = list.filter((t) => typeof t.text !== "string");
    localStorage.setItem(KEY, JSON.stringify([...rest, ...collapse(whole)].slice(-200)));
  } catch {
    // Nothing else holds these, so a full store loses the talk. Better that
    // than a throw on the way out of a bubble.
  }
  window.dispatchEvent(new Event(EVENT));
}

/** A talk kept, weighed or forgotten: the rail reads them again. */
export function onTalksChanged(f: () => void): () => void {
  window.addEventListener(EVENT, f);
  return () => window.removeEventListener(EVENT, f);
}

/** Raw records, migrated ones included — only this file reads these. */
function stored(): Talk[] {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(v) ? (v as Talk[]).filter(Boolean) : [];
  } catch {
    return [];
  }
}

/**
 * Bring talks filed as archived conversations in here, and let the
 * conversations go.
 *
 * Run once on start-up. A talk whose conversation has already been deleted by
 * hand is dropped: there is nothing left of it to keep.
 */
export async function migrateTalks(): Promise<void> {
  const old = stored().filter((t) => typeof t.text !== "string" && typeof t.session_id === "number");
  if (!old.length) return;
  for (const t of old) {
    const turns = await sessionTurns(t.session_id!).catch(() => []);
    const text = turns
      .map((x) => `${x.role === "assistant" ? "Bubik" : "You"}: ${x.text}`)
      .join("\n\n")
      .trim();
    const list = stored().filter((x) => x.session_id !== t.session_id);
    if (text) {
      write([
        ...list,
        { ...t, id: t.session_id!, text, session_id: undefined },
      ]);
      await deleteSession(t.session_id!).catch(() => {});
    } else {
      write(list);
    }
  }
}

/** Messages the person did not type — results fed back to him — are not talk. */
const spoken = (m: HelperMessage) => !(m.role === "user" && m.content.startsWith("("));

/** What was said in the bubble, as a transcript anything else can read. */
export function transcriptOf(messages: HelperMessage[]): string {
  return messages
    .filter(spoken)
    .map((m) => `${m.role === "assistant" ? "Bubik" : "You"}: ${parseReply(m.content).prose || m.content}`)
    .join("\n\n")
    .trim();
}

/** A name for a talk: what they opened with, cut short. */
function titleOf(messages: HelperMessage[]): string {
  const first = messages.find((m) => m.role === "user" && spoken(m))?.content ?? "";
  const line = first.replace(/\s+/g, " ").trim().slice(0, 60);
  return line ? `Bubik: ${line}` : "A talk with Bubik";
}

/**
 * Keep this bubble's talk, replacing the copy saved earlier in it.
 *
 * A talk grows while it is open, so the earlier copy is overwritten rather
 * than added to. Returns what was kept, or what was there before when there
 * was nothing new worth keeping.
 */
export async function keepTalk(messages: HelperMessage[], previous: Talk | null, force = false): Promise<Talk | null> {
  const text = transcriptOf(messages);
  // One question and one answer is a talk; a greeting on its own is not.
  if (force) {
    if (!text.trim()) return previous;
  } else if (!messages.some((m) => m.role === "user" && spoken(m)) || text.length < 40) return previous;
  if (previous && previous.text === text) return previous;
  const before = previous ?? earlierCopy(text) ?? null;
  if (before && before.text === text) return before;

  const kept: Talk = {
    id: before?.id ?? Date.now(),
    title: titleOf(messages),
    saved_at: new Date().toISOString(),
    text,
    // What he said about the shorter version does not describe this one.
    rank: undefined,
    why: undefined,
  };
  write([...talks().filter((t) => t.id !== kept.id && !text.startsWith(t.text)), kept]);
  return kept;
}

/** Drop a talk. There is no other copy. */
export async function forgetTalk(id: number): Promise<void> {
  write(talks().filter((t) => t.id !== id));
}

/** Talks he has not weighed yet, oldest first — the oldest has waited longest. */
export function unweighed(): Talk[] {
  return talks().filter((t) => typeof t.rank !== "number");
}

/** The kept talks, newest first — the same order the rest of the rail uses.
 *  A rank is only a tiebreak: judged by rank alone, every unweighed talk sank
 *  to the bottom and the list read oldest-first. */
export function byNewest(): Talk[] {
  return talks().sort((a, b) => {
    const byDate = b.saved_at.localeCompare(a.saved_at);
    if (byDate !== 0) return byDate;
    return (b.rank ?? -1) - (a.rank ?? -1);
  });
}

const WEIGH_SYSTEM = `
You are reading back one conversation the person had with you, Bubik, to decide
how much it is worth showing them again later.

Judge it by how much of *them* is in it, not by how interesting it is or how
well you answered. A talk where they said something about their life, their
work, what they want, what is wearing them down, or worked a thought out while
talking — that is high. A talk that was them asking you to do something in the
app, fix a setting, pick a model, or find where a button is — that is low, even
if it went well, and even if it was long.

Answer with one line of JSON and nothing else:
{"rank": 0-100, "why": "one short sentence, plainly, in their language"}

rank 0-25: housekeeping. 26-60: some of them in it. 61-100: they told you
something about themselves, or thought something through here.
why is shown to them under the title, so write it to them, not about them, and
keep it under twelve words.
`.trim();

function parseWeight(reply: string): { rank: number; why: string } | null {
  const m = /\{[\s\S]*\}/.exec(reply);
  if (!m) return null;
  try {
    const v = JSON.parse(m[0]);
    const rank = Number(v.rank);
    if (!Number.isFinite(rank)) return null;
    return {
      rank: Math.max(0, Math.min(100, Math.round(rank))),
      why: typeof v.why === "string" ? v.why.replace(/\s+/g, " ").trim().slice(0, 120) : "",
    };
  } catch {
    return null;
  }
}

/**
 * Weigh one kept talk, with the model that is not doing anything else.
 *
 * Read back from the store rather than from anything held in memory, so a talk
 * saved in an earlier run weighs the same as one saved a minute ago. Returns
 * the talk as it now stands, or null when the model gave nothing usable — it
 * stays unweighed and comes round again.
 */
export async function weighTalk(t: Talk): Promise<Talk | null> {
  const current = talks().find((x) => x.id === t.id);
  if (!current) return null;
  const text = current.text.slice(0, 12_000);
  const known = memories()
    .filter((m) => m.personal)
    .slice(-12)
    .map((m) => `- ${m.text}`)
    .join("\n");
  const system = known ? `${WEIGH_SYSTEM}\n\nWhat you already know about them:\n${known}` : WEIGH_SYSTEM;

  const reply = await helperSend(system, [{ role: "user", content: text }]).catch(() => "");
  const weight = parseWeight(reply);
  if (!weight) return null;

  const now = new Date().toISOString();
  const list = talks().map((x) =>
    x.id === t.id ? { ...x, rank: weight.rank, why: weight.why, ranked_at: now } : x,
  );
  write(list);
  return list.find((x) => x.id === t.id) ?? null;
}

/**
 * When Settings asks for it, hand the talks not yet read to the digest: each
 * is filed as a conversation and queued, once. Left alone otherwise.
 */
export async function fileTalksForDigest(): Promise<void> {
  const s = await getSettings().catch(() => null);
  if (!s?.digest_talks) return;
  for (const t of talks().filter((x) => x.read_as === undefined)) {
    try {
      const id = await importConversation(t.text, false, `bubik/${t.title}`);
      await renameSession(id, t.title).catch(() => {});
      await reextractSession(id).catch(() => {});
      write(stored().map((x) => (x.id === t.id ? { ...x, read_as: id } : x)));
    } catch {
      // Tried again on the next read.
    }
  }
}

/**
 * One talk asked for by name, from its row in the rail: filed as a
 * conversation and queued for the digest, whatever Settings would wait for.
 * Already read, it does nothing — there is a mark in the menu instead.
 */
export async function fileTalkForDigest(t: Talk): Promise<void> {
  if (t.read_as !== undefined) return;
  const id = await importConversation(t.text, false, `bubik/${t.title}`);
  await renameSession(id, t.title).catch(() => {});
  await reextractSession(id).catch(() => {});
  write(stored().map((x) => (x.id === t.id ? { ...x, read_as: id } : x)));
}
