// Shapes of the Zalo commands (src-tauri/src/commands/zalo.rs,
// crates/nfd-apps/src/zalo.rs, crates/nfd-apps/src/relocate.rs).

/** Zalo's four folders: ZaloData, ZaloPC, Programs\Zalo, zalo-updater. */
export type FolderKind = "data" | "downloads" | "app" | "updater";

/** Where a folder's data is. */
export type Placement = "missing" | "local" | "linked" | "broken";

export type PartId =
  | "chats"
  | "search-index"
  | "cache"
  | "logs"
  | "video"
  | "picture"
  | "file"
  | "voice"
  | "resource"
  | "thumbnails"
  | "stickers"
  | "update"
  | "current-version"
  | "old-versions"
  | "app-files"
  | "updater"
  | "other";

export interface Part {
  id: PartId;
  bytes: number;
  files: number;
}

export interface ZaloFolder {
  kind: FolderKind;
  /** The usual path. */
  path: string;
  placement: Placement;
  linkKind: "junction" | "symlink" | null;
  /** Where the link points. */
  target: string | null;
  /** Root of the drive the data is on (`C:\`, `E:\`). */
  drive: string | null;
  onSystemDrive: boolean;
  bytes: number;
  files: number;
  truncated: boolean;
  /** A link inside: moving refuses it. */
  hasLinks: boolean;
  parts: Part[];
}

export interface Received {
  path: string;
  bytes: number;
  files: number;
  onSystemDrive: boolean;
}

export type Direction = "out" | "back";

export interface Recovered {
  folder: FolderKind;
  result: "finished" | "rolledBack" | "needsAttention" | "unreadable";
  direction?: Direction;
  link?: string;
  target?: string;
  journal?: string;
}

export interface ZaloStatus {
  found: boolean;
  folders: ZaloFolder[];
  received: Received | null;
  /** Zalo programs running now. */
  running: string[];
  /** Moving works here (Windows). */
  canMove: boolean;
  systemDrive: string | null;
  recovered: Recovered[];
}

export interface Drive {
  root: string;
  label: string;
  fs: string;
  kind: "fixed" | "removable" | "network" | "other";
  available: number;
  system: boolean;
}

export interface Issue {
  code: string;
  folder: FolderKind | null;
  path: string | null;
  need: number | null;
  have: number | null;
  names: string[];
}

export interface PlanItem {
  kind: FolderKind;
  path: string;
  target: string;
  bytes: number;
}

export interface MovePlan {
  direction: Direction;
  items: PlanItem[];
  bytes: number;
  drive: Drive | null;
  blockers: Issue[];
  warnings: Issue[];
}

export interface FolderOutcome {
  kind: FolderKind;
  ok: boolean;
  code: string | null;
  message: string | null;
  bytes: number;
  leftover: string | null;
}

export interface MoveResult {
  plan: MovePlan;
  outcomes: FolderOutcome[];
}

export type Phase = "copy" | "verify" | "switch" | "cleanup" | "rollback";

export interface MoveProgress {
  folder: FolderKind;
  phase: Phase;
  done: number;
  total: number;
  /** 1-based position of the folder, and how many move. */
  index: number;
  count: number;
}
