import ConvTag from "./ConvTag";

/** Says a conversation was imported — brought in, not lived — wherever it is listed. */
export default function ImportNote({ compact = false }: { compact?: boolean }) {
  return <ConvTag kind="import" compact={compact} />;
}
