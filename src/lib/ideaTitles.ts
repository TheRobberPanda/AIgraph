import { useEffect, useState } from "react";
import { loadGraph } from "./graph";
import { titleKey } from "./recall";

/**
 * Every idea's title, keyed for matching bold text in a reply — so a sentence
 * naming an idea can be highlighted when the model forgot to mark it.
 * Loaded once, and again at most once a minute when a reply names something
 * not in it yet (an idea recorded since).
 */
let titles = new Map<string, number>();
let loadedAt = 0;
let loading: Promise<void> | null = null;
const listeners = new Set<() => void>();

function refresh() {
  if (loading || Date.now() - loadedAt < 60_000) return;
  loading = loadGraph(null)
    .then((g) => {
      const next = new Map<string, number>();
      for (const n of g.nodes)
        if (n.kind === "idea" && n.idea_id !== null && n.label.trim()) next.set(titleKey(n.label), n.idea_id);
      titles = next;
      listeners.forEach((l) => l());
    })
    .catch(() => {})
    .finally(() => {
      loadedAt = Date.now();
      loading = null;
    });
}

/** The titles, refreshed when `text` names something in bold they lack. */
export function useIdeaTitles(text: string): Map<string, number> {
  const [, bump] = useState(0);
  useEffect(() => {
    const l = () => bump((n) => n + 1);
    listeners.add(l);
    return () => void listeners.delete(l);
  }, []);
  useEffect(() => {
    const bold = [...text.matchAll(/\*\*([^*\n]+)\*\*/g)];
    // A paraphrased idea has no bold to go by, so a reply that points back
    // at all is reason enough to load them the first time.
    if (loadedAt === 0 && /\b(?:earlier|before|previously|you recorded|you wrote|you said)\b/i.test(text)) refresh();
    else if (bold.length && (loadedAt === 0 || bold.some((b) => !titles.has(titleKey(b[1]))))) refresh();
  }, [text]);
  return titles;
}
