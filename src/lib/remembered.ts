import { useEffect, useRef, useState } from "react";

/**
 * A folded-or-open flag that survives leaving the tab and restarting the app.
 *
 * Stored as "1"/"0" under `key`. Storage can be missing or refuse (a private
 * window, a locked-down webview), and then it is simply not remembered, which
 * only costs a click next time.
 */
export function useRememberedOpen(key: string, fallback = true): [boolean, () => void] {
  const [open, setOpen] = useState(() => {
    try {
      const v = localStorage.getItem(key);
      return v === null ? fallback : v !== "0";
    } catch {
      return fallback;
    }
  });
  function toggle() {
    setOpen((v) => {
      try {
        localStorage.setItem(key, v ? "0" : "1");
      } catch {
        // Not remembered.
      }
      return !v;
    });
  }
  return [open, toggle];
}

/**
 * What is typed in a box, kept as it is typed so switching tabs, closing a
 * window or the app dying does not lose it. Written on every change: storage
 * writes are synchronous, so there is no moment a crash can fall between.
 * An empty box removes the entry. When `key` changes (another conversation),
 * the box shows that one's draft instead.
 */
export function useRememberedText(
  key: string,
  fallback = "",
): [string, (v: string | ((prev: string) => string)) => void] {
  const read = (k: string) => {
    try {
      return localStorage.getItem(k) ?? fallback;
    } catch {
      return fallback;
    }
  };
  const [text, setText] = useState(() => read(key));
  const shown = useRef(key);
  useEffect(() => {
    if (shown.current === key) return;
    shown.current = key;
    setText(read(key));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  useEffect(() => {
    if (shown.current !== key) return;
    try {
      if (text) localStorage.setItem(key, text);
      else localStorage.removeItem(key);
    } catch {
      // Not remembered.
    }
  }, [key, text]);
  return [text, setText];
}
