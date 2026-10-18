import { invoke } from "@tauri-apps/api/core";

/** Root always exists and cannot be removed — unsorted thinking lands here. */
export const ROOT_FOLDER = 1;

export interface Folder {
  id: number;
  name: string;
  /** How many conversations are filed here. */
  session_count: number;
}

/** A folder's colour and mark, from its name — same trick the subjects use,
 *  so a folder looks the same everywhere without storing anything extra. */
const FOLDER_COLORS = [
  "#e08659", "#7ead6f", "#9fb8d4", "#dba53f",
  "#c9899f", "#8fbfae", "#a396c4", "#c98d6b",
];
const FOLDER_MARKS = ["◆", "●", "▲", "■", "★", "✦", "◇", "▬"];

function hash(name: string): number {
  let h = 5381;
  for (let i = 0; i < name.length; i++) h = ((h << 5) + h + name.charCodeAt(i)) | 0;
  return Math.abs(h);
}

export function folderColor(name: string): string {
  return FOLDER_COLORS[hash(name) % FOLDER_COLORS.length];
}

export function folderMark(name: string): string {
  return FOLDER_MARKS[hash(name) % FOLDER_MARKS.length];
}

export function listFolders(): Promise<Folder[]> {
  return invoke<Folder[]>("folders");
}

export function createFolder(name: string): Promise<number> {
  return invoke<number>("create_folder", { name });
}

export function renameFolder(folderId: number, name: string): Promise<void> {
  return invoke("rename_folder", { folderId, name });
}

/** Remove a folder. Whatever was filed in it goes back to Root. */
export function deleteFolder(folderId: number): Promise<void> {
  return invoke("delete_folder", { folderId });
}

/** Fold one folder into another: everything it holds moves across, then it
 *  is gone. Nothing is destroyed. */
export function mergeFolders(from: number, into: number): Promise<void> {
  return invoke("merge_folders", { from, into });
}

/** One folder folded into another, remembered for good so it can be undone. */
export interface FolderMerge {
  id: number;
  from_id: number;
  from_name: string;
  into_id: number;
  into_name: string;
  session_ids: number[];
  output_ids: number[];
  merged_at: string;
  undone_at: string | null;
}

/** Every folder merge ever made, newest first. */
export function folderMerges(): Promise<FolderMerge[]> {
  return invoke<FolderMerge[]>("folder_merges");
}

/** Take a merge apart: the folder comes back with what came across in it.
 *  Resolves with the restored folder's id. */
export function unmergeFolders(mergeId: number): Promise<number> {
  return invoke<number>("unmerge_folders", { mergeId });
}

/** Which folder the conversation being had now will be filed into. */
export function currentFolder(): Promise<number> {
  return invoke<number>("current_folder");
}

/** A folder holding ideas the live conversation recalled that `folder` does
 *  not, and how many of them. */
export interface ForeignReference {
  folder_id: number;
  name: string;
  count: number;
}

/** Folders the live conversation points back at beyond the one it is about to
 *  be filed into, most-referenced first. Empty when there is nothing to warn
 *  about, or no conversation under way. */
export function foreignRecallFolders(folder: number): Promise<ForeignReference[]> {
  return invoke<ForeignReference[]>("foreign_recall_folders", { folder });
}

export function setCurrentFolder(folderId: number): Promise<void> {
  return invoke("set_current_folder", { folderId });
}

/** Move a conversation, and the ideas it produced, to another folder. */
export function moveSession(sessionId: number, folderId: number): Promise<void> {
  return invoke("move_session", { sessionId, folderId });
}
