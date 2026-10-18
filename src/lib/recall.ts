/**
 * Pulling recall markers out of a reply.
 *
 * The model is told to end the one sentence that connects to an earlier idea
 * with `[[recall:N]]`, right after its full stop. The marker never reaches the
 * screen, but the sentence in front of it is turned into an inline highlight
 * the UI can show the idea's source on.
 *
 * Only that sentence. Highlighting the whole paragraph it sat in painted
 * everything around the connection as though all of it rested on the old
 * idea, when usually one sentence did.
 *
 * Models follow the shape loosely: `[[Recall: 3]]`, or the marker alone on
 * the line after its paragraph. Both are accepted.
 */

const MARKER = /\[\[\s*recall\s*:\s*(\d+)\s*\]\]/gi;

/**
 * `[633]` in the prose: the model copying the number off the block's
 * `- [633] title` line instead of writing the marker. Not a markdown link, not
 * part of `[[…]]`, and taken with the rest of its sentence, so the marker can
 * go where it was meant to — after the full stop.
 */
const BARE = /\s?(?<!\[)\[(\d+)\](?![(\]])([^.!?…\n]*[.!?…]?)/g;

/** Turn every bare `[N]` into the marker it should have been. */
function normalise(text: string): string {
  return text.replace(BARE, (_, id: string, rest: string) => `${rest}[[recall:${id}]]`);
}

/** The scheme the highlight travels under through the markdown renderer. */
export const RECALL_SCHEME = "recall:";

/**
 * Drop a marker still arriving at the very end of a streamed reply, so
 * `[[reca` is not typed out and then snatched away a token later.
 */
function dropPartial(text: string): string {
  let at = text.lastIndexOf("[");
  if (at === -1) return text;
  if (at > 0 && text[at - 1] === "[") at -= 1;
  const tail = text.slice(at).toLowerCase().replace(/\s+/g, "");
  const partial =
    "[[recall:".startsWith(tail) || /^\[\[recall:\d+\]?$/.test(tail) || /^\[\d+$/.test(tail);
  return partial ? text.slice(0, at) : text;
}

/** Whether `at` sits inside an emphasis or code run still open at that point. */
function insideInline(body: string, at: number): boolean {
  const prefix = body.slice(0, at);
  const odd = (re: RegExp) => (prefix.match(re) ?? []).length % 2 === 1;
  return odd(/\*\*/g) || odd(/(?<!\*)\*(?!\*)/g) || odd(/`/g);
}

/** Where the sentence ending at the end of `body` begins. */
function sentenceStart(body: string): number {
  // From the character before the closing punctuation, back to the previous
  // sentence end or line break. A full stop inside an emphasis run is not a
  // sentence end: an idea's title is set in bold and often holds two sentences
  // of its own, and cutting at one left an unclosed `**` the wrapper refused.
  for (let j = body.length - 2; j >= 0; j--) {
    if (body[j] === "\n") return j + 1;
    if (/[.!?…]/.test(body[j]) && /\s/.test(body[j + 1] ?? "") && !insideInline(body, j + 1)) {
      return j + 1;
    }
  }
  return 0;
}

/**
 * Whether a span can be wrapped in a link without breaking the markdown
 * around it — an emphasis or code run opened outside it and closed inside,
 * or a link of its own.
 */
function wrappable(span: string): boolean {
  if (/[[\]]/.test(span)) return false;
  const count = (re: RegExp) => (span.match(re) ?? []).length;
  return count(/\*\*/g) % 2 === 0 && count(/`/g) % 2 === 0 && count(/(?<!\*)\*(?!\*)/g) % 2 === 0;
}

/**
 * Rewrite a reply so each marked sentence becomes `[sentence](recall:N)`, and
 * every marker is gone.
 *
 * A link, because it is the one inline span markdown already has: the
 * renderer then hands it to a component that draws the highlight, and the
 * rest of the reply — lists, emphasis, headings — renders exactly as it would
 * without recall in it.
 */
export function markRecall(text: string): string {
  const src = normalise(dropPartial(text));
  let out = "";
  let from = 0;
  for (const m of src.matchAll(MARKER)) {
    const seg = src.slice(from, m.index);
    from = (m.index ?? 0) + m[0].length;
    const body = seg.replace(/\s+$/, "");
    const trailing = seg.slice(body.length);
    let start = sentenceStart(body);
    // A list bullet, a heading mark or a quote mark belongs to the line, not
    // to the sentence.
    const lead = body.slice(start).match(/^\s*(?:(?:[-*+]|\d+[.)]|#{1,6}|>)\s+)*/);
    start += lead ? lead[0].length : 0;
    const sentence = body.slice(start);
    if (sentence.trim() && wrappable(sentence)) {
      out += body.slice(0, start) + `[${sentence}](${RECALL_SCHEME}${m[1]})` + trailing;
    } else {
      out += seg;
    }
  }
  return out + src.slice(from);
}

/**
 * The marked sentences on their own, with the idea each draws on — for a
 * place that shows a reply's short version, where the sentences themselves
 * are not on screen to highlight.
 */
export function recallSentences(text: string): { ideaId: number; sentence: string }[] {
  const out: { ideaId: number; sentence: string }[] = [];
  for (const m of markRecall(withKeptMarkers(text)).matchAll(/\[([^\]]+)\]\(recall:(\d+)\)/g)) {
    const sentence = m[1].replace(/\*\*|__|`/g, "").trim();
    if (sentence) out.push({ ideaId: Number(m[2]), sentence });
  }
  return out;
}

/** A reply with every marker removed, for anywhere that cannot highlight. */
export function stripRecall(text: string): string {
  return normalise(dropPartial(text)).replace(MARKER, "");
}

/**
 * Replies are stored with their markers taken out (see `strip_markers` in
 * chat/mod.rs), so a conversation opened again came back with no highlights.
 * The marked text is kept here, keyed by what the stored text will look like,
 * and put back when that text is shown again.
 */
const KEPT_KEY = "aigraph:recall-marked";
const KEPT_MAX = 400;

function keyOf(text: string): string {
  return stripRecall(text)
    .replace(/\[\[\s*open\s*:[^\]]*\]\]/gi, "")
    .replace(/\s+/g, "");
}

let kept: Map<string, string> | null = null;

function keptReplies(): Map<string, string> {
  if (kept) return kept;
  kept = new Map();
  try {
    const raw = localStorage.getItem(KEPT_KEY);
    if (raw) kept = new Map(JSON.parse(raw) as [string, string][]);
  } catch {
    // Nothing kept, or storage unavailable: highlights just won't come back.
  }
  return kept;
}

/** The reply with its markers, if it had any — remembering or restoring them. */
export function withKeptMarkers(text: string): string {
  const map = keptReplies();
  const marked = MARKER.test(text) || BARE.test(text);
  MARKER.lastIndex = 0;
  BARE.lastIndex = 0;
  if (!marked) return map.get(keyOf(text)) ?? text;
  const key = keyOf(text);
  if (map.get(key) !== text) {
    // Mid-stream the reply grows a token at a time: the version before this
    // one is a prefix of it, and goes.
    const last = [...map.keys()].pop();
    if (last && key.startsWith(last)) map.delete(last);
    map.delete(key);
    map.set(key, text);
    while (map.size > KEPT_MAX) map.delete(map.keys().next().value as string);
    try {
      localStorage.setItem(KEPT_KEY, JSON.stringify([...map]));
    } catch {
      // Full or unavailable.
    }
  }
  return text;
}

/**
 * Put back marks the model left out.
 *
 * It is told to name the idea in bold and mark the sentence, and sometimes
 * does only the first: the titles showed with nothing highlighted. A sentence
 * that names a known idea's full title in bold, when that idea is not marked
 * anywhere in the reply, gets the mark it should have had.
 *
 * The title is matched exactly first. When the model rewords it — the prompt
 * tells it to copy the title, but it does not always — the bold span is also
 * scored against the known titles, and marked only when one of them clearly
 * wins. Under-merge: a wrong highlight ties a sentence to an idea it never
 * drew on, which is worse than no highlight at all.
 */
export function markNamedIdeas(text: string, titles: Map<string, number>): string {
  if (titles.size === 0 || !text.includes("**")) return text;
  const marked = new Set<number>();
  for (const m of normalise(text).matchAll(MARKER)) marked.add(Number(m[1]));
  const known = knownTitles(titles);
  return text.replace(/(?:[^.!?…\n*]|\*(?!\*))*\*\*([^*\n]+)\*\*[^\n]*?(?:[.!?…](?=\s|$)|$)/gm, (sentence, _b, at: number) => {
    const next = text.slice(at + sentence.length);
    if (/\[\[\s*recall/i.test(sentence) || /^\s*(?:\[\[|\[\d)/.test(next)) return sentence;
    for (const b of sentence.matchAll(/\*\*([^*\n]+)\*\*/g)) {
      const name = titleKey(b[1]);
      const id = titles.get(name) ?? bestMatch(stems(name), known, marked);
      if (id !== undefined && !marked.has(id)) {
        marked.add(id);
        return `${sentence}[[recall:${id}]]`;
      }
    }
    return sentence;
  });
}

/**
 * Put back marks for ideas the model paraphrased.
 *
 * Just as often it names the old idea in its own words — "your earlier
 * thought that morality without belief is nothing" — with neither bold nor a
 * mark, and the connection showed as plain text. A sentence that points back
 * ("earlier", "before", "you recorded", "this connects to") and carries most
 * of a known title's words gets that idea's mark.
 */
export function markEchoedIdeas(text: string, titles: Map<string, number>): string {
  if (titles.size === 0 || !ECHO_CUE.test(text)) return text;
  const marked = new Set<number>();
  for (const m of normalise(text).matchAll(MARKER)) marked.add(Number(m[1]));
  const known = knownTitles(titles);
  return text.replace(/[^.!?…\n]+(?:[.!?…](?=\s|$)|$)/gm, (sentence, at: number) => {
    if (!ECHO_CUE.test(sentence) || /\[\[\s*recall/i.test(sentence)) return sentence;
    if (/^\s*(?:\[\[|\[\d)/.test(text.slice(at + sentence.length))) return sentence;
    const id = bestMatch(stems(sentence), known, marked);
    if (id === undefined) return sentence;
    marked.add(id);
    return `${sentence}[[recall:${id}]]`;
  });
}

const ECHO_CUE =
  /\b(?:earlier|before|previously|last time|already (?:said|wrote|recorded)|you recorded|you wrote|you said|your own|connects? to|connects with|extend(?:s|ed)?|echo(?:es|ed)?|aligns? with|relates? to|builds? on|consistent with)\b/i;

const STOP = new Set(
  "a an the of to in is are be it that this and or for on with as by not no your you what their them they its from at was were has have who which but into than".split(" "),
);

/** Content words, cut to a stem so "requires" meets "require". */
function stems(s: string): Set<string> {
  const out = new Set<string>();
  for (const w of s.toLowerCase().match(/[a-z]+/g) ?? []) if (w.length > 2 && !STOP.has(w)) out.add(w.slice(0, 5));
  return out;
}

/** Every known title's stems, once, for the paraphrase match to score against. */
function knownTitles(titles: Map<string, number>): { id: number; words: Set<string> }[] {
  return [...titles]
    .map(([key, id]) => ({ id, words: stems(key) }))
    .filter((t) => t.words.size >= 2);
}

/**
 * The one known idea `said` clearly restates, if any.
 *
 * Needs most of a title's content words (60%) and at least two of them, and
 * only a single winner: a tie means two ideas fit equally, and guessing
 * between them would over-merge.
 */
function bestMatch(
  said: Set<string>,
  known: { id: number; words: Set<string> }[],
  marked: Set<number>,
): number | undefined {
  let best: { id: number; score: number } | null = null;
  let ties = 0;
  for (const t of known) {
    if (marked.has(t.id)) continue;
    let hit = 0;
    for (const w of t.words) if (said.has(w)) hit++;
    const score = hit / t.words.size;
    if (hit >= 2 && score >= 0.6) {
      if (!best || score > best.score) {
        best = { id: t.id, score };
        ties = 1;
      } else if (score === best.score) {
        ties++;
      }
    }
  }
  return best && ties === 1 ? best.id : undefined;
}

/** A title as matched against bold text: case, quotes and end punctuation aside. */
export function titleKey(title: string): string {
  return title
    .toLowerCase()
    .replace(/[“”"‘’'.!?…:;,]+/g, "")
    .replace(/\s+/g, " ")
    .trim();
}
