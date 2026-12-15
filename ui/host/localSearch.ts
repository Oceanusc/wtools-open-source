import { invoke } from "./index.js";

export type FileCategory = "all" | "folders" | "files" | "excel" | "word" | "presentation"
  | "pdf" | "image" | "video" | "audio" | "archive" | "dll";
export type FileOrder = "modifiedNewest" | "modifiedOldest" | "nameAscending" | "nameDescending"
  | "sizeLargest" | "sizeSmallest";
export type FileAction = "open" | "locate";

export interface FileMatch {
  name: string;
  path: string;
  directory: boolean;
  size: number | null;
  modifiedAt: number | null;
}

export interface FilePage {
  rows: FileMatch[];
  total: number;
  pageSize: number;
  status: "starting" | "indexing" | "unresponsive" | "indexed" | "queryTimeout" | "ready";
  driveEmpty: boolean;
  suggestNtfs: boolean;
  canIndexDrive: boolean;
}

export type FilePreview =
  | { kind: "text"; content: string; truncated: boolean }
  | { kind: "image"; url: string }
  | { kind: "unavailable" };

interface FileQuery {
  query: string;
  drive: string | null;
  category: FileCategory;
  order: FileOrder;
  page: number;
  indexOnly: boolean;
}

export const localSearchHost = {
  open: (): Promise<void> => invoke("open_local_search"),
  drives: (): Promise<string[]> => invoke("local_search_drives"),
  query: (request: FileQuery): Promise<FilePage> => invoke("local_search_query", request),
  preview: (path: string): Promise<FilePreview> => invoke("local_search_preview", { path }),
  action: (path: string, action: FileAction): Promise<void> => invoke("local_search_action", { path, action }),
  openIndexSettings: (): Promise<void> => invoke("local_search_index_settings"),
  indexDrive: (drive: string): Promise<boolean> => invoke("local_search_index_drive", { drive }),
};
