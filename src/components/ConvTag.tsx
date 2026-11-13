import type { ComponentType, SVGProps } from "react";
import type { SessionSummary } from "../lib/chat";
import { IconDownload, IconShort, IconStomach } from "./Icons";

export type ConvTagKind = "import" | "short" | "nomodel";

const TAGS: Record<ConvTagKind, { label: string; word: string; Icon: ComponentType<SVGProps<SVGSVGElement>> }> = {
  import: { label: "Imported", word: "Imported", Icon: IconDownload },
  short: { label: "Short conversation", word: "Short", Icon: IconShort },
  nomodel: { label: "Made without a model", word: "No model", Icon: IconStomach },
};

/** At or under this many turns a conversation may be marked short... */
const SHORT_TURNS = 3;
/** ...if it also says no more than this: one long pasted message is not short. */
const SHORT_CHARS = 600;

export function isShort(s: SessionSummary): boolean {
  return s.turn_count <= SHORT_TURNS && s.text_chars <= SHORT_CHARS;
}

/** One small mark on a conversation: one look, told apart by icon and colour. */
export default function ConvTag({ kind, compact = false }: { kind: ConvTagKind; compact?: boolean }) {
  const { label, word, Icon } = TAGS[kind];
  return (
    <span
      className={"import-note conv-tag " + kind + (compact ? " compact" : "")}
      data-tip={compact ? label : undefined}
      aria-label={label}
    >
      <Icon />
      {!compact && word}
    </span>
  );
}
