import { IconDownload } from "./Icons";

/** Says a conversation was imported — brought in, not lived — wherever it is listed. */
export default function ImportNote() {
  return (
    <span
      className="import-note"
      data-tip="Imported — a document or transcript brought in, not a conversation that was lived"
    >
      <IconDownload />
      imported
    </span>
  );
}
