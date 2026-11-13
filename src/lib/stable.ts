import { useCallback, useRef } from "react";

/**
 * A handler whose identity never changes but which always runs the latest
 * version of `fn`. Passed to a memoised child, it keeps the child from
 * re-rendering every time the parent does — the parent here re-renders on
 * every chunk of a streamed reply.
 */
export function useStable<A extends unknown[], R>(fn: (...args: A) => R): (...args: A) => R {
  const ref = useRef(fn);
  ref.current = fn;
  return useCallback((...args: A) => ref.current(...args), []);
}

/**
 * Runs `fn` once the webview has nothing better to do, so work that first
 * paint does not need (housekeeping reads, badges) stays out of startup.
 * Returns a cancel. `timeout` bounds the wait where idle time never comes.
 */
export function whenIdle(fn: () => void, timeout = 2000): () => void {
  if (typeof window.requestIdleCallback === "function") {
    const id = window.requestIdleCallback(fn, { timeout });
    return () => window.cancelIdleCallback(id);
  }
  const id = window.setTimeout(fn, 200);
  return () => window.clearTimeout(id);
}
