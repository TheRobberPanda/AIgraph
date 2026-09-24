import { IconDownload } from "./Icons";

/** Says a conversation was imported — brought in, not lived — wherever it is listed. */
export default function ImportNote({ compact = false }: { compact?: boolean }) {
  const tip = "Imported — a document or transcript brought in, not a conversation that was lived";
  if (compact) {
    return (
      <span className="import-note compact" data-tip={tip} aria-label="Imported">
        <IconDownload />
      </span>
    );
  }
  return (
    <span className="import-note" data-tip={tip}>
      <IconDownload />
      imported
    </span>
  );
}
