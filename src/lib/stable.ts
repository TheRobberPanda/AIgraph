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
