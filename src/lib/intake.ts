import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { notify, warn } from "./notice";
import { rememberImport } from "./imports";
import { nudge, recordUndo } from "./helper";

/** What a set of dropped paths turned out to hold. */
export interface IntakeSummary {
  total: number;
  origins: [string, number][];
  skipped: number;
}

export interface IntakeReport {
  imported: number;
  duplicates: number;
  failed: number;
  skipped: number;
  origins: [string, number][];
  /** Every conversation this import filed, so the batch can be moved as one. */
  session_ids?: number[];
}

export interface IntakeState {
  /** Something is being dragged over the window. */
  hovering: boolean;
  /** What the hovered paths hold, once the scan comes back. */
  preview: IntakeSummary | null;
  /** An import running: how far along. */
  progress: { done: number; total: number } | null;
  /** The import that just finished, offered a folder of its own. */
  justImported: string | null;
}

const ORIGIN_NAMES: Record<string, string> = {
  chatgpt: "ChatGPT",
  "claude.ai": "Claude.ai",
  claude: "Claude Code",
  gemini: "Gemini",
  obsidian: "Obsidian",
  drive: "Google Drive",
  file: "files",
};

export function describeOrigins(origins: [string, number][]): string {
  return origins.map(([o, n]) => `${n} from ${ORIGIN_NAMES[o] ?? o}`).join(", ");
}

let state: IntakeState = { hovering: false, preview: null, progress: null, justImported: null };
const listeners = new Set<(s: IntakeState) => void>();

export function intakeState(): IntakeState {
  return state;
}

export function setIntake(patch: Partial<IntakeState>): void {
  state = { ...state, ...patch };
  listeners.forEach((l) => l(state));
}

export function onIntake(l: (s: IntakeState) => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

export function scanImport(paths: string[]): Promise<IntakeSummary> {
  return invoke<IntakeSummary>("scan_import", { paths });
}

/**
 * Import whatever these paths are — files, folders, vaults, export zips — and
 * say what came of it. Only one import runs at a time.
 */
export async function importPaths(paths: string[]): Promise<void> {
  if (!paths.length || state.progress) return;
  setIntake({ progress: { done: 0, total: 0 } });
  const un = await listen<{ done: number; total: number }>("intake:progress", (e) =>
    setIntake({ progress: e.payload }),
  );
  try {
    const r = await invoke<IntakeReport>("import_paths", { paths });
    const parts = [];
    if (r.imported) parts.push(`Imported ${r.imported} (${describeOrigins(r.origins)})`);
    if (r.duplicates) parts.push(`${r.duplicates} already here`);
    if (r.failed) parts.push(`${r.failed} could not be read`);
    if (!r.imported && !r.duplicates) warn("Nothing in that could be imported.");
    else notify(parts.join(" · ") + ". They wait in Read.");
    const batch = rememberImport(describeOrigins(r.origins), r.session_ids ?? []);
    if (batch) {
      setIntake({ justImported: batch.id });
      const n = batch.sessionIds.length;
      recordUndo(`Import of ${batch.what}`, [{ do: "delete_conversations", session_ids: batch.sessionIds }]);
      if (n >= 3) {
        nudge(
          `That was ${n} conversations (${batch.what}), all dropped into the folder you're in. Do you need a hand moving them into their own folder?`,
          [{ do: "move_import", batch_id: batch.id, new_folder: batch.what.split(",")[0].replace(/^\d+\s+from\s+/i, "").trim() || "Imported" }],
        );
      }
    }
  } catch (e) {
    warn(`Import failed: ${e}`);
  } finally {
    un();
    setIntake({ progress: null });
  }
}

/** The import button: pick files (zips included) and import them. */
export async function pickAndImport(folder = false): Promise<void> {
  const picked = await open({
    multiple: true,
    directory: folder,
    title: folder ? "Choose folders or a vault to import" : "Choose files or export zips to import",
  });
  if (!picked) return;
  await importPaths(Array.isArray(picked) ? picked : [picked]);
}

/** Everything out, as one zip. */
export async function pickAndExport(): Promise<void> {
  const date = new Date().toISOString().slice(0, 10);
  const path = await save({
    title: "Export everything",
    defaultPath: `aigraph-export-${date}.zip`,
    filters: [{ name: "Zip", extensions: ["zip"] }],
  });
  if (!path) return;
  try {
    const n = await invoke<number>("export_everything", { path });
    notify(`Exported ${n} conversation${n === 1 ? "" : "s"} and every idea.`);
  } catch (e) {
    warn(`Export failed: ${e}`);
  }
}
