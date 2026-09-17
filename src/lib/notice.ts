import { getSettings, saveSettings } from "./settings";
import { wantsReasoning } from "./chat";

const NOTICE_EVENT = "aigraph:notice";

/**
 * A short warning that shows and fades on its own.
 *
 * For things the app did on someone's behalf that they should know about but
 * do not need to act on — an error bar would ask for attention nobody owes it.
 */
export function notify(text: string): void {
  window.dispatchEvent(new CustomEvent(NOTICE_EVENT, { detail: { text, sticky: false } }));
}

/**
 * A warning that stays until it is clicked away.
 *
 * For something that went wrong and will not fix itself by being retried —
 * a fading one is easy to miss, and then the failure looks like nothing.
 */
export function warn(text: string): void {
  window.dispatchEvent(new CustomEvent(NOTICE_EVENT, { detail: { text, sticky: true } }));
}

export interface NoticeDetail {
  text: string;
  sticky: boolean;
}

export function onNotice(cb: (notice: NoticeDetail) => void): () => void {
  const handler = (e: Event) => cb((e as CustomEvent<NoticeDetail>).detail);
  window.addEventListener(NOTICE_EVENT, handler);
  return () => window.removeEventListener(NOTICE_EVENT, handler);
}

/**
 * Turn reasoning on when a model refused to answer without it.
 *
 * Some models cannot think less than they do — "Reasoning is mandatory for
 * this endpoint and cannot be disabled." With reasoning off in Settings every
 * message to them failed until someone found the switch. Returns whether it
 * was that refusal and the switch is now on, so the caller can ask again.
 */
export async function enableReasoningFor(error: unknown): Promise<boolean> {
  if (!wantsReasoning(String(error))) return false;
  const current = await getSettings();
  if (current.reasoning) return false;
  await saveSettings({ ...current, reasoning: true, reasoning_auto: true });
  notify(REASONING_TURNED_ON);
  return true;
}

export const REASONING_TURNED_ON =
  "This model only answers with reasoning on, so reasoning was turned on.";

/**
 * The backend's wording when a provider refuses a transcript outright
 * (`explain_opaque_refusal` in openai_compat.rs). Matched to raise `warn`.
 */
export const CONTENT_REFUSED = "refused this conversation's text";
