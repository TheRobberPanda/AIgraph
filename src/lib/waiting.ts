/**
 * Something to read while a local model thinks.
 *
 * A 12B model on a half-offloaded GPU can take a while, and a static spinner
 * makes that feel broken. These rotate slowly.
 *
 * They stay light because they appear during *your* thinking, not the app's
 * results — but this app is used to think about whatever is on your mind, which
 * is sometimes grief or a diagnosis. So nothing here comments on what you said,
 * makes a joke about thinking hard, or implies the machine is impressed,
 * amused, or concerned. They describe the machine, not you.
 */
const THINKING = [
  "warming up the silicon",
  "consulting the weights",
  "arranging tokens in a line",
  "shuffling probabilities",
  "the GPU is doing its best",
  "assembling a sentence",
  "picking words out of a hat",
  "loading opinions",
];

const DIGESTING = [
  "reading it back",
  "sifting for ideas",
  "underlining the good bits",
  "checking the quotes are real",
  "filing things away",
  "comparing with what you said before",
];

/** Nothing back for this long and the waiting words step aside for bare dots. */
export const QUIET_MS = 4_000;

/**
 * Nothing back for this long and the wait is called off. Generous, because a
 * local model reading a long folder can take a minute before its first word.
 */
export const STALL_MS = 120_000;

/**
 * The same, for a local model that has not said a single word yet.
 *
 * Loading weights off a cold disk genuinely can take minutes, so the two-minute
 * bound above is not safe to apply here. But *no* bound was not safe either:
 * an embedded server that failed to come up left the chat waiting forever with
 * Send disabled and nothing on screen to say why — which is what a locked-up
 * app looks like from the outside. Ten minutes is longer than any load anyone
 * would sit through, and finite.
 */
export const LOADING_STALL_MS = 600_000;

function rotate(pool: string[], seed: number): string {
  return pool[seed % pool.length];
}

export function thinkingMessage(tick: number): string {
  return rotate(THINKING, tick);
}

export function digestingMessage(tick: number): string {
  return rotate(DIGESTING, tick);
}
