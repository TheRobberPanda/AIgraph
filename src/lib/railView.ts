/**
 * How the conversations rail draws a conversation's category.
 *
 * Either a coloured dot with the word on the hover hint, or the word itself
 * as a chip in the row. Kept beside the other small per-person things rather
 * than in the settings file: it is a way of looking at the rail, not part of
 * what was said.
 */

const KEY = "rail.categoriesInRows";
const EVENT = "aigraph:railcat";

/** Whether a row says its category as a word, or only as a dot. */
export function categoriesInRows(): boolean {
  try {
    return localStorage.getItem(KEY) === "1";
  } catch {
    return false;
  }
}

export function setCategoriesInRows(on: boolean) {
  try {
    localStorage.setItem(KEY, on ? "1" : "0");
  } catch {
    // Only a convenience.
  }
  window.dispatchEvent(new Event(EVENT));
}

export function onCategoriesInRowsChanged(f: () => void): () => void {
  window.addEventListener(EVENT, f);
  return () => window.removeEventListener(EVENT, f);
}
