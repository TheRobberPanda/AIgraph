/**
 * Finding thinking that was repeated.
 *
 * A light lexical reading, not a semantic one: two claims that use largely the
 * same words are almost certainly the same claim said twice, and that is the
 * case worth pointing at. It deliberately over-matches rather than under: the
 * notice is a nudge ("you likely repeated this"), not a verdict, and a nudge
 * that is wrong costs one click while a miss leaves the repetition hidden.
 */

const STOP = new Set([
  "the", "and", "for", "that", "this", "with", "from", "have", "has", "had",
  "are", "was", "were", "not", "but", "you", "your", "they", "them", "their",
  "its", "it's", "into", "over", "than", "then", "when", "what", "which",
  "who", "whom", "will", "would", "could", "should", "can", "cant", "can't",
  "about", "there", "here", "just", "like", "also", "more", "most", "some",
  "any", "all", "one", "two", "get", "got", "make", "made", "because", "been",
  "being", "does", "did", "doing", "how", "why", "where", "out", "our",
]);

/** The words that carry meaning, lowercased and de-punctuated. */
function tokens(text: string): Set<string> {
  const out = new Set<string>();
  for (const raw of text.toLowerCase().split(/[^a-z0-9']+/)) {
    const word = raw.replace(/^'+|'+$/g, "");
    if (word.length < 4 || STOP.has(word)) continue;
    out.add(word);
  }
  return out;
}

/** How alike two pieces of text are, from 0 to 1. */
export function textSimilarity(a: string, b: string): number {
  return tokenSimilarity(tokens(a), tokens(b));
}

function tokenSimilarity(ta: Set<string>, tb: Set<string>): number {
  // Too few words to say anything: two untitled imports ("New chat") share
  // their one word completely, and containment scored that as a repeat.
  if (Math.min(ta.size, tb.size) < 4) return 0;
  let shared = 0;
  const [small, large] = ta.size <= tb.size ? [ta, tb] : [tb, ta];
  for (const t of small) if (large.has(t)) shared++;
  const jaccard = shared / (ta.size + tb.size - shared);
  // Containment, so a short idea fully said inside a longer one still counts.
  // Damped when one side is far longer: a one-line note's few common words
  // ("people", "system") all turn up somewhere in a long talk by chance.
  const contain = shared / small.size;
  const lopsided = Math.min(1, Math.sqrt((3 * small.size) / large.size));
  return Math.max(jaccard, contain * 0.88 * lopsided);
}

/**
 * The most similar item to each one, when it is similar enough to mention.
 *
 * Returns a map from an item's id to the id of its closest match. Every pair
 * is considered once, so the answer is symmetric where it matters and an item
 * with no close neighbour is simply absent.
 */
export function repeatedAmong<T>(
  items: T[],
  idOf: (item: T) => number,
  textOf: (item: T) => string,
  floor = 0.6,
  /** Items in the same group are never each other's repeat — two ideas from
   *  one conversation are that conversation, not something said again. */
  groupOf?: (item: T) => number | null,
  /** When given, only `a` of a pair where `flags(a, b)` is true is marked —
   *  the newer of two conversations is the repeat, not the one before it. */
  flags?: (a: T, b: T) => boolean,
): Map<number, number> {
  const matches = new Map<number, number>();
  // Split each text once, not once per pair: every pair re-tokenising both
  // sides froze the window for seconds on a few hundred ideas.
  const toks = items.map((item) => tokens(textOf(item)));
  const groups = items.map((item) => (groupOf ? groupOf(item) : null));
  const ids = items.map(idOf);
  for (let i = 0; i < items.length; i++) {
    if (toks[i].size < 4) continue;
    for (let j = i + 1; j < items.length; j++) {
      const g = groups[i];
      if (g !== null && g === groups[j]) continue;
      if (tokenSimilarity(toks[i], toks[j]) < floor) continue;
      const a = ids[i];
      const b = ids[j];
      if (!matches.has(a) && (!flags || flags(items[i], items[j]))) matches.set(a, b);
      if (!matches.has(b) && (!flags || flags(items[j], items[i]))) matches.set(b, a);
    }
  }
  return matches;
}

/**
 * A text cut into sentences, each marked when it is said again in `other` —
 * a sentence close to one of the other's, or whose words mostly sit there.
 */
export function repeatedSentences(text: string, other: string): { text: string; repeated: boolean }[] {
  const split = (t: string) => t.match(/[^.!?\n]+[.!?\n]*\s*|\s+/g) ?? [];
  const theirs = split(other).map(tokens).filter((t) => t.size >= 4);
  const whole = tokens(other);
  return split(text).map((sentence) => {
    const mine = tokens(sentence);
    const repeated =
      mine.size >= 4 &&
      (theirs.some((t) => tokenSimilarity(mine, t) >= 0.5) || containedIn(mine, whole) >= 0.8);
    return { text: sentence, repeated };
  });
}

function containedIn(small: Set<string>, large: Set<string>): number {
  let shared = 0;
  for (const t of small) if (large.has(t)) shared++;
  return shared / small.size;
}

/** Why two texts were matched: the meaning-carrying words they share. */
export function sharedWords(a: string, b: string): string[] {
  const tb = tokens(b);
  return [...tokens(a)].filter((t) => tb.has(t));
}

/** A piece of text cut into words, each marked when it is one of `words`. */
export function markWords(text: string, words: Set<string>): { text: string; hit: boolean }[] {
  return (text.match(/[A-Za-z0-9']+|[^A-Za-z0-9']+/g) ?? []).map((part) => ({
    text: part,
    hit: words.has(part.toLowerCase().replace(/^'+|'+$/g, "")),
  }));
}
