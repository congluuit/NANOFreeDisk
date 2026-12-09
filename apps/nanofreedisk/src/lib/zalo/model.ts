// Pure helpers of the Zalo view (no Svelte, no backend): totals, what each folder
// allows, the destination, the junk rules and the move's overall progress.

import type { RuleSummary } from "../clean/types";
import type { Drive, FolderKind, MoveProgress, Part, ZaloFolder, ZaloStatus } from "./types";

export const FOLDER_ORDER: FolderKind[] = ["downloads", "data", "app", "updater"];

/** Folders in display order (biggest content first: downloads, then chats). */
export function orderedFolders(status: ZaloStatus): ZaloFolder[] {
  return FOLDER_ORDER.map((k) => status.folders.find((f) => f.kind === k)).filter((f): f is ZaloFolder => !!f && f.placement !== "missing");
}

export interface Totals {
  all: number;
  /** On the Windows drive. */
  system: number;
  /** Already on another drive. */
  elsewhere: number;
}

export function totals(status: ZaloStatus): Totals {
  const out: Totals = { all: 0, system: 0, elsewhere: 0 };
  for (const f of status.folders) {
    if (f.placement === "missing" || f.placement === "broken") continue;
    out.all += f.bytes;
    if (f.onSystemDrive) out.system += f.bytes;
    else out.elsewhere += f.bytes;
  }
  return out;
}

/** The folder can go to another drive: a real folder, no links inside. */
export const canMoveOut = (f: ZaloFolder): boolean => f.placement === "local" && !f.hasLinks;

/** The folder lives elsewhere behind a link and can come back. */
export const canMoveBack = (f: ZaloFolder): boolean => f.placement === "linked";

/** Default picks: every movable folder that sits on the Windows drive. */
export function defaultPicks(status: ZaloStatus): FolderKind[] {
  return orderedFolders(status)
    .filter((f) => canMoveOut(f) && f.onSystemDrive)
    .map((f) => f.kind);
}

/** `E:` of `E:\`. */
export function driveLetter(root: string | null | undefined): string {
  if (!root) return "";
  const m = /^([A-Za-z]:)/.exec(root);
  return m ? m[1].toUpperCase() : root.replace(/[\\/]+$/, "");
}

/** Drives a folder can move to: not the Windows drive, fixed ones first, then
 *  the one with the most free space. */
export function destDrives(drives: Drive[]): Drive[] {
  return drives
    .filter((d) => !d.system && (d.kind === "fixed" || d.kind === "removable"))
    .sort((a, b) => (a.kind === b.kind ? b.available - a.available : a.kind === "fixed" ? -1 : 1));
}

/** The suggested destination on `drive`: `<root>NANOFreeDisk\Zalo`. */
export function defaultDest(drive: Drive): string {
  const root = drive.root.endsWith("\\") || drive.root.endsWith("/") ? drive.root : `${drive.root}\\`;
  return `${root}NANOFreeDisk\\Zalo`;
}

/** The drive of `drives` that holds `path` (longest matching root). */
export function driveOfPath(drives: Drive[], path: string): Drive | null {
  const p = path.toLowerCase().replace(/\//g, "\\");
  let best: Drive | null = null;
  for (const d of drives) {
    const r = d.root.toLowerCase().replace(/\//g, "\\").replace(/\\+$/, "");
    if ((p === r || p.startsWith(`${r}\\`)) && (!best || d.root.length > best.root.length)) best = d;
  }
  return best;
}

/** `<dest>\<folder name>` as the backend builds it (same name on the new drive). */
export const DIR_NAMES: Record<FolderKind, string> = {
  data: "ZaloData",
  downloads: "ZaloPC",
  app: "Zalo",
  updater: "zalo-updater",
};

export function targetOf(dest: string, kind: FolderKind): string {
  return `${dest.replace(/[\\/]+$/, "")}\\${DIR_NAMES[kind]}`;
}

/** Bytes of the picked folders. */
export function pickedBytes(status: ZaloStatus, picked: FolderKind[]): number {
  return status.folders.filter((f) => picked.includes(f.kind)).reduce((s, f) => s + f.bytes, 0);
}

/** The breakdown bar: the biggest `max` parts, the rest summed as `other`. */
export function barParts(parts: Part[], max = 4): Part[] {
  const sorted = parts
    .filter((p) => p.bytes > 0)
    .map((p) => ({ ...p }))
    .sort((a, b) => b.bytes - a.bytes);
  if (sorted.length <= max) return sorted;
  const head = sorted.slice(0, max);
  const rest = sorted.slice(max).reduce((s, p) => ({ ...s, bytes: s.bytes + p.bytes, files: s.files + p.files }), { id: "other", bytes: 0, files: 0 } as Part);
  const other = head.find((p) => p.id === "other");
  if (other) {
    other.bytes += rest.bytes;
    other.files += rest.files;
    return head;
  }
  return [...head, rest];
}

/** Bytes of one part of a folder (0 when absent). */
export const partBytes = (f: ZaloFolder | undefined, id: Part["id"]): number => f?.parts.find((p) => p.id === id)?.bytes ?? 0;

/** Zalo's rules of the last Clean scan (`zalo.*`), with something to clean. */
export function zaloRules(rules: RuleSummary[] | undefined): RuleSummary[] {
  return (rules ?? [])
    .filter((r) => r.ruleId.startsWith("zalo.") && r.level !== "protected" && r.candidates > 0)
    .sort((a, b) => (a.level === b.level ? b.bytes - a.bytes : a.level === "safe" ? -1 : 1));
}

/** Ticked by default: only the Safe rules (viewed photos and videos never are). */
export function defaultJunkPicks(rules: RuleSummary[]): string[] {
  return rules.filter((r) => r.level === "safe").map((r) => r.ruleId);
}

const PHASE_SPAN: Record<MoveProgress["phase"], [number, number]> = {
  copy: [0, 0.55],
  verify: [0.55, 0.95],
  switch: [0.95, 0.97],
  cleanup: [0.97, 1],
  rollback: [1, 1],
};

/** How far the whole move is, 0 to 1 (folders weigh the same). */
export function overallProgress(p: MoveProgress | null): number {
  if (!p || p.count < 1) return 0;
  const [from, to] = PHASE_SPAN[p.phase];
  const inPhase = p.total > 0 ? Math.min(1, p.done / p.total) : 0;
  const folder = from + (to - from) * inPhase;
  return Math.min(1, Math.max(0, (p.index - 1 + folder) / p.count));
}
